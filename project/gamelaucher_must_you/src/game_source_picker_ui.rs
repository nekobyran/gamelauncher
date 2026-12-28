//! Flutter `GameSourcePickerDialog` two-step source flow.
//!
//! Step one browses directories and allow-listed game entry files with
//! FlutterDesign selection tiles. Step two requires the user to choose a
//! runtime engine explicitly. Packaging keeps the editor's engine and skips step two.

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
        controls::{
            AppDialogAction, AppDialogViewport, AppMaterialDialog, AppMaterialDialogModal,
            AppMaterialDialogMotion, AppMaterialModalEvent, DialogChildMetrics, DialogPresentation,
            show_app_material_dialog_with_motion,
        },
        settings::{AppMasterDetailSelectionTile, AppMasterDetailSelectionTransition},
    },
    material::{AppButtonSize, AppExpressiveButton, Theme, measure_styled},
    render::{CpuRenderer, Size as DrawSize},
};

use crate::{game_launcher_layout::MaterialIconButton, package_editor::GameEngineType};

#[path = "package_source_candidates.rs"]
mod package_source_candidates;
pub(crate) use package_source_candidates::package_start_files;

const DIALOG_KEY: &str = "game-source-picker";
const UP_KEY: &str = "game-source-picker-up";
const REFRESH_KEY: &str = "game-source-picker-refresh";
const SELECT_DIRECTORY_KEY: &str = "game-source-picker-select-directory";
const CANCEL_KEY: &str = "game-source-picker-cancel";
const BACK_KEY: &str = "game-source-picker-back";
const CONFIRM_KEY: &str = "game-source-picker-confirm";
const ENGINE_PREFIX: &str = "game-source-engine-";
const ENTRY_PREFIX: &str = "game-source-picker-entry-";
const ROOT_PREFIX: &str = "game-source-picker-root-";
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
    step: PickerStep,
    current_dir: String,
    roots: Vec<String>,
    entries: Vec<SourceEntry>,
    selected_path: Option<String>,
    selected_engine: Option<GameEngineType>,
    package_engine: Option<GameEngineType>,
    error: Option<String>,
    confirm_label: &'static str,
    unpack: Option<std::sync::mpsc::Receiver<Result<PathBuf, String>>>,
}

impl GameSourcePickerUi {
    pub fn open(reduce_motion: bool, dialog_motion: AppMaterialDialogMotion) -> Self {
        Self::open_browser(None, reduce_motion, dialog_motion)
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

    pub fn open_for_package(
        engine: GameEngineType,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) -> Self {
        Self::open_browser(Some(engine), reduce_motion, dialog_motion)
    }

    fn open_browser(
        package_engine: Option<GameEngineType>,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) -> Self {
        let roots = existing_roots();
        #[cfg(target_os = "android")]
        let current_dir = roots
            .first()
            .cloned()
            .unwrap_or_else(|| "/storage/emulated/0".into());
        #[cfg(not(target_os = "android"))]
        let current_dir = std::env::current_dir()
            .ok()
            .map(|path| path.to_string_lossy().into_owned())
            .or_else(|| roots.first().cloned())
            .unwrap_or_else(|| ".".into());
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
            step: PickerStep::Browser,
            current_dir,
            roots,
            entries: Vec::new(),
            selected_path: None,
            selected_engine: None,
            package_engine,
            confirm_label: "确认添加",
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
        if self.is_extracting() {
            return GameSourcePickerOutcome::Unchanged;
        }
        match command {
            Command::Back => return self.cancel(),
            Command::Click { key } if key == CANCEL_KEY => return self.cancel(),
            Command::Click { key } if key == UP_KEY => {
                if let Some(parent) = parent_directory(&self.current_dir) {
                    self.open_directory(parent);
                    return GameSourcePickerOutcome::Changed;
                }
            }
            Command::Click { key } if key == REFRESH_KEY => {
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
                return GameSourcePickerOutcome::Changed;
            }
            Command::Click { key } if key == CONFIRM_KEY => {
                if let (Some(path), Some(engine)) = (&self.selected_path, self.selected_engine) {
                    let path = path.clone();
                    if self.step == PickerStep::Archive {
                        self.extract(path);
                        return GameSourcePickerOutcome::Changed;
                    }
                    if Path::new(&path)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
                    {
                        self.error = None;
                        self.step = PickerStep::Archive;
                        return GameSourcePickerOutcome::Changed;
                    }
                    self.modal = None;
                    return GameSourcePickerOutcome::Selected { path, engine };
                }
            }
            Command::Click { key } => {
                if let Some(index) = key
                    .strip_prefix(ROOT_PREFIX)
                    .and_then(|value| value.parse::<usize>().ok())
                    && let Some(root) = self.roots.get(index).cloned()
                {
                    self.open_directory(root);
                    return GameSourcePickerOutcome::Changed;
                }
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
                if let Some(engine) = key
                    .strip_prefix(ENGINE_PREFIX)
                    .and_then(GameEngineType::from_id)
                {
                    self.selected_engine = Some(engine);
                    return GameSourcePickerOutcome::Changed;
                }
            }
            _ => {}
        }
        GameSourcePickerOutcome::Unchanged
    }

    fn select_source(&mut self, path: String) -> GameSourcePickerOutcome {
        if let Some(engine) = self.package_engine {
            self.modal = None;
            return GameSourcePickerOutcome::Selected { path, engine };
        }
        self.selected_path = Some(path);
        self.selected_engine = None;
        self.step = PickerStep::Engine;
        GameSourcePickerOutcome::Changed
    }

    fn cancel(&mut self) -> GameSourcePickerOutcome {
        self.modal = None;
        GameSourcePickerOutcome::Cancelled
    }

    fn open_directory(&mut self, path: String) {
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
        match list_directory(&self.current_dir, self.package_engine) {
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
        &self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let Some(modal) = self.modal.as_ref() else {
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
        let (title_size, title_line, weight) = if crate::game_launcher_layout::DESKTOP_LAYOUT {
            (20.0, 28.0, 600.0)
        } else {
            (24.0, 32.0, 400.0)
        };
        let title_format = TextFormat {
            weight,
            line_height: Some(title_line / title_size),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let title_height = measure_styled(
            font,
            theme,
            &title_text,
            title_size,
            content_width,
            Some(title_format),
        )
        .height
        .max(title_line);
        let mut metrics = DialogChildMetrics {
            icon_height: None,
            title_height: f64::from(title_height),
            content_height: f64::from((height * 0.5).clamp(160.0, 600.0)),
            actions_height: 48.0,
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
        let action_width = |caption: &str, font: &mut CpuRenderer| -> f32 {
            let format = TextFormat {
                weight: 500.0,
                line_height: Some(20.0 / 14.0),
                platform_even_leading: true,
                ..TextFormat::default()
            };
            (measure_styled(font, theme, caption, 14.0, None, Some(format)).width + 48.0).max(64.0)
        };
        let mut actions = Vec::new();
        if self.step == PickerStep::Engine {
            let width = action_width("重新选择", font) + 32.0;
            actions.push(AppDialogAction {
                view: AppExpressiveButton::new("重新选择", ButtonStyle::Text)
                    .icon(MaterialIcon::ArrowBackRounded)
                    .width(width)
                    .view(BACK_KEY),
                width,
            });
        }
        let cancel_width = action_width("取消", font);
        actions.push(AppDialogAction {
            view: AppExpressiveButton::new("取消", ButtonStyle::Text)
                .disabled(self.is_extracting())
                .width(cancel_width)
                .view(CANCEL_KEY),
            width: cancel_width,
        });
        if self.step != PickerStep::Browser {
            let caption = if archive {
                "解压并添加"
            } else {
                self.confirm_label
            };
            let confirm_width = action_width(caption, font) + 32.0;
            actions.push(AppDialogAction {
                view: AppExpressiveButton::new(caption, ButtonStyle::Filled)
                    .icon(if archive {
                        MaterialIcon::UnarchiveOutlined
                    } else {
                        MaterialIcon::AddRounded
                    })
                    .loading(self.is_extracting())
                    .disabled(self.selected_engine.is_none() || self.is_extracting())
                    .width(confirm_width)
                    .view(CONFIRM_KEY),
                width: confirm_width,
            });
        }
        let intrinsic = DrawSize::new(
            f64::from(preferred_width),
            AppMaterialDialog::intrinsic_height(probe.body.width() as f32, metrics, &actions),
        );
        let Some(snapshot) = modal.geometry_at_width(viewport, intrinsic, f64::from(width)) else {
            return host;
        };
        let body_size = Size::new(snapshot.body.width() as f32, snapshot.body.height() as f32);
        let chrome = intrinsic.height - metrics.content_height;
        let minimum = if archive {
            0.0
        } else if self.step == PickerStep::Browser {
            232.0
        } else {
            160.0
        };
        metrics.content_height = (snapshot.body.height() - chrome).max(minimum);
        let inner = (body_size.width - 48.0).max(1.0);
        let dialog = AppMaterialDialog {
            semantic_title: title_text.clone(),
            ..AppMaterialDialog::default()
        };
        let title = View::new(
            format!("{DIALOG_KEY}.title"),
            Widget::Text {
                text: title_text,
                size: title_size,
                color: ColorRole::OnSurface,
                heading: true,
            },
        )
        .with_text_format(title_format);
        let content = match self.step {
            PickerStep::Browser => self.browser_content(inner, metrics.content_height as f32),
            PickerStep::Engine => self.engine_content(inner, metrics.content_height as f32),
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
        let child = dialog.view(
            DIALOG_KEY, body_size, metrics, None, title, content, actions,
        );
        modal.mount_at_width(
            DIALOG_KEY,
            host,
            child,
            viewport,
            intrinsic,
            f64::from(width),
        )
    }

    fn browser_content(&self, width: f32, height: f32) -> View {
        let step = text(
            &format!("{DIALOG_KEY}.browser-step-label"),
            if self.package_engine.is_some() {
                "选择打包文件或目录"
            } else {
                "第 1 步 · 选择文件或目录"
            },
            14.0,
            ColorRole::OnSurface,
            true,
        );
        let parent = parent_directory(&self.current_dir);
        let path_text = View::new(
            format!("{DIALOG_KEY}.current-path"),
            Widget::Text {
                text: self.current_dir.clone(),
                size: 13.0,
                color: ColorRole::OnSurfaceVariant,
                heading: false,
            },
        )
        .with_text_format(TextFormat {
            overflow: TextOverflow::Ellipsis,
            ..Default::default()
        })
        .with_layout(Layout {
            width: Some((width - 104.0).max(1.0)),
            height: Some(20.0),
            ..Layout::default()
        });
        let path_row = View::group(
            format!("{DIALOG_KEY}.path-row"),
            [
                MaterialIconButton::new(UP_KEY, "上一级", MaterialIcon::ArrowUpwardRounded)
                    .disabled(parent.is_none())
                    .view(),
                path_text,
                MaterialIconButton::new(REFRESH_KEY, "刷新", MaterialIcon::Refresh).view(),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            width: Some(width),
            height: Some(48.0),
            gap: 4.0,
            ..Layout::default()
        });
        let root_buttons: Vec<View> = self
            .roots
            .iter()
            .enumerate()
            .filter_map(|(index, root)| {
                let label = source_root_label(root)?;
                Some(
                    AppExpressiveButton::new(label, ButtonStyle::Text)
                        .size(AppButtonSize::Small)
                        .view(&format!("{ROOT_PREFIX}{index}")),
                )
            })
            .collect();
        let roots_row =
            View::group(format!("{DIALOG_KEY}.roots"), root_buttons).with_layout(Layout {
                direction: Direction::Wrap,
                width: Some(width),
                gap: 0.0,
                ..Layout::default()
            });
        let mut rows = vec![roots_row];
        if let Some(error) = &self.error {
            rows.push(text(
                &format!("{DIALOG_KEY}.error-text"),
                &format!("无法读取此目录，{error}"),
                14.0,
                ColorRole::Error,
                false,
            ));
        } else if self.entries.is_empty() {
            rows.push(text(
                &format!("{DIALOG_KEY}.empty-text"),
                "此目录没有可显示的游戏文件或子目录",
                14.0,
                ColorRole::OnSurfaceVariant,
                false,
            ));
        } else {
            rows.extend(self.entries.iter().enumerate().map(|(index, entry)| {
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
                            MaterialIcon::DescriptionOutlined
                        },
                        size: 20.0,
                        color: ColorRole::OnSurfaceVariant,
                    },
                )
                .with_semantics_excluded();
                let trailing = View::new(
                    format!("{ENTRY_PREFIX}{index}.trailing"),
                    Widget::Icon {
                        icon: if entry.is_directory {
                            MaterialIcon::ChevronRightRounded
                        } else {
                            MaterialIcon::ArrowForwardRounded
                        },
                        size: 20.0,
                        color: ColorRole::OnSurfaceVariant,
                    },
                )
                .with_semantics_excluded();
                let tile = AppMasterDetailSelectionTile::new(entry.name.clone())
                    .subtitle(subtitle)
                    .leading(icon)
                    .trailing(trailing)
                    .min_tile_height(48.0);
                let motion = AppMasterDetailSelectionTransition::new(false, false);
                let mut tile = tile.view(&format!("{ENTRY_PREFIX}{index}"), &motion, true);
                tile.layout.width = Some(width);
                tile
            }));
        }
        let hint = match self.package_engine {
            Some(engine) => format!("仅显示适用于 {} 的游戏入口与 ZIP 压缩包。", engine.label()),
            None => "仅显示游戏入口与 ZIP 压缩包，已隐藏无关文件和系统文件。".into(),
        };
        let note = text(
            &format!("{DIALOG_KEY}.footer-note"),
            &hint,
            12.0,
            ColorRole::OnSurfaceVariant,
            false,
        );
        let narrow = width < 520.0;
        let mut button = AppExpressiveButton::new("选择当前文件夹", ButtonStyle::Tonal)
            .size(AppButtonSize::Small)
            .disabled(self.error.is_some())
            .width(if narrow { width } else { 196.0 });
        if width >= 160.0 {
            button = button.icon(MaterialIcon::FolderOpenRounded);
        }
        let button = button.view(SELECT_DIRECTORY_KEY);
        let footer = if narrow {
            rows.push(note);
            button
        } else {
            let mut note = note;
            note.layout.grow = 1.0;
            View::group(format!("{DIALOG_KEY}.browser-footer"), [note, button]).with_layout(
                Layout {
                    direction: Direction::Row,
                    width: Some(width),
                    height: Some(48.0),
                    gap: 8.0,
                    ..Layout::default()
                },
            )
        };
        let body = View::new(format!("{DIALOG_KEY}.entries"), Widget::Scroll)
            .with_layout(Layout {
                width: Some(width),
                grow: 1.0,
                ..Layout::default()
            })
            .with_children(rows);
        View::group(
            format!("{DIALOG_KEY}.browser-content"),
            [step, path_row, body, footer],
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            gap: 4.0,
            ..Layout::default()
        })
    }

    fn engine_content(&self, width: f32, height: f32) -> View {
        let step = text(
            &format!("{DIALOG_KEY}.engine-step-label"),
            "第 2 步 · 选择运行引擎",
            14.0,
            ColorRole::OnSurface,
            true,
        );
        let selected_path = self.selected_path.clone().unwrap_or_default();
        let selected_card = View::new(
            format!("{DIALOG_KEY}.selected-path-surface"),
            Widget::Surface {
                color: ColorRole::SurfaceContainerLow,
                radius: 10.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            padding: 10.0,
            ..Layout::default()
        })
        .with_children([View::group(
            format!("{DIALOG_KEY}.selected-path"),
            [
                text(
                    &format!("{DIALOG_KEY}.selected-path-label"),
                    "已选择",
                    12.0,
                    ColorRole::OnSurfaceVariant,
                    false,
                ),
                text(
                    &format!("{DIALOG_KEY}.selected-path-value"),
                    &selected_path,
                    13.0,
                    ColorRole::OnSurface,
                    false,
                )
                .with_text_format(TextFormat {
                    overflow: TextOverflow::Ellipsis,
                    line_height: Some(18.0 / 13.0),
                    ..Default::default()
                })
                .with_layout(Layout {
                    width: Some((width - 20.0).max(1.0)),
                    height: Some(36.0),
                    ..Default::default()
                }),
            ],
        )]);
        let engine_heading = text(
            &format!("{DIALOG_KEY}.engine-heading"),
            "选择运行引擎",
            18.0,
            ColorRole::OnSurface,
            true,
        );
        let engine_note = text(
            &format!("{DIALOG_KEY}.engine-note"),
            "请按游戏实际类型手动选择；确认前不会预选任何引擎。",
            12.0,
            ColorRole::OnSurfaceVariant,
            false,
        );
        let choices: Vec<GameEngineType> = std::iter::once(GameEngineType::Windows)
            .chain(
                GameEngineType::ALL
                    .into_iter()
                    .filter(|engine| *engine != GameEngineType::Windows),
            )
            .collect();
        let rows: Vec<View> = choices
            .into_iter()
            .map(|engine| {
                let key = format!("{ENGINE_PREFIX}{}", engine.id());
                let selected = self.selected_engine == Some(engine);
                let leading = View::new(
                    format!("{key}.icon"),
                    Widget::Icon {
                        icon: MaterialIcon::StorageRounded,
                        size: 20.0,
                        color: if selected {
                            ColorRole::Primary
                        } else {
                            ColorRole::OnSurfaceVariant
                        },
                    },
                )
                .with_semantics_excluded();
                let trailing = View::new(
                    format!("{key}.radio"),
                    Widget::Radio {
                        label: engine.label().into(),
                        selected,
                    },
                )
                .with_layout(Layout {
                    width: Some(24.0),
                    height: Some(24.0),
                    ..Layout::default()
                })
                .with_semantics_excluded();
                let motion = AppMasterDetailSelectionTransition::new(selected, false);
                let tile = AppMasterDetailSelectionTile::new(engine.label())
                    .subtitle(engine.runtime_label())
                    .leading(leading)
                    .trailing(trailing)
                    .min_tile_height(52.0);
                let mut view = tile.view(&key, &motion, true);
                if selected {
                    view.surface_alpha = Some(1.0);
                }
                view.layout.width = Some(width);
                view
            })
            .collect();
        let list = View::new(format!("{DIALOG_KEY}.engine-entries"), Widget::Scroll)
            .with_layout(Layout {
                width: Some(width),
                grow: 1.0,
                gap: 4.0,
                ..Layout::default()
            })
            .with_children(
                [selected_card, engine_heading, engine_note]
                    .into_iter()
                    .chain(rows),
            );
        View::group(format!("{DIALOG_KEY}.engine-content"), [step, list]).with_layout(Layout {
            width: Some(width),
            height: Some(height),
            gap: 4.0,
            ..Layout::default()
        })
    }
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

fn parent_directory(path: &str) -> Option<String> {
    let path = Path::new(path);
    let parent = path.parent()?;
    if parent.as_os_str().is_empty() || parent == path {
        None
    } else {
        Some(parent.to_string_lossy().into_owned())
    }
}

fn list_directory(
    path: &str,
    package_engine: Option<GameEngineType>,
) -> Result<Vec<SourceEntry>, String> {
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
            if let Some(engine) = package_engine {
                let lower = name.to_ascii_lowercase();
                if !lower.ends_with(".zip")
                    && !package_source_candidates::matches_engine(&lower, engine)
                {
                    continue;
                }
            }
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
