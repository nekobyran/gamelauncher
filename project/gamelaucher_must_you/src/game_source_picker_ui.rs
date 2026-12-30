//! Flutter `GameSourcePickerDialog` two-step source flow.
//!
//! Step one browses directories and allow-listed game entry files with
//! FlutterDesign selection tiles. Step two requires the user to choose a
//! runtime engine explicitly, including when replacing a packaging source.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use rustui::{
    core::{
        ButtonStyle, ColorRole, Command, Direction, Layout, MaterialIcon, Size, TextFormat, View,
        Widget, model::TextOverflow,
    },
    flutterdesign::{
        action_menu::{
            AppActionMenuEntry, AppActionMenuEvent, AppActionMenuItem, AppAdaptiveActionMenu,
            AppMenuPlatform, AppMenuTrigger,
        },
        controls::{
            AppDialogAction, AppDialogViewport, AppMaterialDialog, AppMaterialDialogModal,
            AppMaterialDialogMotion, AppMaterialModalEvent, DialogChildMetrics, DialogPresentation,
            show_app_material_dialog_with_motion,
        },
        feedback::{AppRadio, AppRadioGroup},
        settings::{AppMasterDetailSelectionTile, AppMasterDetailSelectionTransition},
    },
    material::{AppButtonSize, AppExpressiveButton, Theme, measure_styled},
    render::{CpuRenderer, Rect, Size as DrawSize},
};

use crate::{
    game_launcher_layout::{
        ContentSwitcher, DESKTOP_LAYOUT, MaterialButton, MaterialIconButton, centered_dialog_title, centered_row,
        spacer, vertical_spacer,
    },
    package_editor::GameEngineType,
};

#[path = "package_source_candidates.rs"]
mod package_source_candidates;
pub(crate) use package_source_candidates::{PackageSourceScan, scan_package_source};

const DIALOG_KEY: &str = "game-source-picker";
const UP_KEY: &str = "game-source-picker-up";
const REFRESH_KEY: &str = "game-source-picker-refresh";
const RETRY_KEY: &str = "game-source-picker-retry";
const SELECT_DIRECTORY_KEY: &str = "game-source-picker-select-directory";
const CANCEL_KEY: &str = "game-source-picker-cancel";
const BACK_KEY: &str = "game-source-picker-back";
const CONFIRM_KEY: &str = "game-source-picker-confirm";
const ENGINE_GROUP: &str = "game-source-engine";
const ENGINE_PREFIX: &str = "game-source-engine.";
const ENTRY_PREFIX: &str = "game-source-picker-entry-";
const ROOT_PREFIX: &str = "game-source-picker-root-";
const LOCATION_MENU: &str = "game-source-locations";
const LOCATION_BUTTON: &str = "game-source-location-trigger";
#[cfg(target_os = "android")]
const ANDROID_PERMISSION_ERROR: &str = "需要授予“所有文件访问”权限；授权后返回并点按重试";

const LAUNCH_EXTENSIONS: [&str; 30] = [
    "exe", "bat", "cmd", "com", "html", "htm", "xp3", "tjs", "iet", "nt2", "nt3", "nsa", "sar",
    "utf", "ldb", "lmt", "lmu", "sh", "desktop", "appimage", "iso", "cso", "pbp", "chd", "3ds",
    "3dsx", "cia", "cxi", "cci", "zip",
];
const KNOWN_DATA_ENTRIES: [&str; 8] = [
    "0.txt",
    "00.txt",
    "0.utf.txt",
    "00.utf.txt",
    "nscript.dat",
    "nscr_sec.dat",
    "game.ini",
    "rpg_rt.ini",
];
const IGNORED_DIRECTORIES: [&str; 13] = [
    "$recycle.bin",
    "_commonredist",
    "commonredist",
    "directx",
    "dotnet",
    "prereq",
    "prerequisites",
    "redist",
    "redistributables",
    "system volume information",
    "vc_redist",
    "vcredist",
    "lost+found",
];
const AUXILIARY_STEMS: [&str; 30] = [
    "crashpad_handler",
    "crashreportclient",
    "crashreporter",
    "crashreporter32",
    "crashreporter64",
    "crashsender",
    "dxsetup",
    "install",
    "installer",
    "oalinst",
    "setup",
    "ueprereqsetup",
    "ueprereqsetup_x64",
    "ueprereqsetup_x86",
    "uninstall",
    "uninstaller",
    "ue4prereqsetup",
    "ue5prereqsetup",
    "update",
    "updater",
    "unitycrashhandler",
    "unitycrashhandler32",
    "unitycrashhandler64",
    "dotnetfx",
    "ndp",
    "physx",
    "vc_redist",
    "vcredist",
    "vcredist_x64",
    "vcredist_x86",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PickerStep {
    Browser,
    Engine,
    Archive,
}

#[derive(Clone, Debug)]
struct SourceEntry {
    name: String,
    path: String,
    is_directory: bool,
    size_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GameSourcePickerOutcome {
    Unchanged,
    Changed,
    Cancelled,
    Selected {
        path: String,
        engine: GameEngineType,
    },
}

pub struct GameSourcePickerUi {
    pub(super) system_insets: rustui::platform::AndroidSystemInsets,
    modal: Option<AppMaterialDialogModal>,
    completion: Option<GameSourcePickerOutcome>,
    step: PickerStep,
    current_dir: String,
    roots: Vec<String>,
    entries: Vec<SourceEntry>,
    selected_path: Option<String>,
    selected_engine: Option<GameEngineType>,
    engines: AppRadioGroup,
    engines_animating: bool,
    packaging: bool,
    step_switch: ContentSwitcher,
    directory_switch: ContentSwitcher,
    directory_generation: u64,
    locations: AppAdaptiveActionMenu,
    error: Option<String>,
    confirm_label: &'static str,
    unpack: Option<std::sync::mpsc::Receiver<Result<PathBuf, String>>>,
}

impl GameSourcePickerUi {
    pub fn open(reduce_motion: bool, dialog_motion: AppMaterialDialogMotion) -> Self {
        Self::open_browser(false, reduce_motion, dialog_motion)
    }

    pub fn open_for_download(
        path: Option<String>,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) -> Self {
        let mut picker = Self::open(reduce_motion, dialog_motion);
        picker.confirm_label = "导入到游戏库";
        if let Some(path) = path {
            if Path::new(&path).is_file() {
                picker.select_source(path);
            } else {
                picker.error = Some(format!("下载文件已移动或不可用 {path}"));
            }
        }
        picker
    }

    pub fn is_extracting(&self) -> bool {
        self.unpack.is_some()
    }

    pub fn poll_import(&mut self) -> Option<Result<(PathBuf, GameEngineType, String), String>> {
        use std::sync::mpsc::TryRecvError;
        let result = match self.unpack.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("解压任务意外结束".into()),
        };
        self.unpack = None;
        match result {
            Ok(path) => {
                let title = self
                    .selected_path
                    .as_deref()
                    .and_then(|value| Path::new(value).file_stem())
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                Some(Ok((
                    path,
                    self.selected_engine.expect("confirmed archive engine"),
                    title,
                )))
            }
            Err(error) => {
                self.error = Some(error.clone());
                Some(Err(error))
            }
        }
    }

    fn extract(&mut self, path: String) {
        let output = crate::state::app_data_dir().join("imports");
        let (sender, receiver) = std::sync::mpsc::channel();
        self.error = None;
        match std::thread::Builder::new()
            .name("game-archive-import".into())
            .spawn(move || {
                let result = crate::official_game_download::extract_zip_for_import(
                    Path::new(&path),
                    &output,
                );
                let _ = sender.send(result);
            }) {
            Ok(_) => self.unpack = Some(receiver),
            Err(error) => self.error = Some(format!("无法开始解压 {error}")),
        }
    }

    pub fn open_for_package(reduce_motion: bool, dialog_motion: AppMaterialDialogMotion) -> Self {
        Self::open_browser(true, reduce_motion, dialog_motion)
    }

    fn open_browser(
        packaging: bool,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) -> Self {
        let roots = existing_roots();
        let current_dir = roots.first().cloned().unwrap_or_default();
        let items = roots
            .iter()
            .enumerate()
            .map(|(index, root)| {
                let label = source_root_label(root).unwrap_or_else(|| root.clone());
                AppActionMenuEntry::Item(AppActionMenuItem::new(
                    format!("{ROOT_PREFIX}{index}"),
                    format!("{label} · {root}"),
                ))
            })
            .collect();
        let platform = if DESKTOP_LAYOUT {
            AppMenuPlatform::Windows
        } else {
            AppMenuPlatform::Android
        };
        let mut locations = AppAdaptiveActionMenu::new(items, platform);
        locations.semantic_label = Some("切换存储位置".into());
        for index in 0..roots.len() {
            locations.set_view_icon(
                format!("{ROOT_PREFIX}{index}"),
                MaterialIcon::StorageOutlined,
            );
        }
        let mut modal = show_app_material_dialog_with_motion(
            crate::game_launcher_layout::DIALOG_PRESENTATION,
            reduce_motion,
            None,
            dialog_motion,
        );
        modal.apply_app_barrier(false);
        let mut ui = Self {
            system_insets: Default::default(),
            modal: Some(modal),
            completion: None,
            step: PickerStep::Browser,
            current_dir,
            roots,
            entries: Vec::new(),
            selected_path: None,
            selected_engine: None,
            engines: AppRadioGroup::new(
                "选择运行引擎",
                std::iter::once(GameEngineType::Windows)
                    .chain(
                        GameEngineType::ALL
                            .into_iter()
                            .filter(|engine| *engine != GameEngineType::Windows),
                    )
                    .map(|engine| {
                        AppRadio::new(
                            engine.id(),
                            format!("{}，{}", engine.label(), engine.runtime_label()),
                            false,
                        )
                    }),
            ),
            engines_animating: false,
            packaging,
            locations,
            step_switch: ContentSwitcher::picker(),
            directory_switch: ContentSwitcher::picker(),
            directory_generation: 0,
            confirm_label: if packaging {
                "确认选择"
            } else {
                "确认添加"
            },
            unpack: None,
            error: None,
        };
        ui.reload();
        #[cfg(target_os = "android")]
        if !crate::android_host::has_all_files_access().unwrap_or(false) {
            let _ = crate::android_host::open_all_files_access_settings();
            ui.entries.clear();
            ui.error = Some(ANDROID_PERMISSION_ERROR.into());
        }
        ui
    }

    pub fn is_animating(&self) -> bool {
        self.modal
            .as_ref()
            .is_some_and(AppMaterialDialogModal::is_animating)
            || self.step_switch.is_animating()
            || self.directory_switch.is_animating()
            || self.locations.needs_animation()
            || self.engines_animating
    }

    pub fn refresh(&mut self) {
        self.reload();
    }

    pub fn advance(&mut self, elapsed: Duration, reduce_motion: bool) -> bool {
        let elapsed = if reduce_motion {
            Duration::ZERO
        } else {
            elapsed
        };
        self.step_switch.advance(elapsed, reduce_motion);
        self.directory_switch.advance(elapsed, reduce_motion);
        self.locations.advance(elapsed, reduce_motion);
        self.engines_animating = self.engines.advance(elapsed, reduce_motion);
        let mut closed = false;
        if let Some(modal) = &mut self.modal {
            modal.reduce_motion = reduce_motion;
            closed = modal
                .advance(elapsed.as_secs_f64())
                .contains(&AppMaterialModalEvent::Closed);
        }
        if closed {
            self.modal = None;
        }
        self.is_animating()
    }

    pub fn handle_command(&mut self, command: &Command) -> GameSourcePickerOutcome {
        if self.is_extracting() || self.completion.is_some() {
            return GameSourcePickerOutcome::Unchanged;
        }
        let reduced = self.modal.as_ref().is_none_or(|modal| modal.reduce_motion);
        if self.locations.is_visible() {
            let event = self
                .locations
                .handle_command(LOCATION_MENU, command, reduced);
            if let Some(AppActionMenuEvent::Selected(id)) = &event
                && let Some(index) = id
                    .strip_prefix(ROOT_PREFIX)
                    .and_then(|id| id.parse::<usize>().ok())
                && let Some(root) = self.roots.get(index)
            {
                self.open_directory(root.clone());
            }
            return if event.is_some() {
                GameSourcePickerOutcome::Changed
            } else {
                GameSourcePickerOutcome::Unchanged
            };
        }
        match command {
            Command::Click { key } if key == LOCATION_BUTTON => {
                self.locations.trigger(AppMenuTrigger::Primary, reduced);
                return GameSourcePickerOutcome::Changed;
            }
            Command::Back => return self.cancel(),
            Command::Click { key } if key == CANCEL_KEY => return self.cancel(),
            Command::Click { key } if key == UP_KEY => {
                if let Some(parent) = self.parent_directory() {
                    self.open_directory(parent);
                    return GameSourcePickerOutcome::Changed;
                }
            }
            Command::Click { key } if key == REFRESH_KEY || key == RETRY_KEY => {
                self.reload();
                return GameSourcePickerOutcome::Changed;
            }
            Command::Click { key } if key == SELECT_DIRECTORY_KEY => {
                if self.error.is_none() {
                    return self.select_source(self.current_dir.clone());
                }
            }
            Command::Click { key } if key == BACK_KEY => {
                self.step = PickerStep::Browser;
                self.selected_path = None;
                self.selected_engine = None;
                self.engines.set_value(None, true);
                return GameSourcePickerOutcome::Changed;
            }
            Command::Click { key } if key == CONFIRM_KEY => {
                if let (Some(path), Some(engine)) = (&self.selected_path, self.selected_engine) {
                    let path = path.clone();
                    if self.step == PickerStep::Archive {
                        self.extract(path);
                        return GameSourcePickerOutcome::Changed;
                    }
                    if !self.packaging
                        && Path::new(&path)
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
                    {
                        self.error = None;
                        self.step = PickerStep::Archive;
                        return GameSourcePickerOutcome::Changed;
                    }
                    return self.dismiss(GameSourcePickerOutcome::Selected { path, engine });
                }
            }
            Command::Click { key } => {
                if let Some(index) = key
                    .strip_prefix(ENTRY_PREFIX)
                    .and_then(|value| value.parse::<usize>().ok())
                    && let Some(entry) = self.entries.get(index).cloned()
                {
                    if entry.is_directory {
                        self.open_directory(entry.path);
                    } else {
                        return self.select_source(entry.path);
                    }
                    return GameSourcePickerOutcome::Changed;
                }
                if self.step == PickerStep::Engine
                    && let Some(engine) = self
                        .engines
                        .command(ENGINE_GROUP, command)
                        .and_then(GameEngineType::from_id)
                {
                    self.selected_engine = Some(engine);
                    self.engines.set_value(Some(engine.id()), reduced);
                    self.engines_animating = !reduced;
                    return GameSourcePickerOutcome::Changed;
                }
            }
            _ => {}
        }
        GameSourcePickerOutcome::Unchanged
    }

    fn select_source(&mut self, path: String) -> GameSourcePickerOutcome {
        self.selected_path = Some(path);
        self.selected_engine = None;
        self.step = PickerStep::Engine;
        GameSourcePickerOutcome::Changed
    }

    fn cancel(&mut self) -> GameSourcePickerOutcome {
        self.dismiss(GameSourcePickerOutcome::Cancelled)
    }

    fn dismiss(&mut self, outcome: GameSourcePickerOutcome) -> GameSourcePickerOutcome {
        if let Some(modal) = &mut self.modal {
            modal.dismiss();
            if modal.route.is_mounted() {
                self.completion = Some(outcome);
                return GameSourcePickerOutcome::Changed;
            }
        }
        self.modal = None;
        outcome
    }

    pub fn take_completion(&mut self) -> Option<GameSourcePickerOutcome> {
        if self.modal.is_some() {
            None
        } else {
            self.completion.take()
        }
    }

    fn parent_directory(&self) -> Option<String> {
        let parent = Path::new(&self.current_dir).parent()?;
        self.roots
            .iter()
            .any(|root| parent.starts_with(root))
            .then(|| parent.to_string_lossy().into_owned())
    }

    fn open_directory(&mut self, path: String) {
        if path != self.current_dir {
            self.directory_generation += 1;
        }
        self.current_dir = path;
        self.error = None;
        self.entries.clear();
        self.reload();
    }

    fn reload(&mut self) {
        #[cfg(target_os = "android")]
        if !crate::android_host::has_all_files_access().unwrap_or(false) {
            self.entries.clear();
            self.error = Some(ANDROID_PERMISSION_ERROR.into());
            return;
        }
        match list_directory(&self.current_dir) {
            Ok(entries) => {
                self.entries = entries;
                self.error = None;
            }
            Err(message) => {
                self.entries.clear();
                self.error = Some(message);
            }
        }
    }

    pub fn view(
        &mut self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let Some(modal) = self.modal.as_ref().cloned() else {
            return host;
        };
        let viewport = AppDialogViewport {
            safe_top: self.system_insets.top as f32,
            safe_bottom: self.system_insets.bottom as f32,
            safe_left: self.system_insets.left as f32,
            safe_right: self.system_insets.right as f32,
            ..AppDialogViewport::new(Size::new(width, height))
        };
        let archive = self.step == PickerStep::Archive;
        let title_text = if archive {
            let name = self
                .selected_path
                .as_deref()
                .and_then(|p| Path::new(p).file_name())
                .map(|s| s.to_string_lossy())
                .unwrap_or_default();
            format!("解压 {name}？")
        } else {
            "游戏文件选择器".to_owned()
        };
        let preferred_width = if archive {
            (width - 32.0).min(568.0)
        } else if width < 700.0 {
            width - 32.0
        } else {
            (width - 48.0).min(900.0)
        };
        let Some(probe) = modal.geometry_at_width(
            viewport,
            DrawSize::new(f64::from(preferred_width), 0.0),
            f64::from(width),
        ) else {
            return host;
        };
        let content_width = Some((probe.body.width() - 48.0).max(0.0) as f32);
        let (title, title_height) = if archive {
            let (size, line, weight) = if DESKTOP_LAYOUT {
                (20.0, 28.0, 600.0)
            } else {
                (24.0, 32.0, 400.0)
            };
            let format = TextFormat {
                weight,
                line_height: Some(line / size),
                platform_even_leading: true,
                ..Default::default()
            };
            let h =
                measure_styled(font, theme, &title_text, size, content_width, Some(format)).height;
            (
                text(
                    "archive-title",
                    &title_text,
                    size,
                    ColorRole::OnSurface,
                    true,
                )
                .with_text_format(format),
                h,
            )
        } else {
            centered_dialog_title(
                DIALOG_KEY,
                &title_text,
                (probe.body.width() as f32 - 48.0).max(1.0),
                theme,
                font,
            )
        };
        let mut metrics = DialogChildMetrics {
            icon_height: (!archive).then_some(24.0),
            title_height: f64::from(title_height),
            content_height: f64::from((height * 0.5).clamp(160.0, 600.0)),
            actions_height: if DESKTOP_LAYOUT { 32.0 } else { 48.0 },
        };
        let archive_text = if archive {
            let engine = self.selected_engine.expect("selected engine").label();
            let mut description = format!(
                "已明确选择 {engine} 引擎。ZIP 需要先解压为真实游戏目录，此过程不会再次识别或替换引擎。"
            );
            if let Some(error) = &self.error {
                description.push_str(
                    "
",
                );
                description.push_str(error);
            }
            metrics.content_height = f64::from(
                measure_styled(font, theme, &description, 14.0, content_width, None)
                    .height
                    .max(44.0),
            );
            description
        } else {
            String::new()
        };
        let mut action =
            |key: &str, caption: &str, icon: Option<MaterialIcon>, filled: bool, disabled: bool| {
                let style = if filled {
                    ButtonStyle::Filled
                } else {
                    ButtonStyle::Text
                };
                let mut view = if DESKTOP_LAYOUT {
                    let mut button = MaterialButton::new(key, caption, style);
                    if let Some(icon) = icon {
                        button = button.icon(icon);
                    }
                    button
                        .disabled(disabled)
                        .loading(filled && self.is_extracting())
                        .view()
                } else {
                    let mut button =
                        AppExpressiveButton::new(caption, style).size(AppButtonSize::Small);
                    if let Some(icon) = icon {
                        button = button.icon(icon);
                    }
                    button
                        .disabled(disabled)
                        .loading(filled && self.is_extracting())
                        .material_icon_view(key)
                };
                let label =
                    measure_styled(font, theme, caption, 14.0, None, view.text_format).width;
                let width = if DESKTOP_LAYOUT {
                    label
                        + if icon.is_some() {
                            if filled { 50.0 } else { 46.0 }
                        } else {
                            20.0
                        }
                } else {
                    (label
                        + if icon.is_some() {
                            if filled { 66.0 } else { 54.0 }
                        } else {
                            24.0
                        })
                    .max(64.0)
                };
                view.layout.width = Some(width);
                AppDialogAction { view, width }
            };
        let mut actions = Vec::new();
        if self.step == PickerStep::Engine {
            actions.push(action(
                BACK_KEY,
                "重新选择",
                Some(MaterialIcon::ArrowBack),
                false,
                false,
            ));
        }
        actions.push(action(
            CANCEL_KEY,
            "取消",
            None,
            false,
            self.is_extracting(),
        ));
        if self.step != PickerStep::Browser {
            let label = if archive {
                "解压并添加"
            } else {
                self.confirm_label
            };
            let icon = if archive {
                MaterialIcon::UnarchiveOutlined
            } else {
                MaterialIcon::Add
            };
            actions.push(action(
                CONFIRM_KEY,
                label,
                Some(icon),
                true,
                self.selected_engine.is_none() || self.is_extracting(),
            ));
        }
        let intrinsic = DrawSize::new(
            f64::from(preferred_width),
            AppMaterialDialog::intrinsic_height(probe.body.width() as f32, metrics, &actions),
        );
        let Some(snapshot) = modal.geometry_at_width(viewport, intrinsic, f64::from(width)) else {
            return host;
        };
        let body_size = Size::new(snapshot.body.width() as f32, snapshot.body.height() as f32);
        // The AlertDialog scrolls the title and the fixed-height picker as a
        // unit when the action bar wraps on narrow screens.
        let inner = (body_size.width - 48.0).max(1.0);
        let dialog = AppMaterialDialog {
            semantic_title: title_text,
            ..AppMaterialDialog::default()
        };
        let content = match self.step {
            PickerStep::Browser | PickerStep::Engine => {
                let height = metrics.content_height as f32;
                let (step_size, step_height) = if DESKTOP_LAYOUT {
                    (13.0, 18.0)
                } else {
                    (14.0, 20.0)
                };
                let slot = Size::new(inner, (height - step_height - 8.0).max(1.0));
                let reduced = theme.config.reduce_motion;
                let (id, label, body) = if self.step == PickerStep::Browser {
                    (
                        "browser",
                        "第 1 步 · 选择文件或目录",
                        self.browser_content(inner, slot.height, reduced),
                    )
                } else {
                    (
                        "engine",
                        "第 2 步 · 选择运行引擎",
                        self.engine_content(inner, slot.height, theme, font),
                    )
                };
                let heading = text(
                    "game-source-step-label",
                    label,
                    step_size,
                    ColorRole::OnSurface,
                    false,
                )
                .with_text_format(TextFormat {
                    weight: if DESKTOP_LAYOUT { 600.0 } else { 500.0 },
                    line_height: Some(step_height / step_size),
                    platform_even_leading: true,
                    ..Default::default()
                })
                .with_layout(Layout {
                    width: Some(inner),
                    height: Some(step_height),
                    ..Default::default()
                });
                let content =
                    self.step_switch
                        .view("game-source-step-switcher", id, body, slot, reduced);
                View::group("game-source-steps", [heading, content]).with_layout(Layout {
                    width: Some(inner),
                    height: Some(height),
                    gap: 8.0,
                    ..Default::default()
                })
            }
            PickerStep::Archive => View::new("import-archive-message", Widget::Scroll)
                .with_layout(Layout {
                    width: Some(inner),
                    height: Some(metrics.content_height as f32),
                    ..Layout::default()
                })
                .with_children([text(
                    "import-archive-description",
                    &archive_text,
                    14.0,
                    if self.error.is_some() {
                        ColorRole::Error
                    } else {
                        ColorRole::OnSurfaceVariant
                    },
                    false,
                )
                .with_layout(Layout {
                    width: Some(inner),
                    ..Layout::default()
                })]),
        };
        let icon = (!archive).then(|| {
            let icon = if self.step == PickerStep::Engine {
                MaterialIcon::MemoryOutlined
            } else {
                MaterialIcon::FolderOpenOutlined
            };
            let glyph = View::new(
                "game-source-symbol",
                Widget::Icon {
                    icon,
                    color: ColorRole::Secondary,
                    size: 24.0,
                },
            )
            .with_layout(Layout {
                width: Some(24.0),
                height: Some(24.0),
                ..Default::default()
            });
            centered_row("game-source-symbol-row", glyph, inner)
        });
        let child = dialog.view(
            DIALOG_KEY, body_size, metrics, icon, title, content, actions,
        );
        let host = modal.mount_at_width(
            DIALOG_KEY,
            host,
            child,
            viewport,
            intrinsic,
            f64::from(width),
        );
        if !self.locations.is_visible() {
            return host;
        }
        let content = dialog.layout(snapshot.body, metrics).content;
        let button = if DESKTOP_LAYOUT { 32.0 } else { 48.0 };
        let path_top = content.y0 + if DESKTOP_LAYOUT { 26.0 } else { 28.0 };
        let trigger = Rect::new(
            content.x1 - 2.0 * button,
            path_top,
            content.x1 - button,
            path_top + button,
        );
        let window = Rect::new(0.0, 0.0, width.into(), height.into());
        let mut measure = |label: &str, size: f32| {
            let s = measure_styled(font, theme, label, size, None, None);
            DrawSize::new(s.width.into(), s.height.into())
        };
        let geometry = self.locations.geometry(
            trigger,
            window,
            Default::default(),
            DESKTOP_LAYOUT,
            theme.config.text_scale.into(),
            &mut measure,
        );
        if let Some(overlay) =
            self.locations
                .overlay_view(LOCATION_MENU, window, &geometry, &mut measure)
        {
            View::group("game-source-menu-host", [host, overlay]).with_layout(Layout {
                width: Some(width),
                height: Some(height),
                ..Default::default()
            })
        } else {
            host
        }
    }

    fn browser_content(&mut self, width: f32, height: f32, reduced: bool) -> View {
        let parent = self.parent_directory();
        let button = if DESKTOP_LAYOUT { 32.0 } else { 48.0 };
        let path_text = View::new(
            format!("{DIALOG_KEY}.current-path"),
            Widget::Text {
                text: self.current_dir.clone(),
                size: if DESKTOP_LAYOUT { 13.0 } else { 14.0 },
                color: ColorRole::OnSurface,
                heading: false,
            },
        )
        .with_text_format(TextFormat {
            overflow: TextOverflow::Ellipsis,
            line_height: Some(if DESKTOP_LAYOUT {
                18.0 / 13.0
            } else {
                20.0 / 14.0
            }),
            platform_even_leading: true,
            ..Default::default()
        })
        .with_layout(Layout {
            width: Some((width - button * 3.0).max(1.0)),
            height: Some(if DESKTOP_LAYOUT { 18.0 } else { 20.0 }),
            ..Layout::default()
        });
        let path_row = View::group(
            format!("{DIALOG_KEY}.path-row"),
            [
                MaterialIconButton::new(UP_KEY, "上一级", MaterialIcon::ArrowUpward)
                    .disabled(parent.is_none())
                    .page_action(),
                path_text,
                MaterialIconButton::new(
                    LOCATION_BUTTON,
                    "切换存储位置",
                    MaterialIcon::StorageOutlined,
                )
                .disabled(self.roots.is_empty())
                .page_action(),
                MaterialIconButton::new(REFRESH_KEY, "刷新", MaterialIcon::Refresh).page_action(),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            width: Some(width),
            height: Some(button),
            ..Layout::default()
        });
        let path_row = View::new(
            "game-source-path-surface",
            Widget::Surface {
                color: ColorRole::SurfaceContainerLowest,
                radius: 0.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(button),
            ..Layout::default()
        })
        .with_children([path_row]);
        let mut rows = Vec::new();
        if let Some(error) = &self.error {
            let glyph = View::new(
                "picker-directory-error",
                Widget::Icon {
                    icon: MaterialIcon::FolderOffOutlined,
                    size: 44.0,
                    color: ColorRole::OnSurfaceVariant,
                },
            )
            .with_layout(Layout {
                width: Some(44.0),
                height: Some(44.0),
                ..Layout::default()
            });
            rows.push(centered_row("game-source-error-symbol", glyph, width));
            rows.push(vertical_spacer("game-source-error-gap", 12.0));
            rows.push(text(
                &format!("{DIALOG_KEY}.error-text"),
                &format!("无法读取此目录，{error}"),
                14.0,
                ColorRole::Error,
                false,
            ));
            rows.push(vertical_spacer("game-source-retry-gap", 16.0));
            let retry = AppExpressiveButton::new("重试", ButtonStyle::Filled)
                .size(AppButtonSize::Small)
                .icon(MaterialIcon::Refresh)
                .view(RETRY_KEY);
            rows.push(centered_row("game-source-retry-row", retry, width));
        } else if self.entries.is_empty() {
            rows.push(text(
                &format!("{DIALOG_KEY}.empty-text"),
                "此目录没有可显示的游戏文件或子目录",
                14.0,
                ColorRole::OnSurfaceVariant,
                false,
            ));
        } else {
            for (index, entry) in self.entries.iter().enumerate() {
                if index > 0 {
                    rows.push(picker_divider(&format!("{ENTRY_PREFIX}{index}"), width));
                }
                let subtitle = if entry.is_directory {
                    "文件夹".to_owned()
                } else {
                    format_bytes(entry.size_bytes)
                };
                let icon = View::new(
                    format!("{ENTRY_PREFIX}{index}.icon"),
                    Widget::Icon {
                        icon: if entry.is_directory {
                            MaterialIcon::FolderOutlined
                        } else {
                            MaterialIcon::SportsEsportsOutlined
                        },
                        size: 24.0,
                        color: ColorRole::OnSurfaceVariant,
                    },
                )
                .with_semantics_excluded();
                let trailing = View::new(
                    format!("{ENTRY_PREFIX}{index}.trailing"),
                    Widget::Icon {
                        icon: if entry.is_directory {
                            MaterialIcon::ChevronRight
                        } else {
                            MaterialIcon::ArrowForward
                        },
                        size: 24.0,
                        color: ColorRole::OnSurfaceVariant,
                    },
                )
                .with_semantics_excluded();
                let tile = AppMasterDetailSelectionTile::new(entry.name.clone())
                    .subtitle(subtitle)
                    .leading(icon)
                    .trailing(trailing)
                    .min_tile_height(if DESKTOP_LAYOUT { 46.0 } else { 72.0 });
                let motion = AppMasterDetailSelectionTransition::new(false, false);
                let mut tile =
                    tile.view(&format!("{ENTRY_PREFIX}{index}"), &motion, DESKTOP_LAYOUT);
                tile.layout.width = Some(width);
                rows.push(tile);
            }
        }
        let copy_width = (width - 32.0).max(1.0);
        let narrow = copy_width < 520.0;
        let action_width = (if DESKTOP_LAYOUT { 141.0_f32 } else { 166.0 }).min(copy_width);
        let action_height = if DESKTOP_LAYOUT { 32.0 } else { 48.0 };
        let note_height = if DESKTOP_LAYOUT {
            18.0
        } else if narrow {
            40.0
        } else {
            20.0
        };
        let footer_height = 20.0 + action_height + if narrow { note_height + 8.0 } else { 0.0 };
        let body_height = (height - button - footer_height).max(1.0);
        let body = View::new(
            format!("{DIALOG_KEY}.entries.{}", self.directory_generation),
            Widget::Scroll,
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(body_height),
            ..Layout::default()
        })
        .with_children(rows);
        let id = format!(
            "directory-{}-{}",
            self.directory_generation,
            self.error.is_some()
        );
        let body = self.directory_switch.view(
            "built-in-file-page-switcher",
            &id,
            body,
            Size::new(width, body_height),
            reduced,
        );
        let note = text(
            &format!("{DIALOG_KEY}.footer-note"),
            "已隐藏无关、隐藏和系统文件；仅显示游戏入口与 ZIP 压缩包。",
            if DESKTOP_LAYOUT { 13.0 } else { 14.0 },
            ColorRole::OnSurface,
            false,
        )
        .with_text_format(TextFormat {
            line_height: Some(if DESKTOP_LAYOUT {
                18.0 / 13.0
            } else {
                20.0 / 14.0
            }),
            platform_even_leading: true,
            overflow: TextOverflow::Ellipsis,
            ..Default::default()
        })
        .with_layout(Layout {
            width: Some(if narrow {
                copy_width
            } else {
                copy_width - action_width - 12.0
            }),
            height: Some(note_height),
            ..Default::default()
        });
        let mut select = if DESKTOP_LAYOUT {
            MaterialButton::new(SELECT_DIRECTORY_KEY, "选择当前文件夹", ButtonStyle::Tonal)
                .icon(MaterialIcon::FolderOpen)
                .disabled(self.error.is_some())
                .view()
        } else {
            AppExpressiveButton::new("选择当前文件夹", ButtonStyle::Tonal)
                .size(AppButtonSize::Small)
                .icon(MaterialIcon::FolderOpen)
                .disabled(self.error.is_some())
                .material_icon_view(SELECT_DIRECTORY_KEY)
        };
        select.layout.width = Some(action_width);
        select.layout.height = Some(action_height);
        let contents = if narrow {
            let action = View::group(
                "game-source-directory-action",
                [
                    spacer("game-source-directory-align", copy_width - action_width),
                    select,
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                width: Some(copy_width),
                height: Some(action_height),
                ..Layout::default()
            });
            View::group("game-source-footer-column", [note, action]).with_layout(Layout {
                width: Some(copy_width),
                gap: 8.0,
                height: Some(footer_height - 20.0),
                ..Layout::default()
            })
        } else {
            View::group("game-source-footer-row", [note, select]).with_layout(Layout {
                direction: Direction::Row,
                width: Some(copy_width),
                height: Some(action_height),
                gap: 12.0,
                ..Layout::default()
            })
        };
        let footer = View::new(
            "game-source-footer",
            Widget::Surface {
                color: ColorRole::SurfaceContainerLow,
                radius: 0.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(footer_height),
            direction: Direction::Row,
            ..Layout::default()
        })
        .with_children([
            spacer("game-source-footer-left", 20.0),
            contents,
            spacer("game-source-footer-right", 12.0),
        ]);
        View::group(
            format!("{DIALOG_KEY}.browser-content"),
            [path_row, body, footer],
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Layout::default()
        })
    }

    fn engine_content(
        &mut self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let selected = self.selected_path.as_deref().unwrap_or_default();
        let icon = |key: &str, icon| {
            View::new(
                key,
                Widget::Icon {
                    icon,
                    size: 24.0,
                    color: ColorRole::OnSurfaceVariant,
                },
            )
            .with_layout(Layout {
                width: Some(24.0),
                height: Some(24.0),
                ..Layout::default()
            })
            .with_semantics_excluded()
        };
        let (path_size, path_line, path_inset) = if DESKTOP_LAYOUT {
            (13.0, 18.0, 50.0)
        } else {
            (14.0, 20.0, 80.0)
        };
        let (path_label, path_height) = crate::game_launcher_layout::fit_two_line_text(
            font,
            theme,
            selected,
            path_size,
            (width - path_inset).max(1.0),
            TextFormat {
                line_height: Some(path_line / path_size),
                letter_spacing: if DESKTOP_LAYOUT { 0.0 } else { 0.25 },
                platform_even_leading: true,
                ..Default::default()
            },
        );
        let selected_tile = AppMasterDetailSelectionTile::new("已选择")
            .leading(icon(
                "game-source-selected-icon",
                MaterialIcon::CheckCircleOutline,
            ))
            .subtitle(path_label)
            .view(
                "game-source-selected",
                &AppMasterDetailSelectionTransition::new(false, true),
                DESKTOP_LAYOUT,
            )
            .with_input_excluded();
        let row_height: f32 = if DESKTOP_LAYOUT { 46.0 } else { 72.0 };
        let selected_height =
            row_height.max(path_height + if DESKTOP_LAYOUT { 28.0 } else { 40.0 });
        let selected_card = View::new(
            "game-source-selected-surface",
            Widget::Surface {
                color: ColorRole::SurfaceContainerLowest,
                radius: 0.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(selected_height),
            ..Layout::default()
        })
        .with_children([selected_tile]);

        let inner = (width - 40.0).max(1.0);
        let heading = text(
            "game-source-engine-heading",
            "选择运行引擎",
            20.0,
            ColorRole::OnSurface,
            true,
        )
        .with_text_format(TextFormat {
            weight: 600.0,
            // The picker changes size and weight, inheriting bodyMedium's
            // height multiplier from the content slot of AlertDialog.
            line_height: Some(if DESKTOP_LAYOUT {
                18.0 / 13.0
            } else {
                20.0 / 14.0
            }),
            platform_even_leading: true,
            ..Default::default()
        });
        let note = "请按游戏实际类型手动选择；确认前不会预选任何引擎。";
        let (note_size, note_line) = if DESKTOP_LAYOUT {
            (13.0, 18.0)
        } else {
            (14.0, 20.0)
        };
        let note_style = TextFormat {
            line_height: Some(note_line / note_size),
            platform_even_leading: true,
            ..Default::default()
        };
        let note_height =
            measure_styled(font, theme, note, note_size, Some(inner), Some(note_style))
                .height
                .max(note_line);
        let hint = text(
            "game-source-engine-note",
            note,
            note_size,
            ColorRole::OnSurface,
            false,
        )
        .with_text_format(note_style)
        .with_layout(Layout {
            width: Some(inner),
            height: Some(note_height),
            ..Layout::default()
        });
        let instructions_height = 18.0 + 28.0 + 8.0 + note_height + 8.0;
        let instructions = View::group(
            "game-source-instructions",
            [
                vertical_spacer("game-source-intro-top", 18.0),
                heading,
                vertical_spacer("game-source-intro-gap", 8.0),
                hint,
            ],
        )
        .with_layout(Layout {
            width: Some(inner),
            height: Some(instructions_height),
            ..Layout::default()
        });
        let instructions = centered_row("game-source-intro-row", instructions, width);
        let list_height = (height - selected_height - instructions_height).max(1.0);
        let mut rows = Vec::new();
        for (index, radio) in self.engines.items.iter().enumerate() {
            let engine = GameEngineType::from_id(&radio.id).expect("registered engine");
            let key = format!("{ENGINE_PREFIX}{}", radio.id);
            if index > 0 {
                rows.push(picker_divider(&key, width));
            }
            let mut row = AppMasterDetailSelectionTile::new(engine.label())
                .subtitle(engine.runtime_label())
                .trailing(icon(&format!("{key}.memory"), MaterialIcon::MemoryOutlined))
                .min_tile_height(row_height)
                .radio_view(&key, radio, DESKTOP_LAYOUT);
            row.layout.width = Some(width);
            rows.push(row);
        }
        let list = View::new("game-source-engine-entries", Widget::Scroll)
            .with_layout(Layout {
                width: Some(width),
                height: Some(list_height),
                ..Layout::default()
            })
            .with_children(rows)
            .with_semantic_role(rustui::core::Role::Group);
        View::group(
            "game-source-engine-step",
            [selected_card, instructions, list],
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Layout::default()
        })
    }
}

fn picker_divider(key: &str, width: f32) -> View {
    let indent = width.min(56.0);
    let rule = View::new(
        format!("{key}.line"),
        Widget::Surface {
            color: ColorRole::OutlineVariant,
            radius: 0.0,
        },
    )
    .with_surface_alpha(0.7)
    .with_layout(Layout {
        width: Some(width - indent),
        height: Some(1.0),
        ..Layout::default()
    });
    View::group(
        format!("{key}.divider"),
        [spacer(format!("{key}.indent"), indent), rule],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(1.0),
        direction: Direction::Row,
        ..Layout::default()
    })
    .with_semantics_excluded()
}

fn text(key: &str, value: &str, size: f32, color: ColorRole, heading: bool) -> View {
    View::new(
        key,
        Widget::Text {
            text: value.into(),
            size,
            color,
            heading,
        },
    )
}

fn existing_roots() -> Vec<String> {
    let mut roots = Vec::new();
    #[cfg(target_os = "android")]
    {
        for candidate in ["/storage/emulated/0", "/sdcard", "/storage"] {
            if Path::new(candidate).is_dir() {
                roots.push(candidate.to_owned());
            }
        }
    }
    #[cfg(windows)]
    {
        for letter in b'A'..=b'Z' {
            let candidate = format!("{}:\\", letter as char);
            if Path::new(&candidate).is_dir() {
                roots.push(candidate);
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    if roots.is_empty() {
        if let Some(home) = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .filter(|value| !value.is_empty())
        {
            roots.push(PathBuf::from(home).to_string_lossy().into_owned());
        }
        roots.push(std::path::MAIN_SEPARATOR.to_string());
    }
    roots
}

fn source_root_label(root: &str) -> Option<String> {
    let named = match root {
        "/storage/emulated/0" => Some("内部存储"),
        "/sdcard" => Some("SD 卡"),
        "/storage" => Some("存储设备"),
        _ => None,
    };
    if let Some(label) = named {
        return Some(label.to_owned());
    }
    Path::new(root)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            let trimmed = root.trim_end_matches(['\\', '/']);
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        })
}

fn list_directory(path: &str) -> Result<Vec<SourceEntry>, String> {
    let directory = Path::new(path);
    let entries = fs::read_dir(directory).map_err(|error| error.to_string())?;
    let mut output = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if IGNORED_DIRECTORIES
                .iter()
                .any(|ignored| name.eq_ignore_ascii_case(ignored))
            {
                continue;
            }
            output.push(SourceEntry {
                name,
                path: entry.path().to_string_lossy().into_owned(),
                is_directory: true,
                size_bytes: 0,
            });
        } else if kind.is_file() && is_relevant_game_file(&name) {
            let size_bytes = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
            output.push(SourceEntry {
                name,
                path: entry.path().to_string_lossy().into_owned(),
                is_directory: false,
                size_bytes,
            });
        }
    }
    output.sort_by(|left, right| {
        right.is_directory.cmp(&left.is_directory).then_with(|| {
            left.name
                .to_ascii_lowercase()
                .cmp(&right.name.to_ascii_lowercase())
        })
    });
    Ok(output)
}

fn is_relevant_game_file(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    if lower.is_empty() || lower.starts_with('.') {
        return false;
    }
    if KNOWN_DATA_ENTRIES.contains(&lower.as_str()) {
        return true;
    }
    let Some((stem, extension)) = lower.rsplit_once('.') else {
        return false;
    };
    if !LAUNCH_EXTENSIONS.contains(&extension) {
        return false;
    }
    if matches!(extension, "exe" | "bat" | "cmd" | "com" | "msi")
        && (AUXILIARY_STEMS.iter().any(|prefix| {
            stem == *prefix
                || stem
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with(['.', '_', '-']))
        }) || (stem.starts_with("unins")
            && stem
                .chars()
                .skip(5)
                .all(|character| character.is_ascii_digit())))
    {
        return false;
    }
    true
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ROOT: AtomicU64 = AtomicU64::new(1);

    fn fixture(label: &str) -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "must-you-source-{label}-{}-{nonce}-{}",
            std::process::id(),
            NEXT_ROOT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn has_key(view: &View, key: &str) -> bool {
        view.key == key || view.children.iter().any(|child| has_key(child, key))
    }

    #[test]
    fn browser_filters_auxiliary_files_and_requires_manual_engine_choice() {
        let root = fixture("flow");
        fs::create_dir_all(root.join("GameDir")).unwrap();
        fs::write(root.join("GameDir/Game.exe"), b"fixture").unwrap();
        fs::write(root.join("launcher.exe"), b"fixture").unwrap();
        fs::write(root.join("setup.exe"), b"fixture").unwrap();
        fs::write(root.join("readme.md"), b"ignored").unwrap();
        fs::write(root.join("archive.zip"), b"zip").unwrap();

        let mut ui = GameSourcePickerUi::open(true, AppMaterialDialogMotion::Spatial);
        ui.open_directory(root.to_string_lossy().into_owned());
        let entries: Vec<_> = ui.entries.iter().map(|entry| entry.name.as_str()).collect();
        assert!(entries.contains(&"GameDir"));
        assert!(entries.contains(&"launcher.exe"));
        assert!(entries.contains(&"archive.zip"));
        assert!(!entries.contains(&"setup.exe"));
        assert!(!entries.contains(&"readme.md"));

        let theme = Theme::new(Default::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let view = ui.view(View::group("host", []), 1280.0, 820.0, &theme, &mut font);
        assert!(has_key(&view, &format!("{ENTRY_PREFIX}0")));

        let game_index = ui
            .entries
            .iter()
            .position(|entry| entry.name == "launcher.exe")
            .unwrap();
        let outcome = ui.handle_command(&Command::Click {
            key: format!("{ENTRY_PREFIX}{game_index}"),
        });
        assert_eq!(outcome, GameSourcePickerOutcome::Changed);
        assert_eq!(ui.step, PickerStep::Engine);
        assert!(
            ui.selected_path
                .as_deref()
                .is_some_and(|path| path.ends_with("launcher.exe"))
        );
        assert_eq!(ui.selected_engine, None);

        let view = ui.view(View::group("host", []), 1280.0, 820.0, &theme, &mut font);
        assert!(has_key(&view, &format!("{ENGINE_PREFIX}windows")));
        assert!(has_key(&view, &format!("{ENGINE_PREFIX}kr2")));
        assert!(has_key(&view, CONFIRM_KEY));

        let outcome = ui.handle_command(&Command::Click {
            key: format!("{ENGINE_PREFIX}kr2"),
        });
        assert_eq!(outcome, GameSourcePickerOutcome::Changed);
        assert_eq!(ui.selected_engine, Some(GameEngineType::Kr2));
        let outcome = ui.handle_command(&Command::Click {
            key: CONFIRM_KEY.into(),
        });
        match outcome {
            GameSourcePickerOutcome::Selected { path, engine } => {
                assert!(path.ends_with("launcher.exe"));
                assert_eq!(engine, GameEngineType::Kr2);
            }
            other => panic!("expected selected outcome, got {other:?}"),
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn directory_selection_and_back_to_browser_follow_source_steps() {
        let root = fixture("directory");
        let mut ui = GameSourcePickerUi::open(true, AppMaterialDialogMotion::Spatial);
        ui.open_directory(root.to_string_lossy().into_owned());
        let _ = ui.handle_command(&Command::Click {
            key: SELECT_DIRECTORY_KEY.into(),
        });
        assert_eq!(ui.step, PickerStep::Engine);
        assert_eq!(
            ui.selected_path.as_deref(),
            Some(root.to_string_lossy().as_ref())
        );
        let _ = ui.handle_command(&Command::Click {
            key: BACK_KEY.into(),
        });
        assert_eq!(ui.step, PickerStep::Browser);
        assert_eq!(ui.selected_path, None);
        let _ = ui.handle_command(&Command::Click {
            key: CANCEL_KEY.into(),
        });
        assert!(!ui.is_animating());
        assert!(ui.modal.is_none());
        fs::remove_dir_all(root).unwrap();
    }
}
