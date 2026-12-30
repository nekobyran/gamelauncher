//! Flutter PackageGameEditorDialog mounted over the current launcher page.
//!
//! Submission runs the real `package_editor` validation, writes the production
//! request manifest, and hands a job to the background packaging executor.

#[path = "package_editor_fields.rs"]
mod fields;
#[path = "package_editor_form.rs"]
mod form;
#[path = "package_editor_runtime_ui.rs"]
mod runtime;
#[path = "package_runtime_page.rs"]
mod runtime_page;
#[path = "package_editor_selection.rs"]
mod selection;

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
            AppAnchoredDropdown, AppDialogAction, AppDialogViewport, AppDropdownItem,
            AppFileFilter, AppFilePickerButton, AppFilePickerMotion, AppMaterialDialog,
            AppMaterialDialogModal, AppMaterialDialogMotion, AppMaterialModalEvent,
            DialogChildMetrics, DropdownOutput, DropdownUiContent, DropdownUiOptions,
            FilePickerEvent, FilePickerReply, FilePickerWork, IoAppFileBrowserPlatform,
            show_app_material_dialog_with_motion,
        },
        theme::AppDesktopDensity,
    },
    material::{AppButtonSize, AppExpressiveButton, Theme},
    render::{CpuRenderer, Rect, Size as DrawSize, TextStyle},
};
use time::OffsetDateTime;

use crate::{
    game_launcher_layout::{DESKTOP_LAYOUT, MaterialButton},
    game_source_picker_ui::{
        GameSourcePickerOutcome, GameSourcePickerUi, PackageSourceScan, scan_package_source,
    },
    package_editor::{
        AndroidAbi, AndroidPackageCustomization, DirectPackageCustomization, GameEngineType,
        GameRuntimeVariant, PackageGameEditorResult, PackageHost, RuntimePlatform,
        RuntimeSettingsData, default_request_output_root, prepare_package_request_for_host,
        suggested_application_id, target_plans_for_host,
    },
    package_executor::PackageJobSpec,
    package_history_ui::{PackageTask, PackageTaskStatus},
    state::AppState,
    virtual_controls::{VirtualControlProfile, VirtualControlStore},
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

struct Confirmation {
    modal: AppMaterialDialogModal,
    accepted: bool,
}

pub struct PackageEditorUi {
    pub(super) system_insets: rustui::platform::AndroidSystemInsets,
    modal: AppMaterialDialogModal,
    motion: AppMaterialDialogMotion,
    source_picker: Option<GameSourcePickerUi>,
    keymap_editor: Option<crate::virtual_controls_ui::VirtualControlsUi>,
    archive: Option<(PathBuf, GameEngineType)>,
    confirmation: Option<Box<Confirmation>>,
    unpack: Option<Receiver<Result<(String, PathBuf, GameEngineType), String>>>,
    dialog_bounds: Rect,
    outside_pressed: bool,
    candidates: Vec<String>,
    scan: Option<Receiver<Result<PackageSourceScan, String>>>,
    title_edited: bool,
    id_edited: bool,
    advanced: bool,
    details: Option<runtime_page::RuntimePage>,
    runtime: RuntimeSettingsData,
    variant: Option<GameRuntimeVariant>,
    profiles: Vec<VirtualControlProfile>,
    profile: Option<usize>,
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
    icon_switch: crate::game_launcher_layout::ContentSwitcher,
    pending_icon_picker_requests: usize,
    viewport: Rect,
    last_job: Option<PackageJobSpec>,
}

impl PackageEditorUi {
    #[cfg(test)]
    pub fn new(state: &AppState) -> Self {
        Self::with_motion(state, true, AppMaterialDialogMotion::Spatial)
    }

    pub fn with_motion(
        state: &AppState,
        reduce_motion: bool,
        motion: AppMaterialDialogMotion,
    ) -> Self {
        let mut modal = show_app_material_dialog_with_motion(
            crate::game_launcher_layout::DIALOG_PRESENTATION,
            reduce_motion,
            None,
            motion,
        );
        modal.apply_app_barrier(false);
        let store = VirtualControlStore::new();
        let (profiles, message) = if store.path().is_file() {
            match store.load() {
                Ok(profiles) => (profiles, None),
                Err(e) => (Vec::new(), Some(format!("无法读取键位方案 {e}"))),
            }
        } else {
            (vec![VirtualControlProfile::default_profile()], None)
        };
        let profile = profiles
            .iter()
            .position(|p| p.is_applied)
            .or_else(|| (!profiles.is_empty()).then_some(0));
        let game = state
            .selected_game_path
            .as_deref()
            .and_then(|path| state.games.iter().find(|game| game.path == path))
            .or_else(|| state.games.first());
        let (icon_picker_sender, icon_picker_receiver) = mpsc::channel();
        let mut ui = Self {
            system_insets: Default::default(),
            modal,
            motion,
            source_picker: None,
            keymap_editor: None,
            archive: None,
            confirmation: None,
            unpack: None,
            dialog_bounds: Rect::new(0., 0., 0., 0.),
            outside_pressed: false,
            candidates: Vec::new(),
            scan: None,
            title_edited: false,
            id_edited: false,
            advanced: true,
            details: None,
            runtime: RuntimeSettingsData::default(),
            variant: None,
            profiles,
            profile,
            title: "游戏".into(),
            application_id: String::new(),
            engine: GameEngineType::Windows,
            source_path: String::new(),
            package_path: String::new(),
            start_file: String::new(),
            target_platform: RuntimePlatform::Android,
            abi: AndroidAbi::Arm64V8a,
            version_name: "1.0.0".into(),
            version_code: "1".into(),
            min_sdk: "29".into(),
            target_sdk: "36".into(),
            icon_path: String::new(),
            output_root: default_request_output_root(&documents_root())
                .to_string_lossy()
                .into_owned(),
            message,
            dropdowns: HashMap::new(),
            icon_picker: None,
            icon_switch: crate::game_launcher_layout::ContentSwitcher::icon(),
            icon_picker_sender,
            icon_picker_receiver,
            icon_picker_motion: AppFilePickerMotion::new_for_presentation(
                crate::game_launcher_layout::DESKTOP_LAYOUT,
                reduce_motion,
            ),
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
            ui.icon_path = game.cover_path.clone().unwrap_or_default();
            if ui.engine.uses_wine_compatibility_runtime() {
                ui.min_sdk = "29".into();
            }
        }
        ui.sync_target();
        ui.reload_candidates();
        ui
    }

    fn application_id_error(&self) -> Option<String> {
        if (self.id_edited || !self.source_path.trim().is_empty())
            && self.target_platform == RuntimePlatform::Android
            && self.engine.uses_wine_compatibility_runtime()
            && self.abi == AndroidAbi::Arm64V8a
            && self.runtime.wine_compatibility_layer == "wine9.2-glibc"
        {
            crate::package_editor::validate_glibc_id(self.application_id.trim())
                .err()
                .map(|e| e.message)
        } else {
            None
        }
    }

    pub fn take_job(&mut self) -> Option<PackageJobSpec> {
        self.last_job.take()
    }

    pub(super) fn page_route(&self) -> Option<&'static str> {
        if self.keymap_editor.is_some() {
            Some("package-keymap")
        } else if self.details.is_some() {
            Some("package-runtime")
        } else {
            None
        }
    }

    fn ask_confirmation(&mut self) {
        let mut modal = show_app_material_dialog_with_motion(
            crate::game_launcher_layout::DIALOG_PRESENTATION,
            self.modal.reduce_motion,
            None,
            self.motion,
        );
        modal.apply_app_barrier(false);
        self.confirmation = Some(Box::new(Confirmation {
            modal,
            accepted: false,
        }));
    }

    fn finish_confirmation(&mut self) {
        let Some(confirmation) = self.confirmation.take() else {
            return;
        };
        if self.archive.is_some() {
            if confirmation.accepted {
                self.extract_archive();
            } else {
                self.archive = None;
            }
        } else {
            self.finish_restore(confirmation.accepted);
        }
    }

    fn handle_confirmation(&mut self, command: &Command) -> PackageEditorOutcome {
        let confirmation = self.confirmation.as_mut().expect("active confirmation");
        if !confirmation.modal.blocks_host_input() {
            return PackageEditorOutcome::Unchanged;
        }
        let (yes, no) = if self.archive.is_some() {
            ("package-editor-extract", "package-editor-skip-extract")
        } else {
            (
                "package-runtime-restore-confirm",
                "package-runtime-restore-cancel",
            )
        };
        match command {
            Command::Click { key } if key == yes => confirmation.accepted = true,
            Command::Click { key } if key == no => {}
            Command::Back => {}
            _ => return PackageEditorOutcome::Unchanged,
        }
        confirmation.modal.dismiss();
        if !confirmation.modal.route.is_mounted() {
            self.finish_confirmation();
        }
        PackageEditorOutcome::Changed
    }

    pub fn has_overlay(&self) -> bool {
        self.modal.is_animating()
            || self.icon_switch.is_animating()
            || self
                .confirmation
                .as_ref()
                .is_some_and(|c| c.modal.is_animating())
            || self.details.as_ref().is_some_and(|page| page.animating)
            || self
                .source_picker
                .as_ref()
                .is_some_and(GameSourcePickerUi::is_animating)
            || self.scan.is_some()
            || self.unpack.is_some()
            || self
                .keymap_editor
                .as_ref()
                .is_some_and(|ui| ui.is_animating())
            || self.icon_picker.is_some()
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
        if self.confirmation.is_some() {
            return self.handle_confirmation(command);
        }
        if let Some(ui) = &mut self.keymap_editor {
            use crate::virtual_controls_ui::VirtualControlsOutcome;
            return match ui.update(command, reduce_motion, self.motion) {
                VirtualControlsOutcome::Unchanged => PackageEditorOutcome::Unchanged,
                VirtualControlsOutcome::Changed => PackageEditorOutcome::Changed,
                VirtualControlsOutcome::Back => {
                    self.keymap_editor = None;
                    match VirtualControlStore::new().load() {
                        Ok(profiles) => {
                            self.profile = profiles
                                .iter()
                                .position(|p| p.is_applied)
                                .or_else(|| (!profiles.is_empty()).then_some(0));
                            self.profiles = profiles;
                        }
                        Err(e) => self.message = Some(format!("读取键位方案失败 {e}")),
                    }
                    PackageEditorOutcome::Changed
                }
            };
        }
        if let Some(picker) = &mut self.source_picker {
            return match picker.handle_command(command) {
                GameSourcePickerOutcome::Selected { path, engine } => {
                    self.source_picker = None;
                    self.choose_source(path, engine);
                    PackageEditorOutcome::Changed
                }
                GameSourcePickerOutcome::Cancelled => {
                    self.source_picker = None;
                    PackageEditorOutcome::Changed
                }
                GameSourcePickerOutcome::Changed => PackageEditorOutcome::Changed,
                GameSourcePickerOutcome::Unchanged => PackageEditorOutcome::Unchanged,
            };
        }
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
                self.choose(&id, value);
            }
            return PackageEditorOutcome::Changed;
        }
        if let Some(outcome) = self.handle_runtime_page(command, reduce_motion) {
            return outcome;
        }
        if matches!(command, Command::Back)
            || matches!(command, Command::Click { key } if key == "package-editor-header.back" || key == "package-editor-cancel")
        {
            return if self
                .modal
                .dismiss()
                .contains(&AppMaterialModalEvent::Closed)
            {
                PackageEditorOutcome::Cancelled
            } else {
                PackageEditorOutcome::Changed
            };
        }
        if self.runtime_command(command) {
            self.message = None;
            return PackageEditorOutcome::Changed;
        }
        if let Command::Click { key } = command {
            match &**key {
                "package-editor-icon-browse" | "package-editor-pick-icon" => {
                    self.open_icon_picker(reduce_motion)
                }
                "package-editor-reset-icon" => self.icon_path.clear(),
                "package-editor-advanced-parameters" => self.advanced = !self.advanced,
                "package-editor-runtime-summary" => {
                    self.details = Some(runtime_page::RuntimePage::new(
                        &self.runtime,
                        self.engine.uses_wine_compatibility_runtime(),
                    ));
                }
                "package-editor-pick-source" if self.unpack.is_none() => {
                    self.source_picker = Some(GameSourcePickerUi::open_for_package(
                        reduce_motion,
                        self.motion,
                    ));
                }
                "package-editor-edit-keymap" => {
                    self.keymap_editor = Some(crate::virtual_controls_ui::VirtualControlsUi::new())
                }
                _ if key.starts_with("package-editor-abi-") => {
                    self.choose(
                        "package-editor-abi",
                        key["package-editor-abi-".len()..].into(),
                    );
                }
                "package-editor-submit" => {
                    self.submit(state);
                    return PackageEditorOutcome::Submitted;
                }
                _ => return PackageEditorOutcome::Unchanged,
            }
            return PackageEditorOutcome::Changed;
        }
        match command {
            Command::ChangeText { key, value } => {
                let changed = match key.as_str() {
                    "package-editor-game-title" | "package-editor-title" => {
                        self.title_edited = true;
                        self.title = value.clone();
                        self.sync_identity();
                        true
                    }
                    "package-editor-application-id" => {
                        self.id_edited = true;
                        self.application_id = value.clone();
                        true
                    }
                    "package-editor-source" => {
                        self.source_path = value.clone();
                        self.sync_identity();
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
            _ => PackageEditorOutcome::Unchanged,
        }
    }

    fn submit(&mut self, _state: &AppState) {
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
            virtual_control_profile: if self.runtime.virtual_controls_enabled {
                self.profile
                    .and_then(|i| self.profiles.get(i))
                    .map(VirtualControlProfile::to_json_value)
            } else {
                None
            },
            android_package: if self.target_platform == RuntimePlatform::Android {
                AndroidPackageCustomization {
                    version_name: non_empty(&self.version_name),
                    version_code,
                    min_sdk,
                    target_sdk,
                }
            } else {
                AndroidPackageCustomization::default()
            },
        };
        let result = PackageGameEditorResult {
            source_path: self.source_path.trim().into(),
            package_path: self.package_path.trim().into(),
            engine: self.engine,
            runtime_variant: self.variant,
            start_file: non_empty(&self.start_file),
            target_platform: self.target_platform,
            selected_android_abis: vec![self.abi],
            customization,
            runtime_settings: match serde_json::to_value(&self.runtime) {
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
            &result.runtime_settings,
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
                        "{} · {} · 已保存打包请求 {}",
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
        let mut changed = self.poll_files();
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
        self.icon_picker_motion = AppFilePickerMotion::new_for_presentation(
            crate::game_launcher_layout::DESKTOP_LAYOUT,
            reduce_motion,
        );
        self.icon_picker_motion.set_motion(self.motion);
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
                    if let Err(error) =
                        spawn_icon_picker_work(work, self.icon_picker_sender.clone())
                    {
                        self.message = Some(format!("无法读取图标目录 {error}"));
                        self.icon_picker = None;
                        changed = true;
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

    pub fn closed(&self) -> bool {
        !self.modal.route.is_mounted()
    }

    #[cfg(target_os = "android")]
    pub fn refresh_picker(&mut self) {
        if let Some(picker) = &mut self.source_picker {
            picker.refresh();
        }
    }

    pub fn outside_input(&mut self, input: &rustui::core::Input) -> bool {
        use rustui::core::{Input, Phase};
        if self.details.is_some()
            || self.keymap_editor.is_some()
            || self.source_picker.is_some()
            || self.icon_picker.is_some()
            || self.archive.is_some()
            || self.dropdowns.values().any(|d| d.menu.overlay_visible())
        {
            self.outside_pressed = false;
            return false;
        }
        match input {
            Input::PointerButton { x, y, phase } => {
                let r = self.dialog_bounds;
                let outside = f64::from(*x) < r.x0
                    || f64::from(*x) >= r.x1
                    || f64::from(*y) < r.y0
                    || f64::from(*y) >= r.y1;
                match phase {
                    Phase::Down => self.outside_pressed = outside,
                    Phase::Up => {
                        if std::mem::take(&mut self.outside_pressed) && outside {
                            self.modal.dismiss();
                            return true;
                        }
                    }
                }
            }
            Input::PointerCancel => self.outside_pressed = false,
            _ => {}
        }
        false
    }

    pub fn pointer_event(&mut self, event: &rustui::platform::AppEvent) -> bool {
        self.keymap_editor
            .as_mut()
            .is_some_and(|ui| ui.handle_pointer_event(event))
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
            .map(|(value, label)| {
                let mut item = AppDropdownItem::new(value.clone(), label.clone());
                if base == "package-editor-target-platform" {
                    item.enabled = target_plans_for_host(PackageHost::current())
                        .iter()
                        .any(|p| p.platform.id() == value && p.allowed);
                }
                item
            })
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
                trigger: Rect::new(0.0, 0.0, f64::from(width), 40.0),
            });
        state.base = base.to_owned();
        state.item_ids = item_ids;
        state.menu.items = menu_items;
        state.menu.value = current.map(str::to_owned);
        // InputDecorator already owns the floating label on the entry picker.
        state.menu.label = (base != "package-editor-start-file").then(|| label.to_owned());
        state.menu.placeholder = placeholder.to_owned();
        state.menu.enabled = enabled;
        state.menu.font_size = if DESKTOP_LAYOUT {
            AppDesktopDensity::BODY.0
        } else {
            14.0
        };
        let local = Rect::new(0.0, 0.0, f64::from(width), 40.0);
        let mut options = DropdownUiOptions::new(&state.base, local, viewport);
        options.reduced_motion = reduce_motion;
        options.item_ids = &state.item_ids;
        options.text_format = Some(dropdown_text_format());
        let mut measure = |label: &str, mut style: TextStyle| {
            style.size = theme.text_dp(style.size);
            let metrics = font.measure_styled_text(label, style);
            DrawSize::new(f64::from(metrics.width), f64::from(metrics.height))
        };
        let leading = match base {
            "package-editor-target-platform" => Some(MaterialIcon::DevicesOutlined),
            _ => None,
        };
        let decorations = DropdownUiContent {
            trigger_leading: leading.map(|symbol| {
                form::icon(
                    &format!("{base}-leading"),
                    symbol,
                    18.0,
                    ColorRole::OnSurfaceVariant,
                )
            }),
            ..DropdownUiContent::default()
        };
        let mut trigger = state
            .menu
            .trigger_view_styled(options, &decorations, &mut measure);
        trigger.layout.width = Some(width);
        trigger
    }

    pub fn sync_overlay_snapshot(&mut self, snapshot: &Snapshot) -> bool {
        if let Some(editor) = &mut self.keymap_editor {
            return editor.sync_geometry(snapshot);
        }
        if let Some(node) = snapshot
            .nodes
            .iter()
            .find(|n| n.key == "package-editor/dialog")
        {
            let b = node.bounds;
            self.dialog_bounds = Rect::new(
                b.x.into(),
                b.y.into(),
                (b.x + b.width).into(),
                (b.y + b.height).into(),
            );
        }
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
        if let Some(ui) = &mut self.keymap_editor {
            return ui.mount_overlays(host, width, height, theme, font, reduce_motion);
        }
        if let Some(picker) = &mut self.source_picker {
            picker.system_insets = self.system_insets;
            return picker.view(host, width, height, theme, font);
        }
        if let Some(confirmation) = &self.confirmation {
            return if self.archive.is_some() {
                self.mount_confirmation(host, width, height, &confirmation.modal)
            } else {
                self.mount_restore(host, width, height, &confirmation.modal)
            };
        }
        if self.icon_picker.is_some() {
            if let Some(picker) = self.icon_picker.as_ref() {
                self.icon_picker_motion.sync_picker(picker, reduce_motion);
            }
            if let Some(picker) = self.icon_picker.as_ref() {
                return picker.mount_with_motion(
                    "package-editor-icon-picker",
                    host,
                    Size::new(width, height),
                    crate::game_launcher_layout::DESKTOP_LAYOUT,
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
                DrawSize::new(f64::from(metrics.width), f64::from(metrics.height))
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
        self.modal.reduce_motion = reduce_motion;
        let mut active = self.modal.is_animating();
        active |= self.icon_switch.advance(elapsed, reduce_motion);
        if let Some(confirmation) = &mut self.confirmation {
            active |= confirmation.modal.is_animating();
            confirmation.modal.reduce_motion = reduce_motion;
            confirmation.modal.advance(elapsed.as_secs_f64());
            if !confirmation.modal.route.is_mounted() {
                self.finish_confirmation();
            }
        }
        if let Some(page) = &mut self.details {
            active |= page.advance(elapsed, reduce_motion);
        }
        self.modal.advance(elapsed.as_secs_f64());
        if let Some(picker) = &mut self.source_picker {
            active |= picker.is_animating();
            active |= picker.advance(elapsed, reduce_motion);
            if let Some(outcome) = picker.take_completion() {
                self.source_picker = None;
                if let GameSourcePickerOutcome::Selected { path, engine } = outcome {
                    self.choose_source(path, engine);
                }
                active = true;
            }
        }
        if let Some(editor) = &mut self.keymap_editor {
            active |= editor.advance(elapsed, reduce_motion);
        }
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
    #[cfg(target_os = "android")]
    return crate::state::app_data_dir();
    #[cfg(not(target_os = "android"))]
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

fn outline_action(key: &str, label: &str, icon: MaterialIcon, enabled: bool) -> View {
    if DESKTOP_LAYOUT {
        return MaterialButton::new(key, label, ButtonStyle::Outlined)
            .icon(icon)
            .disabled(!enabled)
            .view();
    }
    AppExpressiveButton::new(label, ButtonStyle::Outlined)
        .size(AppButtonSize::Small)
        .icon(icon)
        .disabled(!enabled)
        .material_icon_view(key)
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
    let (size, line) = if DESKTOP_LAYOUT {
        AppDesktopDensity::BODY
    } else {
        (14.0, 20.0)
    };
    TextFormat {
        font_size: Some(size),
        weight: 400.0,
        line_height: Some(line / size),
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
    fn missing_source_cannot_replace_the_job_with_its_parent() {
        let (state, root) = fixture("missing-source");
        let mut ui = PackageEditorUi::new(&state);
        let previous = (ui.source_path.clone(), ui.package_path.clone(), ui.engine);
        ui.choose_source(
            root.join("not-present.zip").to_string_lossy().into_owned(),
            GameEngineType::Windows,
        );
        assert!(ui.message.as_ref().is_some_and(|message| message.contains("游戏来源不存在")));
        assert_eq!((ui.source_path, ui.package_path, ui.engine), previous);
        assert!(ui.archive.is_none());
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
        let view = ui.mount(
            View::group("host", []),
            &state,
            1280.0,
            900.0,
            &theme,
            &mut font,
            true,
        );
        for key in [
            "package-editor-header",
            "package-editor-form",
            "package-editor-engine/trigger",
            "package-editor-target-platform/trigger",
            "package-editor-abi-arm64-v8a",
            "package-editor-game-title",
            "package-editor-application-id",
            "package-editor-start-file/trigger",
            "package-editor-pick-icon",
            "package-editor-pick-source",
            "package-editor-advanced-parameters",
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
        assert!(job.initial_task.detail.contains("已保存打包请求"));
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
