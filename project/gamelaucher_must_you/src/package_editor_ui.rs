//! Flutter `PackageGameEditorDialog` as a full-window shared-component form.
//!
//! Submission runs the real `package_editor` validation, writes the production
//! request manifest, and hands a job to the background packaging executor.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

use rustui::{
    core::{
        ButtonStyle, ColorRole, Command, Direction, Layout, MaterialIcon, Size, Snapshot,
        TextFormat, View, Widget, model::TextOverflow,
    },
    flutterdesign::{
        controls::{
            AppAnchoredDropdown, AppDropdownItem, AppFileFilter, AppFilePickerButton,
            AppFilePickerMotion, DropdownOutput, DropdownUiContent, DropdownUiOptions,
            FilePickerEvent, FilePickerReply, FilePickerWork, IoAppFileBrowserPlatform,
        },
        settings::{AppPageHeader, AppSettingsSectionCard},
    },
    material::{AppExpressiveButton, Theme},
    render::{CpuRenderer, Rect, Size as DrawSize, TextStyle},
};
use time::OffsetDateTime;

use crate::{
    package_editor::{
        AndroidAbi, AndroidPackageCustomization, DirectPackageCustomization,
        DirectPackageTargetPlan, GameEngineType, PackageGameEditorResult, PackageHost,
        RuntimePlatform, default_application_id, default_request_output_root,
        prepare_package_request_for_host, target_plans_for_host,
    },
    package_executor::PackageJobSpec,
    package_history_ui::{PackageTask, PackageTaskStatus},
    state::AppState,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageEditorOutcome {
    Unchanged,
    Changed,
    Cancelled,
    Submitted,
}

struct EditorDropdown {
    base: String,
    menu: AppAnchoredDropdown<String>,
    item_ids: Vec<String>,
    trigger: Rect,
}

pub struct PackageEditorUi {
    title: String,
    application_id: String,
    engine: GameEngineType,
    source_path: String,
    package_path: String,
    start_file: String,
    target_platform: RuntimePlatform,
    abi: AndroidAbi,
    version_name: String,
    version_code: String,
    min_sdk: String,
    target_sdk: String,
    icon_path: String,
    output_root: String,
    message: Option<String>,
    dropdowns: HashMap<String, EditorDropdown>,
    icon_picker: Option<AppFilePickerButton>,
    icon_picker_sender: Sender<FilePickerReply>,
    icon_picker_receiver: Receiver<FilePickerReply>,
    icon_picker_motion: AppFilePickerMotion,
    pending_icon_picker_requests: usize,
    viewport: Rect,
    last_job: Option<PackageJobSpec>,
}

impl PackageEditorUi {
    pub fn new(state: &AppState) -> Self {
        let game = state
            .selected_game_path
            .as_deref()
            .and_then(|path| state.games.iter().find(|game| game.path == path))
            .or_else(|| state.games.first());
        let (icon_picker_sender, icon_picker_receiver) = mpsc::channel();
        let mut ui = Self {
            title: String::new(),
            application_id: String::new(),
            engine: GameEngineType::Windows,
            source_path: String::new(),
            package_path: String::new(),
            start_file: String::new(),
            target_platform: RuntimePlatform::Android,
            abi: AndroidAbi::Arm64V8a,
            version_name: "1.0.0".into(),
            version_code: "1".into(),
            min_sdk: "24".into(),
            target_sdk: "36".into(),
            icon_path: String::new(),
            output_root: default_request_output_root(&documents_root())
                .to_string_lossy()
                .into_owned(),
            message: None,
            dropdowns: HashMap::new(),
            icon_picker: None,
            icon_picker_sender,
            icon_picker_receiver,
            icon_picker_motion: AppFilePickerMotion::new_for_presentation(true, true),
            pending_icon_picker_requests: 0,
            viewport: Rect::new(0.0, 0.0, 1280.0, 820.0),
            last_job: None,
        };
        if let Some(game) = game {
            ui.title = if game.title.trim().is_empty() {
                Path::new(&game.path)
                    .file_stem()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "未命名游戏".into())
            } else {
                game.title.clone()
            };
            let path = Path::new(&game.path);
            if path.is_dir() {
                ui.source_path = game.path.clone();
                ui.package_path = game.path.clone();
            } else if path.is_file() {
                ui.source_path = game.path.clone();
                ui.package_path = path
                    .parent()
                    .map(|parent| parent.to_string_lossy().into_owned())
                    .unwrap_or_default();
            }
            ui.engine = package_engine_from_hint(game.engine.as_deref());
            ui.start_file = game.launch_target.clone().unwrap_or_else(|| {
                if path.is_file() {
                    path.file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default()
                } else {
                    String::new()
                }
            });
            ui.application_id = default_application_id(&ui.title, ui.engine);
            if ui.engine.uses_wine_compatibility_runtime() {
                ui.min_sdk = "29".into();
            }
        }
        ui
    }

    pub fn take_job(&mut self) -> Option<PackageJobSpec> {
        self.last_job.take()
    }

    pub fn has_overlay(&self) -> bool {
        self.icon_picker.is_some()
            || self
                .dropdowns
                .values()
                .any(|dropdown| dropdown.menu.overlay_visible())
    }

    fn dispatch_dropdown(
        &mut self,
        command: &Command,
        reduce_motion: bool,
    ) -> Option<(String, String)> {
        let ids: Vec<String> = self.dropdowns.keys().cloned().collect();
        for id in ids {
            let viewport = self.viewport;
            let dispatch = {
                let Some(dropdown) = self.dropdowns.get_mut(&id) else {
                    continue;
                };
                let mut options =
                    DropdownUiOptions::new(&dropdown.base, dropdown.trigger, viewport);
                options.reduced_motion = reduce_motion;
                options.item_ids = &dropdown.item_ids;
                options.text_format = Some(dropdown_text_format());
                dropdown.menu.handle_command(options, command)
            };
            if dispatch.handled {
                if let Some(DropdownOutput::Selected(value)) = dispatch.output {
                    return Some((id, value));
                }
                return Some((id, String::new()));
            }
        }
        None
    }

    pub fn handle_command(
        &mut self,
        command: &Command,
        state: &AppState,
        reduce_motion: bool,
    ) -> PackageEditorOutcome {
        if self.icon_picker.is_some() {
            let events = if matches!(command, Command::Back) {
                self.icon_picker
                    .as_mut()
                    .and_then(AppFilePickerButton::handle_system_back)
                    .unwrap_or_default()
            } else {
                self.icon_picker
                    .as_mut()
                    .map(|picker| picker.handle_command("package-editor-icon-picker", command))
                    .unwrap_or_default()
            };
            return if self.process_icon_picker_events(events) {
                PackageEditorOutcome::Changed
            } else {
                PackageEditorOutcome::Unchanged
            };
        }
        if let Some((id, value)) = self.dispatch_dropdown(command, reduce_motion) {
            if !value.is_empty() {
                match id.as_str() {
                    "package-editor-engine" => {
                        if let Some(engine) = GameEngineType::from_id(&value) {
                            self.engine = engine;
                            self.application_id = default_application_id(&self.title, engine);
                            if engine.uses_wine_compatibility_runtime() {
                                self.min_sdk = self
                                    .min_sdk
                                    .parse::<i32>()
                                    .ok()
                                    .map_or_else(|| "29".into(), |value| value.max(29).to_string());
                            }
                        }
                    }
                    "package-editor-target" => {
                        if let Some(platform) = platform_from_id(&value) {
                            self.target_platform = platform;
                        }
                    }
                    "package-editor-abi" => {
                        if let Some(abi) = AndroidAbi::parse_user_value(&value) {
                            self.abi = abi;
                        }
                    }
                    _ => {}
                }
            }
            return PackageEditorOutcome::Changed;
        }
        if matches!(command, Command::Back)
            || matches!(command, Command::Click { key } if key == "package-editor-header.back" || key == "package-editor-cancel")
        {
            return PackageEditorOutcome::Cancelled;
        }
        if matches!(command, Command::Click { key } if key == "package-editor-icon-browse") {
            self.open_icon_picker(reduce_motion);
            return PackageEditorOutcome::Changed;
        }
        match command {
            Command::ChangeText { key, value } => {
                let changed = match key.as_str() {
                    "package-editor-title" => {
                        self.title = value.clone();
                        true
                    }
                    "package-editor-application-id" => {
                        self.application_id = value.clone();
                        true
                    }
                    "package-editor-source" => {
                        self.source_path = value.clone();
                        true
                    }
                    "package-editor-package-path" => {
                        self.package_path = value.clone();
                        true
                    }
                    "package-editor-start-file" => {
                        self.start_file = value.clone();
                        true
                    }
                    "package-editor-version-name" => {
                        self.version_name = value.clone();
                        true
                    }
                    "package-editor-version-code" => {
                        self.version_code = value.clone();
                        true
                    }
                    "package-editor-min-sdk" => {
                        self.min_sdk = value.clone();
                        true
                    }
                    "package-editor-target-sdk" => {
                        self.target_sdk = value.clone();
                        true
                    }
                    "package-editor-icon-path" => {
                        self.icon_path = value.clone();
                        true
                    }
                    "package-editor-output-root" => {
                        self.output_root = value.clone();
                        true
                    }
                    _ => false,
                };
                if changed {
                    self.message = None;
                    PackageEditorOutcome::Changed
                } else {
                    PackageEditorOutcome::Unchanged
                }
            }
            Command::Click { key } if key == "package-editor-submit" => {
                self.submit(state);
                PackageEditorOutcome::Submitted
            }
            _ => PackageEditorOutcome::Unchanged,
        }
    }

    fn submit(&mut self, state: &AppState) {
        let parse_optional_i64 = |raw: &str, label: &str| -> Result<Option<i64>, String> {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            trimmed
                .parse::<i64>()
                .map(Some)
                .map_err(|_| format!("{label} 必须是整数"))
        };
        let parse_optional_i32 = |raw: &str, label: &str| -> Result<Option<i32>, String> {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            trimmed
                .parse::<i32>()
                .map(Some)
                .map_err(|_| format!("{label} 必须是整数"))
        };
        let version_code = match parse_optional_i64(&self.version_code, "versionCode") {
            Ok(value) => value,
            Err(message) => {
                self.message = Some(message);
                return;
            }
        };
        let min_sdk = match parse_optional_i32(&self.min_sdk, "minSdk") {
            Ok(value) => value,
            Err(message) => {
                self.message = Some(message);
                return;
            }
        };
        let target_sdk = match parse_optional_i32(&self.target_sdk, "targetSdk") {
            Ok(value) => value,
            Err(message) => {
                self.message = Some(message);
                return;
            }
        };
        let customization = DirectPackageCustomization {
            application_id: non_empty(&self.application_id),
            game_title: non_empty(&self.title),
            icon_path: non_empty(&self.icon_path),
            virtual_control_profile: None,
            android_package: AndroidPackageCustomization {
                version_name: non_empty(&self.version_name),
                version_code,
                min_sdk,
                target_sdk,
            },
        };
        let result = PackageGameEditorResult {
            source_path: self.source_path.trim().into(),
            package_path: self.package_path.trim().into(),
            engine: self.engine,
            runtime_variant: None,
            start_file: non_empty(&self.start_file),
            target_platform: self.target_platform,
            selected_android_abis: vec![self.abi],
            customization,
            runtime_settings: match serde_json::to_value(&state.settings) {
                Ok(value) => value,
                Err(error) => {
                    self.message = Some(format!("无法序列化运行设置：{error}"));
                    return;
                }
            },
        };
        let host = PackageHost::current();
        let prepared = match prepare_package_request_for_host(
            &result,
            &state.settings,
            OffsetDateTime::now_utc(),
            host,
        ) {
            Ok(prepared) => prepared,
            Err(error) => {
                self.message = Some(format!("无法生成打包请求：{error}"));
                return;
            }
        };
        let output_root = PathBuf::from(self.output_root.trim());
        if output_root.as_os_str().is_empty() {
            self.message = Some("必须填写请求输出目录".into());
            return;
        }
        match prepared.write_atomic(&output_root) {
            Ok(written) => {
                let title = if result
                    .customization
                    .game_title
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty())
                {
                    self.title.trim().to_owned()
                } else {
                    "未命名游戏".into()
                };
                let task_id = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |duration| duration.as_micros() as u64);
                let initial_task = PackageTask {
                    id: task_id,
                    title: format!("{title} 直装打包"),
                    status: PackageTaskStatus::Queued,
                    progress: Some(0.05),
                    detail: format!(
                        "{} · {} · 已写入请求，等待启动打包脚本：{}",
                        self.target_platform.display_label(),
                        self.engine.label(),
                        written.request_path.display()
                    ),
                };
                self.last_job = Some(PackageJobSpec {
                    initial_task,
                    request_path: written.request_path,
                    manifest: written.manifest,
                    result,
                });
            }
            Err(error) => self.message = Some(format!("写入打包请求失败：{error}")),
        }
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        loop {
            let reply = match self.icon_picker_receiver.try_recv() {
                Ok(reply) => reply,
                Err(mpsc::TryRecvError::Empty) | Err(mpsc::TryRecvError::Disconnected) => break,
            };
            self.pending_icon_picker_requests = self.pending_icon_picker_requests.saturating_sub(1);
            let events = self
                .icon_picker
                .as_mut()
                .map(|picker| picker.apply_reply(reply))
                .unwrap_or_default();
            changed |= self.process_icon_picker_events(events);
        }
        changed
    }

    fn open_icon_picker(&mut self, reduce_motion: bool) {
        let mut picker = AppFilePickerButton::default();
        picker.filters = vec![AppFileFilter {
            label: "图标".into(),
            extensions: vec![
                "png".into(),
                "jpg".into(),
                "jpeg".into(),
                "bmp".into(),
                "webp".into(),
                "ico".into(),
                "exe".into(),
            ],
        }];
        picker.browse_label = "选择游戏图标".into();
        picker.empty_label = "未选择图标".into();
        let initial = if self.icon_path.trim().is_empty() {
            None
        } else {
            Path::new(self.icon_path.trim())
                .parent()
                .filter(|parent| parent.is_dir())
                .map(|parent| parent.to_string_lossy().into_owned())
        };
        let initial = initial.or_else(|| {
            let source = Path::new(&self.source_path);
            if source.is_dir() {
                Some(source.to_string_lossy().into_owned())
            } else {
                source
                    .parent()
                    .map(|parent| parent.to_string_lossy().into_owned())
            }
        });
        picker.initial_directory = initial;
        let events = picker.handle_command(
            "package-editor-icon-picker",
            &Command::Click {
                key: "package-editor-icon-picker/trigger".into(),
            },
        );
        self.icon_picker_motion = AppFilePickerMotion::new_for_presentation(true, reduce_motion);
        self.icon_picker_motion.sync_picker(&picker, reduce_motion);
        self.icon_picker = Some(picker);
        self.process_icon_picker_events(events);
    }

    fn process_icon_picker_events(&mut self, events: Vec<FilePickerEvent>) -> bool {
        let mut changed = false;
        for event in events {
            match event {
                FilePickerEvent::Request(work) => {
                    self.pending_icon_picker_requests += 1;
                    if spawn_icon_picker_work(work, self.icon_picker_sender.clone()).is_err() {
                        self.pending_icon_picker_requests =
                            self.pending_icon_picker_requests.saturating_sub(1);
                    }
                }
                FilePickerEvent::Selected(entry) => {
                    self.icon_path = entry.path;
                    self.icon_picker = None;
                    self.message = None;
                    changed = true;
                }
                FilePickerEvent::Cancelled => {
                    self.icon_picker = None;
                    changed = true;
                }
                FilePickerEvent::Host(_) => {}
            }
        }
        changed
    }

    pub fn view(
        &mut self,
        state: &AppState,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let width = width.max(1.0);
        let height = height.max(1.0);
        self.viewport = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        let header =
            AppPageHeader::new("打包游戏编辑").view("package-editor-header", crate::game_launcher_layout::DESKTOP_LAYOUT, 0.0, true);
        let horizontal = if width < 600.0 { 12.0 } else { 24.0 };
        let inner = (width - horizontal * 2.0).max(300.0).min(980.0);
        let _ = state;
        let mut form = vec![
            text(
                "package-editor-intro",
                "确认来源、引擎、启动入口与目标平台；校验通过后写出请求并执行真实打包脚本。",
                13.0,
                ColorRole::OnSurfaceVariant,
                false,
            ),
            input("package-editor-title", "游戏名称", &self.title, inner),
            input(
                "package-editor-application-id",
                "应用包名 (applicationId)",
                &self.application_id,
                inner,
            ),
        ];
        let source_copy = self.source_path.clone();
        let package_copy = self.package_path.clone();
        let start_copy = self.start_file.clone();
        let version_name = self.version_name.clone();
        let version_code = self.version_code.clone();
        let min_sdk = self.min_sdk.clone();
        let target_sdk = self.target_sdk.clone();
        let icon_path = self.icon_path.clone();
        let output_root = self.output_root.clone();
        form.extend([
            input(
                "package-editor-source",
                "游戏来源文件或目录",
                &source_copy,
                inner,
            ),
            input(
                "package-editor-package-path",
                "已解压/暂存载荷目录（不能是 ZIP）",
                &package_copy,
                inner,
            ),
            input(
                "package-editor-start-file",
                "启动入口（载荷目录内相对路径）",
                &start_copy,
                inner,
            ),
        ]);
        let engine_items = GameEngineType::ALL
            .into_iter()
            .map(|engine| {
                (
                    engine.id().to_owned(),
                    format!(
                        "{} · {}",
                        engine.label(),
                        if engine.uses_wine_compatibility_runtime() {
                            "Wine/兼容运行时"
                        } else {
                            "原生/Web 运行时"
                        }
                    ),
                )
            })
            .collect();
        let engine_dropdown = self.dropdown_view(
            "package-editor-engine",
            engine_items,
            Some(self.engine.id()),
            "引擎",
            "选择引擎",
            true,
            inner - 24.0,
            theme,
            font,
            reduce_motion,
        );
        let plans = target_plans_for_host(PackageHost::current());
        let target_items = plans
            .iter()
            .filter(|plan| plan.allowed)
            .map(|plan| {
                (
                    platform_id(&plan.platform).into(),
                    format!(
                        "{} · {}",
                        plan.platform.display_label(),
                        plan.artifact_label
                    ),
                )
            })
            .collect();
        let target_current = platform_id(&self.target_platform).to_owned();
        let target_dropdown = self.dropdown_view(
            "package-editor-target",
            target_items,
            Some(&target_current),
            "目标平台",
            "选择目标平台",
            true,
            inner - 24.0,
            theme,
            font,
            reduce_motion,
        );
        let abi_items = AndroidAbi::ALL
            .into_iter()
            .map(|abi| {
                (
                    abi.native_abi().to_owned(),
                    format!("{} · {}", abi.native_abi(), abi.label()),
                )
            })
            .collect();
        let abi_current = self.abi.native_abi().to_owned();
        let abi_dropdown = self.dropdown_view(
            "package-editor-abi",
            abi_items,
            Some(&abi_current),
            "Android ABI（单 ABI）",
            "选择单一 ABI",
            self.target_platform == RuntimePlatform::Android,
            inner - 24.0,
            theme,
            font,
            reduce_motion,
        );
        form.extend([engine_dropdown, target_dropdown, abi_dropdown]);
        let mut icon_browse = outline_action(
            "package-editor-icon-browse",
            "浏览图标",
            MaterialIcon::FolderOutlined,
            true,
        );
        icon_browse.layout.width = Some(116.0);
        let icon_row = View::group(
            "package-editor-icon-row",
            [
                input(
                    "package-editor-icon-path",
                    "自定义图标（可选）",
                    &icon_path,
                    inner - 124.0,
                ),
                icon_browse,
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            width: Some(inner),
            gap: 8.0,
            ..Layout::default()
        });
        form.extend([
            input(
                "package-editor-version-name",
                "versionName",
                &version_name,
                inner,
            ),
            input(
                "package-editor-version-code",
                "versionCode",
                &version_code,
                inner,
            ),
            input("package-editor-min-sdk", "minSdk", &min_sdk, inner),
            input("package-editor-target-sdk", "targetSdk", &target_sdk, inner),
            icon_row,
            input(
                "package-editor-output-root",
                "打包请求输出目录",
                &output_root,
                inner,
            ),
        ]);
        let mut plan_rows: Vec<View> = plans
            .iter()
            .map(|plan| target_plan_row(plan, inner - 24.0))
            .collect();
        plan_rows.insert(
            0,
            text(
                "package-editor-plan-note",
                "当前主机能力边界：Windows 只允许 Android APK 与 Windows EXE；其他平台 fail-fast。",
                12.0,
                ColorRole::OnSurfaceVariant,
                false,
            ),
        );
        let target_card = AppSettingsSectionCard::new("构建能力边界（只读）", plan_rows)
            .view("package-editor-target-plans");
        let first_card =
            AppSettingsSectionCard::new("来源、引擎与定制", form).view("package-editor-form");
        let mut children = vec![first_card, target_card];
        if let Some(message) = &self.message {
            children.push(message_banner("package-editor-message", message));
        }
        children.push(
            View::group(
                "package-editor-actions",
                [
                    outline_action(
                        "package-editor-cancel",
                        "取消",
                        MaterialIcon::CloseRounded,
                        true,
                    ),
                    filled_action(
                        "package-editor-submit",
                        "生成",
                        MaterialIcon::FileDownloadOutlined,
                        true,
                    ),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                gap: 8.0,
                ..Layout::default()
            }),
        );
        let content = View::group("package-editor-content", children).with_layout(Layout {
            width: Some(inner),
            gap: 12.0,
            padding: 8.0,
            ..Layout::default()
        });
        let side = ((width - inner) * 0.5).max(0.0);
        let spacer = |id: &str| {
            View::group(id, []).with_layout(Layout {
                width: Some(side),
                ..Layout::default()
            })
        };
        let body = View::group(
            "package-editor-body",
            [
                spacer("package-editor-side-start"),
                content,
                spacer("package-editor-side-end"),
            ],
        )
        .with_layout(Layout {
            width: Some(width),
            direction: Direction::Row,
            ..Layout::default()
        });
        let scroll = View::new("package-editor-scroll", Widget::Scroll)
            .with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            })
            .with_children([body]);
        View::new(
            "package-editor",
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            gap: 0.0,
            ..Layout::default()
        })
        .with_children([header, scroll])
    }

    fn dropdown_view(
        &mut self,
        base: &str,
        items: Vec<(String, String)>,
        current: Option<&str>,
        label: &str,
        placeholder: &str,
        enabled: bool,
        width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let menu_items: Vec<AppDropdownItem<String>> = items
            .iter()
            .map(|(value, label)| AppDropdownItem::new(value.clone(), label.clone()))
            .collect();
        let item_ids: Vec<String> = items.into_iter().map(|(value, _)| value).collect();
        let viewport = self.viewport;
        let state = self
            .dropdowns
            .entry(base.to_owned())
            .or_insert_with(|| EditorDropdown {
                base: base.to_owned(),
                menu: AppAnchoredDropdown::new(menu_items.clone()),
                item_ids: item_ids.clone(),
                trigger: Rect::new(0.0, 0.0, f64::from(width), 52.0),
            });
        state.base = base.to_owned();
        state.item_ids = item_ids;
        state.menu.items = menu_items;
        state.menu.value = current.map(str::to_owned);
        state.menu.label = Some(label.to_owned());
        state.menu.placeholder = placeholder.to_owned();
        state.menu.enabled = enabled;
        let local = Rect::new(0.0, 0.0, f64::from(width), 52.0);
        let mut options = DropdownUiOptions::new(&state.base, local, viewport);
        options.reduced_motion = reduce_motion;
        options.item_ids = &state.item_ids;
        options.text_format = Some(dropdown_text_format());
        let mut measure = |label: &str, mut style: TextStyle| {
            style.size = theme.text_dp(style.size);
            let metrics = font.measure_styled_text(label, style);
            DrawSize::new(f64::from(metrics.width) * 1.35, f64::from(metrics.height))
        };
        let mut trigger =
            state
                .menu
                .trigger_view_styled(options, &DropdownUiContent::default(), &mut measure);
        trigger.layout.width = Some(width);
        trigger
    }

    pub fn sync_overlay_snapshot(&mut self, snapshot: &Snapshot) -> bool {
        let mut changed = false;
        for state in self.dropdowns.values_mut() {
            let trigger_key = format!("{}/trigger", state.base);
            let Some(node) = snapshot.nodes.iter().find(|node| node.key == trigger_key) else {
                continue;
            };
            let bounds = node.bounds;
            if bounds.width <= 0.0 || bounds.height <= 0.0 {
                continue;
            }
            let next = Rect::new(
                f64::from(bounds.x),
                f64::from(bounds.y),
                f64::from(bounds.x + bounds.width),
                f64::from(bounds.y + bounds.height),
            );
            if (state.trigger.x0 - next.x0).abs() > 0.25
                || (state.trigger.y0 - next.y0).abs() > 0.25
                || (state.trigger.width() - next.width()).abs() > 0.25
                || (state.trigger.height() - next.height()).abs() > 0.25
            {
                state.trigger = next;
                changed = true;
            }
        }
        changed
    }

    pub fn mount_overlay(
        &mut self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let viewport = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        if self.icon_picker.is_some() {
            if let Some(picker) = self.icon_picker.as_ref() {
                self.icon_picker_motion.sync_picker(picker, reduce_motion);
            }
            if let Some(picker) = self.icon_picker.as_ref() {
                return picker.mount_with_motion(
                    "package-editor-icon-picker",
                    host,
                    Size::new(width, height),
                    true,
                    Some(&self.icon_picker_motion),
                );
            }
        }
        let mut overlays = Vec::new();
        for state in self.dropdowns.values_mut() {
            if !state.menu.overlay_visible() {
                continue;
            }
            let mut options = DropdownUiOptions::new(&state.base, state.trigger, viewport);
            options.reduced_motion = reduce_motion;
            options.item_ids = &state.item_ids;
            options.text_format = Some(dropdown_text_format());
            let mut measure = |label: &str, mut style: TextStyle| {
                style.size = theme.text_dp(style.size);
                let metrics = font.measure_styled_text(label, style);
                DrawSize::new(f64::from(metrics.width) * 1.35, f64::from(metrics.height))
            };
            if let Some(overlay) =
                state
                    .menu
                    .overlay_view_styled(options, &DropdownUiContent::default(), &mut measure)
            {
                overlays.push(overlay);
            }
        }
        if overlays.is_empty() {
            return host;
        }
        let mut children = vec![host];
        children.extend(overlays);
        View::group("package-editor-overlay-root", children).with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Layout::default()
        })
    }

    pub fn advance(&mut self, elapsed: std::time::Duration, reduce_motion: bool) -> bool {
        let elapsed = if reduce_motion {
            std::time::Duration::ZERO
        } else {
            elapsed
        };
        let mut active = false;
        for state in self.dropdowns.values_mut() {
            let was_visible = state.menu.overlay_visible();
            state.menu.advance(elapsed.as_secs_f64(), reduce_motion);
            active |= was_visible || state.menu.overlay_visible();
        }
        if self.icon_picker.is_some() {
            let was_animating = self.icon_picker_motion.is_animating();
            self.icon_picker_motion.advance(elapsed);
            active |= was_animating || self.icon_picker_motion.is_animating();
        }
        active
    }
}

fn spawn_icon_picker_work(
    work: FilePickerWork,
    sender: Sender<FilePickerReply>,
) -> std::io::Result<()> {
    thread::Builder::new()
        .name("must-you-package-icon-picker".into())
        .spawn(move || {
            let mut platform = IoAppFileBrowserPlatform;
            let reply = work.execute(&mut platform);
            let _ = sender.send(reply);
        })
        .map(|_| ())
}

fn documents_root() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .map(|home| home.join("Documents"))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn package_engine_from_hint(hint: Option<&str>) -> GameEngineType {
    let value = hint.unwrap_or("windows").trim().to_ascii_lowercase();
    let mapped = match value.as_str() {
        "krkr" | "kr2" | "kirikiri" => "kr2",
        "artemis" => "artemis",
        "tyrano" => "tyrano",
        "rpg" | "rpgmaker" => "rpg",
        "rpgrgss" => "rpgRgss",
        "rmmz" => "rmmz",
        "vn" => "vn",
        "web" | "webother" => "webOther",
        "ons" | "onscripter" => "ons",
        "renpy" | "ren'py" => "renpy",
        "godot" => "godot",
        "siglus" => "siglus",
        "windows" | "wine" => "windows",
        _ => "windows",
    };
    GameEngineType::from_id(mapped).unwrap_or(GameEngineType::Windows)
}

fn platform_id(platform: &RuntimePlatform) -> &'static str {
    match platform {
        RuntimePlatform::Android => "android",
        RuntimePlatform::Windows => "windows",
        RuntimePlatform::Linux => "linux",
        RuntimePlatform::Macos => "macos",
        RuntimePlatform::Ios => "ios",
        RuntimePlatform::Any => "any",
    }
}

fn platform_from_id(value: &str) -> Option<RuntimePlatform> {
    match value {
        "android" => Some(RuntimePlatform::Android),
        "windows" => Some(RuntimePlatform::Windows),
        "linux" => Some(RuntimePlatform::Linux),
        "macos" => Some(RuntimePlatform::Macos),
        "ios" => Some(RuntimePlatform::Ios),
        _ => None,
    }
}

fn non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn target_plan_row(plan: &DirectPackageTargetPlan, width: f32) -> View {
    let role = if plan.allowed {
        ColorRole::Primary
    } else {
        ColorRole::Error
    };
    View::group(
        format!("package-editor-plan-{}", platform_id(&plan.platform)),
        [
            text(
                &format!("package-editor-plan-{}-title", platform_id(&plan.platform)),
                &format!(
                    "{} · {}",
                    plan.platform.display_label(),
                    plan.artifact_label
                ),
                14.0,
                role,
                false,
            ),
            text(
                &format!("package-editor-plan-{}-line", platform_id(&plan.platform)),
                &plan.ui_line(),
                12.0,
                ColorRole::OnSurfaceVariant,
                false,
            ),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        gap: 2.0,
        padding: 4.0,
        ..Layout::default()
    })
}

fn input(key: &str, label: &str, value: &str, width: f32) -> View {
    View::new(
        key,
        Widget::Input {
            label: label.into(),
            value: value.into(),
            hint: String::new(),
            multiline: false,
        },
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(56.0),
        ..Layout::default()
    })
}

fn message_banner(key: &str, message: &str) -> View {
    View::new(
        key,
        Widget::Surface {
            color: ColorRole::SecondaryContainer,
            radius: 12.0,
        },
    )
    .with_layout(Layout {
        padding: 12.0,
        ..Layout::default()
    })
    .with_children([text(
        &format!("{key}-text"),
        message,
        13.0,
        ColorRole::OnSecondaryContainer,
        false,
    )])
}

fn filled_action(key: &str, label: &str, icon: MaterialIcon, enabled: bool) -> View {
    AppExpressiveButton::new(label, ButtonStyle::Filled)
        .icon(icon)
        .disabled(!enabled)
        .view(key)
}

fn outline_action(key: &str, label: &str, icon: MaterialIcon, enabled: bool) -> View {
    AppExpressiveButton::new(label, ButtonStyle::Outlined)
        .icon(icon)
        .disabled(!enabled)
        .view(key)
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

fn dropdown_text_format() -> TextFormat {
    TextFormat {
        font_size: Some(14.0),
        weight: 400.0,
        line_height: Some(20.0 / 14.0),
        overflow: TextOverflow::Ellipsis,
        platform_even_leading: true,
        ..TextFormat::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        resource_settings::ResourceSettingsController,
        state::{AppSettings, GameEntry, Section},
    };
    use rustui::material::ThemeConfig;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn fixture(name: &str) -> (AppState, PathBuf) {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "must-you-package-editor-{name}-{}-{nonce}",
            std::process::id()
        ));
        let game_dir = root.join("SampleGame");
        std::fs::create_dir_all(&game_dir).unwrap();
        std::fs::write(game_dir.join("Game.exe"), b"fixture").unwrap();
        let state = AppState {
            section: Section::Projects,
            search: String::new(),
            game_path: String::new(),
            games: vec![GameEntry {
                title: "示例游戏".into(),
                path: game_dir.to_string_lossy().into_owned(),
                engine: Some("windows".into()),
                cover_path: None,
                play_duration_seconds: None,
                last_played: None,
                launch_target: Some("Game.exe".into()),
                launch_target_is_file: false,
                developer: None,
                platform_launch_target: None,
            }],
            selected_game_path: None,
            resource_query: String::new(),
            resource_category: 0,
            settings: AppSettings::default(),
            resource_settings: ResourceSettingsController::new(root.join("resource")),
            status: String::new(),
            launch_notice: None,
            library_path: root.join("library.json"),
        };
        (state, root)
    }

    fn has_key(root: &View, key: &str) -> bool {
        root.key == key || root.children.iter().any(|child| has_key(child, key))
    }

    #[test]
    fn editor_renders_shared_form_controls_and_writes_real_request_not_fake_package() {
        let (state, root) = fixture("request");
        let mut ui = PackageEditorUi::new(&state);
        ui.output_root = root.join("requests").to_string_lossy().into_owned();
        let theme = Theme::new(ThemeConfig {
            reduce_motion: true,
            ..ThemeConfig::default()
        });
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let view = ui.view(&state, 1280.0, 900.0, &theme, &mut font, true);
        for key in [
            "package-editor-header",
            "package-editor-form",
            "package-editor-engine/trigger",
            "package-editor-target/trigger",
            "package-editor-abi/trigger",
            "package-editor-title",
            "package-editor-application-id",
            "package-editor-start-file",
            "package-editor-icon-browse",
            "package-editor-output-root",
            "package-editor-submit",
            "package-editor-cancel",
            "package-editor-plan-android",
            "package-editor-plan-windows",
            "package-editor-plan-linux",
        ] {
            assert!(has_key(&view, key), "missing shared editor key {key}");
        }
        let outcome = ui.handle_command(
            &Command::Click {
                key: "package-editor-submit".into(),
            },
            &state,
            true,
        );
        assert_eq!(outcome, PackageEditorOutcome::Submitted);
        let job = ui.take_job().unwrap();
        assert_eq!(job.initial_task.status, PackageTaskStatus::Queued);
        assert!(job.initial_task.detail.contains("等待启动打包脚本"));
        assert_eq!(job.result.target_platform, RuntimePlatform::Android);
        assert_eq!(job.manifest["builderAction"], "PackageGameLaucherApk");
        let files: Vec<_> = std::fs::read_dir(root.join("requests"))
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        assert_eq!(files.len(), 1);
        assert!(files[0].file_name().to_string_lossy().ends_with(".json"));
        let manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(files[0].path()).unwrap()).unwrap();
        assert_eq!(manifest["format"], 1);
        assert_eq!(manifest["producedArtifact"], false);
        assert_eq!(manifest["builderAction"], "PackageGameLaucherApk");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn unsupported_host_target_fails_without_creating_a_task() {
        let (state, root) = fixture("wrong-host");
        let mut ui = PackageEditorUi::new(&state);
        ui.output_root = root.join("requests").to_string_lossy().into_owned();
        ui.target_platform = RuntimePlatform::Linux;
        let outcome = ui.handle_command(
            &Command::Click {
                key: "package-editor-submit".into(),
            },
            &state,
            true,
        );
        assert_eq!(outcome, PackageEditorOutcome::Submitted);
        assert!(ui.take_job().is_none());
        assert!(
            ui.message
                .as_deref()
                .is_some_and(|message| message.contains("wrong_host"))
        );
        assert!(!root.join("requests").exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
