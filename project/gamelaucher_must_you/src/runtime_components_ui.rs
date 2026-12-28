//! Flutter `RuntimeComponentsPage` host composition.
//!
//! The page uses the shared FlutterDesign page header, connected segmented
//! controls, responsive grid, settings rows, dialog modal and Material buttons.
//! Downloads, installation state, source selection, engine details and fixed
//! model removal and local imports use the native component services.

use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Duration,
};

use rustui::{
    core::{
        ButtonStyle, ColorRole, Command, Direction, Layout, MaterialIcon, Size, TextFormat, View,
        Widget,
        model::{HitTargetStyle, TextOverflow},
    },
    flutterdesign::{
        controls::{
            AppDialogAction, AppDialogViewport, AppMaterialDialog, AppMaterialDialogModal,
            AppMaterialDialogMotion, AppMaterialModalEvent, DialogChildMetrics, DialogPresentation,
            show_app_material_dialog_with_motion,
        },
        layouts::{AppResponsiveGrid, AppResponsiveGridConfig, GridPadding},
        settings::{
            AppHeaderEnvironment, AppMasterDetailSelectionTile, AppMasterDetailSelectionTransition,
            AppPageHeader,
        },
        theme::AppDesktopDensity,
    },
    material::{
        AppButtonSize, AppConnectedButtonGroup, AppExpressiveButton, Theme, measure_styled,
    },
    render::{CpuRenderer, Size as DrawSize},
};

use crate::game_launcher_layout::{
    DESKTOP_LAYOUT, GameLauncherPageHeader, MaterialButton, adaptive_horizontal_padding,
    adaptive_vertical_padding, centered_row, vertical_spacer,
};
use crate::runtime_component_manager::{
    InstallProgress, InstallRequest, VersionStatus, check_component_version, install_component,
    uninstall_component,
};
use crate::runtime_components::{
    LocalInstallIndex, LocalInstallation, RUNTIME_ENGINES, RuntimeComponentDescriptor,
    RuntimeComponentKind, RuntimeComponentSource, RuntimeEngineDescriptor, RuntimeEngineId,
    auxiliary_components, client_target, component,
};

mod local_import;
mod model_output;
#[path = "runtime_components_ui/source_selector.rs"]
mod source_selector;
mod transfers;
use local_import::ImportPicker;
use model_output::{ModelOutput, model_supported};
use source_selector::SourceSelector;
use transfers::Transfer;

const PAGE_MAX_WIDTH: f32 = 1200.0;
const ENGINE_DIALOG: &str = "runtime-engine-dialog";
const OFFICIAL_DIALOG: &str = "runtime-official-dialog";
const DIALOG_CLOSE: &str = "runtime-engine-dialog-close";
const OFFICIAL_BACK: &str = "runtime-official-back";
const OFFICIAL_CONFIRM: &str = "runtime-official-confirm";
const DELETE_CANCEL: &str = "runtime-delete-cancel";
const DELETE_CONFIRM: &str = "runtime-delete-confirm";
const DELETE_DIALOG: &str = "runtime-delete-dialog";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeCatalogSection {
    Engines,
    Software,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DialogKind {
    EngineDetail(RuntimeEngineId),
    OfficialWarning,
    DeleteModel(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TaskPhase {
    Queued,
    Downloading,
    Retrying,
    Verifying,
    Installed,
    Cancelled,
    Failed,
}

impl TaskPhase {
    const fn label(self) -> &'static str {
        match self {
            Self::Queued => "排队中",
            Self::Downloading => "下载中",
            Self::Retrying => "正在重试",
            Self::Verifying => "正在校验",
            Self::Installed => "已安装",
            Self::Cancelled => "已取消",
            Self::Failed => "失败",
        }
    }

    const fn icon(self) -> MaterialIcon {
        match self {
            Self::Queued => MaterialIcon::Schedule,
            Self::Downloading => MaterialIcon::Downloading,
            Self::Retrying => MaterialIcon::Refresh,
            Self::Verifying => MaterialIcon::VerifiedOutlined,
            Self::Installed => MaterialIcon::CheckCircle,
            Self::Cancelled => MaterialIcon::CancelOutlined,
            Self::Failed => MaterialIcon::ErrorOutline,
        }
    }

    const fn color(self) -> ColorRole {
        match self {
            Self::Queued => ColorRole::Tertiary,
            Self::Downloading | Self::Verifying => ColorRole::Primary,
            Self::Retrying => ColorRole::Secondary,
            Self::Installed => ColorRole::Tertiary,
            Self::Cancelled => ColorRole::Outline,
            Self::Failed => ColorRole::Error,
        }
    }

    const fn active(self) -> bool {
        matches!(
            self,
            Self::Queued | Self::Downloading | Self::Retrying | Self::Verifying
        )
    }
}

#[derive(Clone, Debug)]
struct TaskSnapshot {
    transfer: Transfer,
    feedback: Option<String>,
    phase: TaskPhase,
    received_bytes: u64,
    total_bytes: u64,
    error: Option<String>,
}

impl TaskSnapshot {
    fn queued(transfer: Transfer, phase: TaskPhase) -> Self {
        Self {
            transfer,
            phase,
            feedback: None,
            received_bytes: 0,
            total_bytes: 0,
            error: None,
        }
    }

    fn progress(&self) -> Option<f32> {
        (self.total_bytes > 0)
            .then(|| (self.received_bytes as f64 / self.total_bytes as f64).clamp(0.0, 1.0) as f32)
    }
}

struct ActiveJob {
    component_id: String,
    cancel: Arc<AtomicBool>,
}

enum WorkerMessage {
    Progress {
        component_id: String,
        received_bytes: u64,
        total_bytes: u64,
    },
    Verifying {
        component_id: String,
    },
    Finished {
        component_id: String,
        result: Result<Option<String>, String>,
    },
    VersionChecked {
        component_id: String,
        result: Result<VersionStatus, String>,
    },
}

#[derive(Clone, Debug)]
struct VersionCheck {
    checking: bool,
    status: Option<VersionStatus>,
    error: Option<String>,
}

pub enum RuntimeComponentsOutcome {
    Unchanged,
    Changed,
}

pub struct RuntimeComponentsUi {
    source: RuntimeComponentSource,
    source_selector: SourceSelector,
    section: RuntimeCatalogSection,
    manifest_input: String,
    input_error: Option<String>,
    grid: AppResponsiveGrid,
    installs: LocalInstallIndex,
    tasks: HashMap<String, TaskSnapshot>,
    queue: VecDeque<String>,
    import_picker: Option<ImportPicker>,
    model_output: Option<ModelOutput>,
    active: Option<ActiveJob>,
    worker_tx: Sender<WorkerMessage>,
    worker_rx: Receiver<WorkerMessage>,
    version_checks: HashMap<String, VersionCheck>,
    dialog: Option<(AppMaterialDialogModal, DialogKind)>,
    all_files_access: Option<bool>,
    all_files_error: Option<String>,
}

impl RuntimeComponentsUi {
    pub fn new() -> Self {
        Self::new_with_root(LocalInstallIndex::default_root())
    }

    pub fn new_with_root(root: std::path::PathBuf) -> Self {
        let mut grid = AppResponsiveGrid::new(AppResponsiveGridConfig {
            min_item_width: 260.0,
            max_item_width: 380.0,
            hysteresis: 48.0,
            min_columns: 3,
            max_columns: 3,
            cross_axis_spacing: 12.0,
            main_axis_spacing: 12.0,
            padding: GridPadding::new(0.0, 0.0, 0.0, 0.0),
            item_extent: 210.0,
            scale_with_text: false,
            ..AppResponsiveGridConfig::default()
        });
        grid.config.min_columns = 3;
        grid.config.max_columns = 3;
        let (worker_tx, worker_rx) = mpsc::channel();
        Self {
            source: RuntimeComponentSource::Project,
            source_selector: SourceSelector::new(),
            section: RuntimeCatalogSection::Engines,
            manifest_input: String::new(),
            input_error: None,
            grid,
            installs: LocalInstallIndex::scan(root),
            tasks: HashMap::new(),
            queue: VecDeque::new(),
            import_picker: None,
            model_output: None,
            active: None,
            worker_tx,
            worker_rx,
            version_checks: HashMap::new(),
            dialog: None,
            all_files_access: None,
            all_files_error: None,
        }
    }

    pub fn refresh_installs(&mut self) {
        self.installs = LocalInstallIndex::scan(self.installs.root().to_path_buf());
        self.refresh_all_files_access();
    }

    fn refresh_all_files_access(&mut self) {
        #[cfg(target_os = "android")]
        match crate::android_host::has_all_files_access() {
            Ok(granted) => {
                self.all_files_access = Some(granted);
                self.all_files_error = None;
            }
            Err(error) => {
                self.all_files_access = None;
                self.all_files_error = Some(error);
            }
        }
    }

    pub fn is_busy(&self) -> bool {
        self.active.is_some()
            || self
                .import_picker
                .as_ref()
                .is_some_and(ImportPicker::pending)
            || !self.queue.is_empty()
            || self.tasks.values().any(|task| task.phase.active())
            || self.version_checks.values().any(|check| check.checking)
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = self.poll_picker();
        loop {
            match self.worker_rx.try_recv() {
                Ok(WorkerMessage::Progress {
                    component_id,
                    received_bytes,
                    total_bytes,
                }) => {
                    if let Some(task) = self.tasks.get_mut(&component_id)
                        && task.phase != TaskPhase::Cancelled
                    {
                        task.phase = TaskPhase::Downloading;
                        task.received_bytes = received_bytes;
                        task.total_bytes = total_bytes;
                        changed = true;
                    }
                }
                Ok(WorkerMessage::Verifying { component_id }) => {
                    if let Some(task) = self.tasks.get_mut(&component_id)
                        && task.phase != TaskPhase::Cancelled
                    {
                        task.phase = TaskPhase::Verifying;
                        changed = true;
                    }
                }
                Ok(WorkerMessage::Finished {
                    component_id,
                    result,
                }) => {
                    let cancelled = self
                        .tasks
                        .get(&component_id)
                        .is_some_and(|task| task.phase == TaskPhase::Cancelled);
                    match result {
                        Ok(feedback) if !cancelled => {
                            if let Some(task) = self.tasks.get_mut(&component_id) {
                                task.phase = TaskPhase::Installed;
                                task.feedback = feedback;
                                task.error = None;
                                task.received_bytes = task.total_bytes;
                            }
                            self.refresh_installs();
                        }
                        Ok(_) => {
                            self.refresh_installs();
                        }
                        Err(error) if !cancelled => {
                            if let Some(task) = self.tasks.get_mut(&component_id) {
                                task.phase = TaskPhase::Failed;
                                task.error = Some(error);
                            }
                        }
                        Err(_) => {}
                    }
                    self.active = None;
                    changed = true;
                    self.start_next();
                }
                Ok(WorkerMessage::VersionChecked {
                    component_id,
                    result,
                }) => {
                    let entry = self
                        .version_checks
                        .entry(component_id)
                        .or_insert(VersionCheck {
                            checking: false,
                            status: None,
                            error: None,
                        });
                    entry.checking = false;
                    match result {
                        Ok(status) => {
                            entry.status = Some(status);
                            entry.error = None;
                        }
                        Err(error) => {
                            entry.status = None;
                            entry.error = Some(error);
                        }
                    }
                    changed = true;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => break,
            }
        }
        changed
    }

    fn entered_manifest_url(&mut self) -> Option<Option<String>> {
        if self.source == RuntimeComponentSource::Project {
            return Some(None);
        }
        let text = self.manifest_input.trim();
        let parsed = url::Url::parse(text);
        if !text.is_empty()
            && parsed.as_ref().is_ok_and(|url| {
                url.scheme() == "https"
                    && url.host_str().is_some()
                    && url.username().is_empty()
                    && url.password().is_none()
            })
        {
            self.input_error = None;
            Some(Some(text.to_owned()))
        } else {
            self.input_error = Some("Manifest 地址必须是完整 HTTPS URL".into());
            None
        }
    }

    fn begin_version_check(&mut self, component_id: &str) {
        self.version_checks.insert(
            component_id.to_owned(),
            VersionCheck {
                checking: true,
                status: None,
                error: None,
            },
        );
        let root = self.installs.root().to_path_buf();
        let sender = self.worker_tx.clone();
        let id = component_id.to_owned();
        let event_id = id.clone();
        let spawned = thread::Builder::new()
            .name(format!("gamelaucher-runtime-version-{component_id}"))
            .spawn(move || {
                let result = check_component_version(&root, &id);
                let _ = sender.send(WorkerMessage::VersionChecked {
                    component_id: event_id,
                    result,
                });
            });
        if let Err(error) = spawned
            && let Some(check) = self.version_checks.get_mut(component_id)
        {
            check.checking = false;
            check.error = Some(format!("无法创建版本检查线程：{error}"));
        }
    }

    pub fn has_dialog(&self) -> bool {
        self.import_picker.is_some() || self.model_output.is_some() || self.dialog.is_some()
    }

    pub fn is_animating(&self) -> bool {
        self.source_selector.animating
            || self
                .model_output
                .as_ref()
                .is_some_and(ModelOutput::animating)
            || self
                .import_picker
                .as_ref()
                .is_some_and(ImportPicker::animating)
            || self
                .dialog
                .as_ref()
                .is_some_and(|(modal, _)| modal.is_animating())
    }

    pub fn advance(&mut self, elapsed: Duration, reduce_motion: bool) -> bool {
        self.source_selector.advance(elapsed, reduce_motion);
        if self
            .model_output
            .as_mut()
            .is_some_and(|prompt| prompt.advance(elapsed, reduce_motion))
        {
            self.model_output = None;
        }
        if let Some(picker) = &mut self.import_picker {
            picker.advance(elapsed, reduce_motion);
        }
        let elapsed = if reduce_motion {
            Duration::ZERO
        } else {
            elapsed
        };
        let mut closed = false;
        if let Some((modal, _)) = &mut self.dialog {
            modal.reduce_motion = reduce_motion;
            closed = modal
                .advance(elapsed.as_secs_f64())
                .contains(&AppMaterialModalEvent::Closed);
        }
        if closed {
            self.dialog = None;
        }
        self.is_animating()
    }

    pub fn handle_command(
        &mut self,
        command: &Command,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) -> RuntimeComponentsOutcome {
        if self.model_output.is_some() {
            self.output_command(command);
            return RuntimeComponentsOutcome::Changed;
        }
        if self.import_picker.is_some() {
            self.picker_command(command);
            return RuntimeComponentsOutcome::Changed;
        }
        if self.dialog.is_some() {
            return self.handle_dialog_command(command, reduce_motion, dialog_motion);
        }
        if self.source_selector.command(command, reduce_motion) {
            return RuntimeComponentsOutcome::Changed;
        }
        match command {
            Command::Click { key } if key == "runtime-source.project" => {
                self.source = RuntimeComponentSource::Project;
                self.input_error = None;
                RuntimeComponentsOutcome::Changed
            }
            Command::Click { key } if key == "runtime-source.official" => {
                if self.source == RuntimeComponentSource::Official {
                    RuntimeComponentsOutcome::Changed
                } else {
                    self.open_dialog(DialogKind::OfficialWarning, reduce_motion, dialog_motion);
                    RuntimeComponentsOutcome::Changed
                }
            }
            Command::Click { key } if key == "runtime-source.custom" => {
                self.source = RuntimeComponentSource::Custom;
                self.input_error = None;
                RuntimeComponentsOutcome::Changed
            }
            Command::Click { key } if key == "runtime-section.engines" => {
                self.section = RuntimeCatalogSection::Engines;
                RuntimeComponentsOutcome::Changed
            }
            Command::Click { key } if key == "runtime-section.software" => {
                self.section = RuntimeCatalogSection::Software;
                RuntimeComponentsOutcome::Changed
            }
            Command::Click { key } if key == "grant-all-files-access" => {
                #[cfg(target_os = "android")]
                match crate::android_host::open_all_files_access_settings() {
                    Ok(granted) => {
                        self.all_files_access = Some(granted);
                        self.all_files_error = None;
                    }
                    Err(error) => {
                        self.all_files_error = Some(format!("无法打开授权页面：{error}"));
                    }
                }
                RuntimeComponentsOutcome::Changed
            }
            Command::ChangeText { key, value } if key == "runtime-manifest-input" => {
                self.manifest_input = value.clone();
                self.input_error = None;
                RuntimeComponentsOutcome::Changed
            }
            Command::Click { key } if key.starts_with("runtime-engine-card-") => {
                let id = key.trim_start_matches("runtime-engine-card-");
                if let Some(descriptor) = RUNTIME_ENGINES
                    .iter()
                    .find(|descriptor| descriptor.engine.wire_name() == id)
                {
                    self.open_dialog(
                        DialogKind::EngineDetail(descriptor.engine),
                        reduce_motion,
                        dialog_motion,
                    );
                    RuntimeComponentsOutcome::Changed
                } else {
                    RuntimeComponentsOutcome::Unchanged
                }
            }
            Command::Click { key } if key.starts_with("runtime-engine-download-") => {
                let engine_id = key.trim_start_matches("runtime-engine-download-");
                let changed = component_for_engine(engine_id)
                    .is_some_and(|component_id| self.enqueue(component_id, false));
                outcome(changed)
            }
            Command::Click { key } if key.starts_with("runtime-engine-retry-") => {
                let engine_id = key.trim_start_matches("runtime-engine-retry-");
                let changed = component_for_engine(engine_id)
                    .is_some_and(|component_id| self.retry(component_id));
                outcome(changed)
            }
            Command::Click { key } if key.starts_with("runtime-engine-cancel-") => {
                let engine_id = key.trim_start_matches("runtime-engine-cancel-");
                let changed = component_for_engine(engine_id)
                    .is_some_and(|component_id| self.cancel(component_id));
                outcome(changed)
            }
            Command::Click { key } if key.starts_with("runtime-verify-") => {
                outcome(self.model_action(
                    key.trim_start_matches("runtime-verify-"),
                    true,
                    reduce_motion,
                    dialog_motion,
                ))
            }
            Command::Click { key } if key.starts_with("runtime-process-") => {
                outcome(self.model_action(
                    key.trim_start_matches("runtime-process-"),
                    false,
                    reduce_motion,
                    dialog_motion,
                ))
            }
            Command::Click { key } if key.starts_with("runtime-import-") => {
                outcome(self.begin_import(
                    key.trim_start_matches("runtime-import-"),
                    reduce_motion,
                    dialog_motion,
                ))
            }
            Command::Click { key } if key.starts_with("runtime-download-") => {
                let component_id = key.trim_start_matches("runtime-download-");
                let changed = component(component_id)
                    .is_some_and(|descriptor| self.enqueue(descriptor.id, false));
                outcome(changed)
            }
            Command::Click { key } if key.starts_with("runtime-retry-") => {
                let component_id = key.trim_start_matches("runtime-retry-");
                let changed = component(component_id).is_some_and(|_| self.retry(component_id));
                outcome(changed)
            }
            Command::Click { key } if key.starts_with("runtime-cancel-model-") => {
                let component_id = key.trim_start_matches("runtime-cancel-model-");
                outcome(self.cancel(component_id))
            }
            Command::Click { key } if key.starts_with("runtime-cancel-") => {
                let component_id = key.trim_start_matches("runtime-cancel-");
                outcome(self.cancel(component_id))
            }
            Command::Click { key } if key.starts_with("runtime-reinstall-") => {
                let component_id = key.trim_start_matches("runtime-reinstall-");
                if let Some(descriptor) = component(component_id).filter(|descriptor| {
                    model_supported(descriptor) && !self.transfer_busy(descriptor.id)
                }) {
                    let previous = self.source;
                    self.source = RuntimeComponentSource::Official;
                    let changed = self.enqueue(descriptor.id, true);
                    self.source = previous;
                    outcome(changed)
                } else {
                    RuntimeComponentsOutcome::Unchanged
                }
            }
            Command::Click { key } if key.starts_with("runtime-delete-") => {
                let component_id = key.trim_start_matches("runtime-delete-");
                if let Some(descriptor) = component(component_id)
                    && model_supported(descriptor)
                    && !self.transfer_busy(component_id)
                {
                    self.open_dialog(
                        DialogKind::DeleteModel(descriptor.id),
                        reduce_motion,
                        dialog_motion,
                    );
                    RuntimeComponentsOutcome::Changed
                } else {
                    RuntimeComponentsOutcome::Unchanged
                }
            }
            _ => RuntimeComponentsOutcome::Unchanged,
        }
    }

    fn open_dialog(
        &mut self,
        kind: DialogKind,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) {
        if self.dialog.is_some() {
            return;
        }
        let mut modal = show_app_material_dialog_with_motion(
            crate::game_launcher_layout::DIALOG_PRESENTATION,
            reduce_motion,
            None,
            dialog_motion,
        );
        modal.apply_app_barrier(false);
        self.dialog = Some((modal, kind));
        if let DialogKind::EngineDetail(engine) = kind
            && let Some(component_id) = component_for_engine(engine.wire_name())
            && component(component_id).is_some_and(|descriptor| {
                descriptor.repository.starts_with("Gamelauncher-engine-")
                    && target_support_message(descriptor).is_none()
                    && descriptor.blocker.is_none()
            })
        {
            self.begin_version_check(component_id);
        }
    }

    fn handle_dialog_command(
        &mut self,
        command: &Command,
        reduce_motion: bool,
        dialog_motion: AppMaterialDialogMotion,
    ) -> RuntimeComponentsOutcome {
        let Some((_, kind)) = &self.dialog else {
            return RuntimeComponentsOutcome::Unchanged;
        };
        let kind = *kind;
        let system_back = matches!(command, Command::Back);
        let close = matches!(
            command,
            Command::Click { key } if key == DIALOG_CLOSE || key == DELETE_CANCEL
        );
        if system_back || close {
            self.dismiss_dialog(system_back);
            return RuntimeComponentsOutcome::Changed;
        }
        if kind == DialogKind::OfficialWarning {
            if matches!(command, Command::Click { key } if key == OFFICIAL_BACK) {
                self.dismiss_dialog(false);
                return RuntimeComponentsOutcome::Changed;
            }
            if matches!(command, Command::Click { key } if key == OFFICIAL_CONFIRM) {
                self.source = RuntimeComponentSource::Official;
                self.input_error = None;
                self.dismiss_dialog(false);
                return RuntimeComponentsOutcome::Changed;
            }
        }
        if let DialogKind::DeleteModel(component_id) = kind {
            if matches!(command, Command::Click { key } if key == DELETE_CONFIRM) {
                let result = uninstall_component(self.installs.root(), component_id);
                self.dismiss_dialog(false);
                match result {
                    Ok(_) => {
                        self.tasks.remove(component_id);
                        self.input_error = None;
                        self.refresh_installs();
                    }
                    Err(error) => self.input_error = Some(error),
                }
                return RuntimeComponentsOutcome::Changed;
            }
        }
        if let DialogKind::EngineDetail(engine) = kind
            && let Command::Click { key } = command
        {
            let engine_id = engine.wire_name();
            let Some(component_id) = component_for_engine(engine_id) else {
                return RuntimeComponentsOutcome::Unchanged;
            };
            if key == &format!("runtime-engine-import-{engine_id}") {
                return outcome(self.begin_import(component_id, reduce_motion, dialog_motion));
            }
            if key == &format!("engine-check-update-{engine_id}") {
                self.begin_version_check(component_id);
                return RuntimeComponentsOutcome::Changed;
            }
            if key == &format!("runtime-engine-detail-download-{engine_id}") {
                self.dismiss_dialog(false);
                return outcome(self.enqueue(component_id, false));
            }
            if key == &format!("runtime-engine-detail-retry-{engine_id}") {
                self.dismiss_dialog(false);
                return outcome(self.retry(component_id));
            }
            if key == &format!("runtime-engine-detail-cancel-{engine_id}") {
                self.dismiss_dialog(false);
                return outcome(self.cancel(component_id));
            }
        }
        RuntimeComponentsOutcome::Unchanged
    }

    fn dismiss_dialog(&mut self, system_back: bool) {
        let Some((modal, _)) = &mut self.dialog else {
            return;
        };
        let events = if system_back {
            modal.system_back()
        } else {
            modal.dismiss()
        };
        if events.contains(&AppMaterialModalEvent::Closed) {
            self.dialog = None;
        }
    }

    pub fn view_page(
        &mut self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let width = width.max(1.0);
        let height = height.max(1.0);
        let page_width = width.min(PAGE_MAX_WIDTH);
        let horizontal = adaptive_horizontal_padding(width);
        let inner_width = (page_width - horizontal * 2.0).max(1.0);
        let top = adaptive_vertical_padding(width);
        let entries = settings_entries(inner_width);
        let header = AppPageHeader::new("引擎、模型与打包壳").view_with_options(
            "runtime-page-header",
            AppHeaderEnvironment {
                desktop: crate::game_launcher_layout::DESKTOP_LAYOUT,
                ..AppHeaderEnvironment::default()
            },
        );
        let page_header = GameLauncherPageHeader::new("运行组件")
            .description("统一管理游戏引擎、本地视觉模型与打包壳的下载、导入和校验。")
            .icon(MaterialIcon::ExtensionOutlined)
            .top_aligned_view("runtime-components.page-header");

        let mut body = vec![
            catalog_body(
                "runtime-background-note",
                "下载任务在后台继续运行，可随时返回查看状态或重试。",
            ),
            self.source_selector
                .view(self.source, inner_width, theme, font),
        ];
        #[cfg(target_os = "android")]
        body.insert(
            0,
            all_files_access_card(self.all_files_access, self.all_files_error.as_deref()),
        );
        if self.source != RuntimeComponentSource::Project {
            let label = if self.source == RuntimeComponentSource::Official {
                "官方 runtime-component-manifest.json"
            } else {
                "自定义 runtime-component-manifest.json"
            };
            body.push(
                View::new(
                    "runtime-manifest-input",
                    Widget::Input {
                        label: label.into(),
                        value: self.manifest_input.clone(),
                        hint: "https://…/runtime-component-manifest.json".into(),
                        multiline: false,
                    },
                )
                .with_input_prefix_icon(MaterialIcon::Link),
            );
        }
        if let Some(error) = &self.input_error {
            body.push(text(
                "runtime-input-error",
                error,
                13.0,
                ColorRole::Error,
                false,
            ));
        }
        body.push(
            View::group(
                "runtime-section-with-spacing",
                [
                    section_selector(self.section),
                    vertical_spacer("runtime-section-bottom", 4.0),
                ],
            )
            .with_layout(Layout {
                stretch_children: true,
                ..Layout::default()
            }),
        );
        match self.section {
            RuntimeCatalogSection::Engines => {
                body.push(section_heading(
                    "runtime-engine-heading",
                    "游戏引擎",
                    "直接点击引擎卡片查看项目仓库当前版本、本地版本、更新状态与兼容信息。共享后端只下载一次。",
                ));
                body.push(self.engine_grid(inner_width, width > height, theme, reduce_motion));
            }
            RuntimeCatalogSection::Software => {
                body.push(section_heading(
                    "runtime-software-heading",
                    "软件组件",
                    "模型、打包壳与高级运行组件集中在这里；支持的组件可直接一键下载并导入，也可校验后导入本地文件。",
                ));
                for descriptor in auxiliary_components() {
                    body.push(software_component_row(
                        descriptor,
                        self.installs.get(descriptor.id),
                        self.tasks.get(descriptor.id),
                    ));
                }
            }
        }
        let body = View::group("runtime-components.body", body).with_layout(Layout {
            width: Some(inner_width),
            gap: 12.0,
            stretch_children: true,
            ..Layout::default()
        });
        let content = View::group(
            "runtime-components.content",
            [
                entries,
                vertical_spacer("runtime-components.page-header-gap-top", 24.0),
                page_header,
                vertical_spacer("runtime-components.page-header-gap-bottom", 24.0),
                body,
            ],
        )
        .with_layout(Layout {
            width: Some(inner_width),
            stretch_children: true,
            ..Layout::default()
        });
        let scroll = View::new("runtime-components.scroll", Widget::Scroll)
            .with_layout(Layout {
                width: Some(width),
                grow: 1.0,
                ..Layout::default()
            })
            .with_children([centered_row("runtime-components.centered", content, width)]);
        View::new(
            "runtime-components.surface",
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Layout::default()
        })
        .with_children([
            header,
            vertical_spacer("runtime-page-top", top),
            scroll,
            vertical_spacer("runtime-page-bottom", 32.0),
        ])
    }

    fn engine_grid(
        &mut self,
        width: f32,
        landscape: bool,
        theme: &Theme,
        reduce_motion: bool,
    ) -> View {
        let columns = if landscape { 3 } else { 2 };
        self.grid.config.item_extent = if landscape { 210.0 } else { 230.0 };
        self.grid.config.min_columns = columns;
        self.grid.config.max_columns = columns;
        let keys: Vec<String> = RUNTIME_ENGINES
            .iter()
            .map(|descriptor| format!("runtime-engine-card-{}", descriptor.engine.wire_name()))
            .collect();
        let layout = self.grid.layout_keyed(
            f64::from(width),
            &keys,
            None,
            f64::from(theme.config.text_scale),
            false,
            reduce_motion,
        );
        let children = RUNTIME_ENGINES
            .iter()
            .map(|descriptor| {
                engine_card(
                    descriptor,
                    descriptor.runtime_component_id.and_then(component),
                    descriptor
                        .runtime_component_id
                        .and_then(|id| self.tasks.get(id)),
                )
            })
            .collect();
        self.grid
            .content_view("runtime-engine-grid", children, &layout, width)
    }

    pub fn mount_dialog(
        &self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        if let Some(output) = &self.model_output {
            return output.mount(host, width, height, theme, font);
        }
        if let Some(picker) = &self.import_picker {
            return picker.mount(host, width, height);
        }
        let Some((modal, kind)) = &self.dialog else {
            return host;
        };
        let viewport = AppDialogViewport::new(Size::new(width, height));
        let Some(probe) =
            modal.geometry_at_width(viewport, DrawSize::new(360.0, 0.0), f64::from(width))
        else {
            return host;
        };
        let content_width = (probe.body.width() - 48.0).max(0.0) as f32;
        let (base, title, content, metrics, actions, dialog) = match kind {
            DialogKind::OfficialWarning => build_official_warning(content_width, theme, font),
            DialogKind::DeleteModel(component_id) => {
                let descriptor = component(component_id).expect("catalogued model");
                build_delete_dialog(descriptor, content_width, theme, font)
            }
            DialogKind::EngineDetail(id) => {
                let descriptor = RUNTIME_ENGINES
                    .iter()
                    .find(|descriptor| descriptor.engine == *id)
                    .expect("catalogued engine");
                let installation = descriptor
                    .runtime_component_id
                    .and_then(|id| self.installs.get(id));
                let task = descriptor
                    .runtime_component_id
                    .and_then(|id| self.tasks.get(id));
                let version_check = descriptor
                    .runtime_component_id
                    .and_then(|id| self.version_checks.get(id));
                build_engine_dialog(
                    *id,
                    installation,
                    task,
                    version_check,
                    content_width,
                    theme,
                    font,
                )
            }
        };
        let intrinsic = DrawSize::new(
            360.0,
            AppMaterialDialog::intrinsic_height(probe.body.width() as f32, metrics, &actions),
        );
        let Some(snapshot) = modal.geometry_at_width(viewport, intrinsic, f64::from(width)) else {
            return host;
        };
        let child = dialog.view(
            base,
            Size::new(snapshot.body.width() as f32, snapshot.body.height() as f32),
            metrics,
            None,
            title,
            content,
            actions,
        );
        modal.mount_at_width(base, host, child, viewport, intrinsic, f64::from(width))
    }
}

fn settings_entries(width: f32) -> View {
    let card_width = (width - 32.0).max(1.0);
    let cards = [
        (
            "settings.full",
            "完整设置",
            "外观、显示、性能、翻译与虚拟按键",
            MaterialIcon::DisplaySettings,
        ),
        (
            "settings.resource-search",
            "资源搜索",
            "搜索并发、TouchGal 令牌与 Charlotte 站点配置",
            MaterialIcon::ManageSearch,
        ),
        (
            "settings.engine-status",
            "引擎与外置应用状态",
            "检查已安装引擎、运行库与外置应用的可用性",
            MaterialIcon::ExtensionOutlined,
        ),
    ]
    .map(|(key, title, subtitle, symbol)| {
        let icon = |name: &str, icon| {
            View::new(
                format!("{key}.{name}"),
                Widget::Icon {
                    icon,
                    size: 24.0,
                    color: ColorRole::OnSurfaceVariant,
                },
            )
            .with_layout(Layout {
                width: Some(24.0),
                height: Some(24.0),
                ..Default::default()
            })
        };
        let row = AppMasterDetailSelectionTile::new(title)
            .subtitle(subtitle)
            .leading(icon("leading", symbol))
            .trailing(icon("chevron", MaterialIcon::ChevronRightRounded))
            .min_tile_height(if DESKTOP_LAYOUT { 46.0 } else { 72.0 })
            .view(
                &format!("{key}.open"),
                &AppMasterDetailSelectionTransition::new(false, true),
                DESKTOP_LAYOUT,
            );
        View::new(
            format!("{key}.card"),
            Widget::Surface {
                color: ColorRole::SurfaceContainerLow,
                radius: 24.0,
            },
        )
        .with_layout(Layout {
            width: Some(card_width),
            stretch_children: true,
            ..Default::default()
        })
        .with_children([row])
    });
    let entries = View::group("runtime-settings-cards", cards).with_layout(Layout {
        width: Some(card_width),
        gap: 12.0,
        stretch_children: true,
        ..Default::default()
    });
    View::group(
        "runtime-settings-entries",
        [
            vertical_spacer("runtime-settings-top", 16.0),
            centered_row("runtime-settings-inset", entries, width),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        ..Default::default()
    })
}

fn section_selector(selected: RuntimeCatalogSection) -> View {
    let options = [("engines", "引擎"), ("software", "软件")];
    let selected_key = match selected {
        RuntimeCatalogSection::Engines => "engines",
        RuntimeCatalogSection::Software => "software",
    };
    segmented(
        "runtime-section",
        &options,
        selected_key,
        &[
            (
                MaterialIcon::SportsEsportsOutlined,
                MaterialIcon::SportsEsportsOutlined,
            ),
            (MaterialIcon::WidgetsOutlined, MaterialIcon::WidgetsOutlined),
        ],
    )
}

fn segmented(
    key: &str,
    options: &[(&str, &str)],
    selected: &str,
    icons: &[(MaterialIcon, MaterialIcon)],
) -> View {
    let actions = options
        .iter()
        .enumerate()
        .map(|(index, (value, label))| {
            let mut button =
                AppExpressiveButton::new(*label, ButtonStyle::Outlined).size(AppButtonSize::Small);
            if let Some((normal, selected_icon)) = icons.get(index) {
                button = button.icon(if *value == selected {
                    *selected_icon
                } else {
                    *normal
                });
            }
            ((*value).into(), button)
        })
        .collect::<Vec<_>>();
    let selected = BTreeSet::from([selected.to_owned()]);
    let group = AppConnectedButtonGroup::segments(&actions, &selected, false).view(key);
    if DESKTOP_LAYOUT {
        crate::runtime_overlay_widgets::compact_segment_group(group)
    } else {
        group
    }
}

fn catalog_body(key: &str, value: &str) -> View {
    let (size, line) = if DESKTOP_LAYOUT {
        AppDesktopDensity::BODY
    } else {
        (14.0, 20.0)
    };
    text(key, value, size, ColorRole::OnSurface, false).with_text_format(TextFormat {
        line_height: Some(line / size),
        platform_even_leading: true,
        letter_spacing: if DESKTOP_LAYOUT { 0.0 } else { 0.25 },
        ..TextFormat::default()
    })
}

fn section_heading(key: &str, title: &str, description: &str) -> View {
    let (size, line) = if DESKTOP_LAYOUT {
        AppDesktopDensity::TITLE_LARGE
    } else {
        (22.0, 28.0)
    };
    View::group(
        format!("{key}.group"),
        [
            View::new(
                format!("{key}.title"),
                Widget::Text {
                    text: title.into(),
                    size,
                    color: ColorRole::OnSurface,
                    heading: true,
                },
            )
            .with_text_format(TextFormat {
                weight: 400.0,
                line_height: Some(line / size),
                platform_even_leading: true,
                ..TextFormat::default()
            }),
            catalog_body(&format!("{key}.description"), description),
        ],
    )
    .with_layout(Layout {
        gap: 8.0,
        stretch_children: true,
        ..Layout::default()
    })
}

fn engine_runtime_status(
    descriptor: &RuntimeEngineDescriptor,
    component: Option<&RuntimeComponentDescriptor>,
    task: Option<&TaskSnapshot>,
) -> String {
    let Some(component) = component else {
        return "内置 · 无需下载".into();
    };
    if let Some(task) = task
        && matches!(task.transfer, Transfer::Local { .. })
        && task.phase != TaskPhase::Installed
    {
        return task.label().into();
    }
    if component.blocker.is_some() {
        return "暂不可用".into();
    }
    if let Some(message) = target_support_message(component) {
        return message;
    }
    let _ = descriptor;
    task.map_or("未下载", TaskSnapshot::label).into()
}

fn target_support_message(component: &RuntimeComponentDescriptor) -> Option<String> {
    let (platform, abi) = client_target();
    if !component.supports_platform(platform) {
        return Some("当前平台不可用".into());
    }
    if component.tested_targets.is_empty()
        || component
            .tested_targets
            .iter()
            .any(|target| target.platform == platform && target.abi == abi)
    {
        return None;
    }
    let available = component
        .tested_targets
        .iter()
        .filter(|target| target.platform == platform)
        .map(|target| target.abi)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
        .join(", ");
    let mut message = format!("当前设备 ABI {abi} 无可用构件");
    if !available.is_empty() {
        message.push_str(&format!("，已发布 {available}"));
    }
    Some(message)
}

// Launcher engine_type_visuals.dart supplies these brand colors independently of theme.
fn engine_icon(engine: RuntimeEngineId) -> (MaterialIcon, [u8; 4]) {
    use RuntimeEngineId::*;
    let (icon, rgb) = match engine {
        Kr2 => (engine.icon(), 0xd7b36a_u32),
        Artemis => (MaterialIcon::ViewInArOutlined, 0x9c6bff),
        Tyrano => (engine.icon(), 0xb26cff),
        Rpg => (engine.icon(), 0x3dd6a6),
        RpgRgss => (engine.icon(), 0x7bb8ff),
        Rmmz => (MaterialIcon::MapOutlined, 0xffc857),
        Vn => (MaterialIcon::MenuBookOutlined, 0xff7aa2),
        WebOther => (MaterialIcon::Public, 0x4ab3ff),
        Ons => (engine.icon(), 0xef6f6c),
        Renpy => (MaterialIcon::MenuBookOutlined, 0xf26f8f),
        Godot => (engine.icon(), 0x478cbf),
        Siglus => (MaterialIcon::AutoAwesomeMotionRounded, 0x8d7bd8),
        Windows => (MaterialIcon::DesktopWindows, 0x55c7ff),
    };
    let [_, red, green, blue] = rgb.to_be_bytes();
    (icon, [red, green, blue, 255])
}

fn engine_card(
    descriptor: &RuntimeEngineDescriptor,
    component: Option<&RuntimeComponentDescriptor>,
    task: Option<&TaskSnapshot>,
) -> View {
    let key = format!("runtime-engine-card-{}", descriptor.engine.wire_name());
    let status = engine_runtime_status(descriptor, component, task);
    let supported = component
        .is_some_and(|item| target_support_message(item).is_none() && item.blocker.is_none());
    let can_download = supported && component.is_some_and(|item| item.default_downloadable);

    let (icon, accent) = engine_icon(descriptor.engine);
    let top = View::group(
        format!("{key}.top"),
        [
            View::new(
                format!("{key}.icon-surface"),
                Widget::Surface {
                    color: ColorRole::SurfaceContainerHighest,
                    radius: 12.0,
                },
            )
            .with_layout(Layout {
                width: Some(42.0),
                height: Some(42.0),
                ..Layout::default()
            })
            .with_children([View::new(
                format!("{key}.icon"),
                Widget::Icon {
                    icon,
                    size: 25.0,
                    color: descriptor.engine.accent(),
                },
            )
            .with_surface_color(accent)]),
            View::group(format!("{key}.spacer"), []).with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            }),
            View::new(
                format!("{key}.chevron"),
                Widget::Icon {
                    icon: MaterialIcon::ChevronRight,
                    size: 24.0,
                    color: ColorRole::OnSurface,
                },
            ),
        ],
    )
    .with_layout(Layout {
        direction: Direction::Row,
        height: Some(42.0),
        gap: 0.0,
        ..Layout::default()
    });

    let (title_size, title_line) = if DESKTOP_LAYOUT {
        AppDesktopDensity::BODY
    } else {
        (16.0, 24.0)
    };
    let title = View::new(
        format!("{key}.title"),
        Widget::Text {
            text: descriptor.engine.label().into(),
            size: title_size,
            color: ColorRole::OnSurface,
            heading: false,
        },
    )
    .with_text_format(TextFormat {
        weight: 500.0,
        line_height: Some(title_line / title_size),
        platform_even_leading: true,
        overflow: TextOverflow::Ellipsis,
        ..TextFormat::default()
    })
    .with_layout(Layout {
        height: Some(title_line),
        ..Layout::default()
    });
    let scope = View::new(
        format!("{key}.scope"),
        Widget::Text {
            text: descriptor.scope.into(),
            size: 12.0,
            color: ColorRole::OnSurface,
            heading: false,
        },
    )
    .with_text_format(TextFormat {
        line_height: Some(16.0 / 12.0),
        overflow: TextOverflow::Ellipsis,
        ..TextFormat::default()
    })
    .with_layout(Layout {
        height: Some(0.0),
        grow: 1.0,
        ..Layout::default()
    });

    let action = if component.is_none() {
        card_status_icon(
            &format!("{key}.builtin"),
            MaterialIcon::CheckCircleOutline,
            ColorRole::DefaultIcon,
        )
    } else if !supported
        && !task.is_some_and(|task| {
            matches!(task.transfer, Transfer::Local { .. }) && task.phase != TaskPhase::Installed
        })
    {
        card_status_icon(
            &format!("{key}.blocked"),
            MaterialIcon::BlockOutlined,
            ColorRole::DefaultIcon,
        )
    } else if task
        .is_some_and(|task| matches!(task.phase, TaskPhase::Failed | TaskPhase::Cancelled))
    {
        card_icon_button(
            &format!("runtime-engine-retry-{}", descriptor.engine.wire_name()),
            &format!("重试 {} 运行时", descriptor.engine.label()),
            MaterialIcon::Refresh,
            false,
        )
    } else if task.is_none() && can_download {
        card_icon_button(
            &format!("runtime-engine-download-{}", descriptor.engine.wire_name()),
            &format!("下载 {} 运行时", descriptor.engine.label()),
            MaterialIcon::DownloadOutlined,
            false,
        )
    } else if task.is_some_and(|task| task.phase.active()) {
        card_icon_button(
            &format!("runtime-engine-cancel-{}", descriptor.engine.wire_name()),
            &format!("取消 {} 运行时任务", descriptor.engine.label()),
            MaterialIcon::Close,
            false,
        )
    } else if task.is_some_and(|task| task.phase == TaskPhase::Installed) {
        card_status_icon(
            &format!("{key}.installed"),
            MaterialIcon::CheckCircle,
            ColorRole::Tertiary,
        )
    } else {
        card_status_icon(
            &format!("{key}.on-demand"),
            MaterialIcon::Inventory2Outlined,
            ColorRole::OnSurfaceVariant,
        )
    };
    let status_color = if task.is_some_and(|task| task.phase == TaskPhase::Failed) {
        ColorRole::Error
    } else {
        ColorRole::OnSurface
    };
    let bottom = View::group(
        format!("{key}.bottom"),
        [
            text(&format!("{key}.status"), &status, 12.0, status_color, false)
                .with_text_format(TextFormat {
                    weight: 500.0,
                    line_height: Some(16.0 / 12.0),
                    platform_even_leading: true,
                    overflow: TextOverflow::Ellipsis,
                    ..TextFormat::default()
                })
                .with_layout(Layout {
                    grow: 1.0,
                    height: Some(16.0),
                    ..Layout::default()
                }),
            action,
        ],
    )
    .with_layout(Layout {
        direction: Direction::Row,
        height: Some(42.0),
        gap: 4.0,
        ..Layout::default()
    });
    let mut rows = vec![
        top,
        vertical_spacer(format!("{key}.before-title"), 8.0),
        title,
        vertical_spacer(format!("{key}.before-scope"), 4.0),
        scope,
    ];
    if let Some(progress) = task.and_then(|task| {
        (task.phase == TaskPhase::Downloading)
            .then(|| task.progress())
            .flatten()
    }) {
        rows.push(vertical_spacer(format!("{key}.before-progress"), 6.0));
        rows.push(
            View::new(
                format!("{key}.progress"),
                Widget::ProgressBar {
                    label: format!("{} 任务进度", descriptor.engine.label()),
                    value: Some(progress),
                    track: ColorRole::SurfaceContainerHighest,
                    thickness: 4.0,
                },
            )
            .with_layout(Layout {
                height: Some(6.0),
                ..Layout::default()
            }),
        );
    }
    rows.push(vertical_spacer(format!("{key}.before-status"), 6.0));
    rows.push(bottom);
    let content = View::group(format!("{key}.content"), rows).with_layout(Layout {
        padding: 12.0,
        grow: 1.0,
        stretch_children: true,
        ..Layout::default()
    });
    let surface = View::new(
        format!("{key}.surface"),
        Widget::Surface {
            color: ColorRole::SurfaceContainerLow,
            radius: 24.0,
        },
    )
    .with_layout(Layout {
        grow: 1.0,
        ..Layout::default()
    })
    .with_children([content]);
    let card = View::new(
        key.clone(),
        Widget::HitTarget {
            label: format!("{} · {}", descriptor.engine.label(), status),
        },
    )
    .with_layout(Layout {
        grow: 1.0,
        ..Layout::default()
    })
    .with_hit_target_style(HitTargetStyle::new(
        ColorRole::OnSurface,
        24.0,
        0.06,
        0.10,
        0.10,
    ))
    .with_children([surface]);
    View::group(format!("{key}.margin"), [card]).with_layout(Layout {
        padding: 4.0,
        grow: 1.0,
        ..Layout::default()
    })
}

fn card_status_icon(key: &str, icon: MaterialIcon, color: ColorRole) -> View {
    View::new(
        key,
        Widget::Icon {
            icon,
            size: 24.0,
            color,
        },
    )
    .with_layout(Layout {
        width: Some(42.0),
        height: Some(42.0),
        padding: 9.0,
        ..Layout::default()
    })
    .with_semantics_excluded()
}

fn card_icon_button(key: &str, label: &str, icon: MaterialIcon, disabled: bool) -> View {
    View::new(
        key,
        Widget::HitTarget {
            label: label.into(),
        },
    )
    .with_layout(Layout {
        width: Some(42.0),
        height: Some(42.0),
        padding: 9.0,
        ..Layout::default()
    })
    .with_hit_target_style(HitTargetStyle::new(
        ColorRole::Primary,
        21.0,
        0.08,
        0.10,
        0.10,
    ))
    .disabled(disabled)
    .with_children([View::new(
        format!("{key}.icon"),
        Widget::Icon {
            icon,
            size: 24.0,
            color: ColorRole::OnSurfaceVariant,
        },
    )
    .with_semantics_excluded()])
}

#[cfg(target_os = "android")]
fn all_files_access_card(granted: Option<bool>, error: Option<&str>) -> View {
    let detail = if let Some(error) = error {
        format!("无法检查授权：{error}")
    } else if granted == Some(true) {
        "已授权，可直接识别和启动公共存储中的游戏。".into()
    } else {
        "用于识别和启动你选择的公共存储游戏目录。".into()
    };
    let labels = View::group(
        "runtime-all-files.labels",
        [
            View::new(
                "runtime-all-files.title",
                Widget::Text {
                    text: "所有文件访问".into(),
                    size: 16.0,
                    color: ColorRole::OnSurface,
                    heading: false,
                },
            ),
            text(
                "runtime-all-files.detail",
                &detail,
                14.0,
                ColorRole::OnSurfaceVariant,
                false,
            ),
        ],
    )
    .with_layout(Layout {
        grow: 1.0,
        gap: 2.0,
        ..Layout::default()
    });
    let granted_now = granted == Some(true);
    let action = AppExpressiveButton::new(
        if granted_now {
            "已授权"
        } else {
            "去授权"
        },
        ButtonStyle::Filled,
    )
    .icon(if granted_now {
        MaterialIcon::Check
    } else {
        MaterialIcon::OpenInNewOutlined
    })
    .disabled(granted_now)
    .view("grant-all-files-access");
    let row = View::group(
        "runtime-all-files.row",
        [
            View::new(
                "runtime-all-files.icon",
                Widget::Icon {
                    icon: MaterialIcon::FolderOpenOutlined,
                    size: 24.0,
                    color: ColorRole::OnSurfaceVariant,
                },
            )
            .with_layout(Layout {
                width: Some(24.0),
                height: Some(24.0),
                ..Layout::default()
            }),
            labels,
            action,
        ],
    )
    .with_layout(Layout {
        direction: Direction::Row,
        gap: 12.0,
        ..Layout::default()
    });
    View::new(
        "runtime-all-files.card",
        Widget::Surface {
            color: ColorRole::SurfaceContainerLow,
            radius: 16.0,
        },
    )
    .with_layout(Layout {
        padding: 16.0,
        gap: 0.0,
        ..Layout::default()
    })
    .with_children([row])
}

fn software_component_row(
    component: &RuntimeComponentDescriptor,
    installation: Option<&LocalInstallation>,
    task: Option<&TaskSnapshot>,
) -> View {
    let key = format!("runtime-component-{}", component.id);
    let supported = if component.trusted_release.is_some() {
        model_supported(component)
    } else {
        component.supports_platform(client_target().0)
    };
    let blocked = component.blocker.is_some();
    let subtitle = if let Some(blocker) = component.blocker {
        format!("暂不可用 · {blocker}")
    } else if component.kind == RuntimeComponentKind::Shell {
        format!("打包时按目标 ABI 自动下载 · {}", component.repository)
    } else if !supported {
        if component.trusted_release.is_some() {
            "当前平台不可用：官方套件仅支持 Windows x64/Vulkan".into()
        } else {
            format!("当前客户端无需下载 · {}", component.repository)
        }
    } else {
        format!("{} · {}", component.kind.label(), component.repository)
    };
    let mut trailing = Vec::new();
    if supported {
        trailing.push(card_icon_button(
            &format!("runtime-import-{}", component.id),
            &format!("从外部文件导入 {}", component.display_name),
            MaterialIcon::UploadFileOutlined,
            task.is_some_and(|task| task.phase.active()),
        ));
    }
    let active = task.is_some_and(|task| task.phase.active());
    let failed =
        task.is_some_and(|task| matches!(task.phase, TaskPhase::Failed | TaskPhase::Cancelled));
    if failed {
        trailing.push(card_icon_button(
            &format!("runtime-retry-{}", component.id),
            &format!("重试 {}", component.display_name),
            MaterialIcon::Refresh,
            false,
        ));
    } else if task.is_none() && supported && component.default_downloadable && !blocked {
        trailing.push(card_icon_button(
            &format!("runtime-download-{}", component.id),
            &format!("下载 {}", component.display_name),
            MaterialIcon::DownloadOutlined,
            false,
        ));
    } else if active {
        trailing.push(card_icon_button(
            &format!("runtime-cancel-{}", component.id),
            &format!("取消 {}", component.display_name),
            MaterialIcon::Close,
            false,
        ));
    } else if task.is_some_and(|task| task.phase == TaskPhase::Installed) {
        trailing.push(card_status_icon(
            &format!("{key}.installed-icon"),
            task.map(|task| task.phase.icon())
                .unwrap_or(MaterialIcon::CheckCircle),
            task.map(|task| task.phase.color())
                .unwrap_or(ColorRole::Tertiary),
        ));
    } else {
        trailing.push(card_status_icon(
            &format!("{key}.on-demand"),
            MaterialIcon::Inventory2Outlined,
            ColorRole::OnSurfaceVariant,
        ));
    }
    let header = View::group(
        format!("{key}.header"),
        [
            View::new(
                format!("{key}.icon"),
                Widget::Icon {
                    icon: component.kind.icon(),
                    size: 24.0,
                    color: ColorRole::OnSurfaceVariant,
                },
            )
            .with_layout(Layout {
                width: Some(24.0),
                height: Some(24.0),
                ..Layout::default()
            }),
            View::group(
                format!("{key}.labels"),
                [
                    View::new(
                        format!("{key}.title"),
                        Widget::Text {
                            text: component.display_name.into(),
                            size: 16.0,
                            color: ColorRole::OnSurface,
                            heading: false,
                        },
                    )
                    .with_text_format(TextFormat {
                        overflow: TextOverflow::Ellipsis,
                        ..TextFormat::default()
                    }),
                    text(
                        &format!("{key}.subtitle"),
                        &subtitle,
                        14.0,
                        ColorRole::OnSurfaceVariant,
                        false,
                    ),
                ],
            )
            .with_layout(Layout {
                grow: 1.0,
                gap: 2.0,
                ..Layout::default()
            }),
            View::group(format!("{key}.trailing"), trailing).with_layout(Layout {
                direction: Direction::Row,
                gap: 0.0,
                ..Layout::default()
            }),
        ],
    )
    .with_layout(Layout {
        direction: Direction::Row,
        gap: 16.0,
        ..Layout::default()
    });
    let mut children = vec![header];
    if let Some(release) = component.trusted_release {
        let actions_enabled = model_supported(component) && !active;
        let details = View::group(
            format!("{key}.trusted"),
            [
                detail_line(
                    &format!("{key}.purpose"),
                    &format!("用途：{}", release.purpose),
                ),
                detail_line(
                    &format!("{key}.version"),
                    &format!(
                        "版本 {} · {} · Windows/x64",
                        release.version,
                        format_bytes(release.size_bytes)
                    ),
                ),
                detail_line(
                    &format!("{key}.source"),
                    &format!("来源：{}", release.source_name),
                ),
                detail_line(
                    &format!("{key}.license"),
                    &format!("许可证：{}", release.license_name),
                ),
                detail_line(
                    &format!("{key}.hardware"),
                    &format!("硬件：{}", release.hardware_requirements),
                ),
                detail_line(
                    &format!("{key}.mode"),
                    "模式：离线文件处理；仅处理本地图片或帧文件，不冒充实时渲染管线。",
                ),
                View::group(
                    format!("{key}.actions"),
                    [
                        MaterialButton::new(
                            format!("runtime-verify-{}", component.id),
                            "一键下载并验证",
                            ButtonStyle::Filled,
                        )
                        .icon(MaterialIcon::ScienceOutlined)
                        .disabled(!actions_enabled)
                        .view(),
                        MaterialButton::new(
                            format!("runtime-process-{}", component.id),
                            "处理本地文件",
                            ButtonStyle::Outlined,
                        )
                        .icon(MaterialIcon::ImageOutlined)
                        .disabled(!actions_enabled)
                        .view(),
                        MaterialButton::new(
                            format!("runtime-reinstall-{}", component.id),
                            "重新安装",
                            ButtonStyle::Outlined,
                        )
                        .icon(MaterialIcon::SystemUpdateAlt)
                        .disabled(!actions_enabled)
                        .view(),
                        MaterialButton::new(
                            format!("runtime-delete-{}", component.id),
                            "删除",
                            ButtonStyle::Text,
                        )
                        .icon(MaterialIcon::DeleteOutline)
                        .disabled(!actions_enabled || installation.is_none())
                        .view(),
                        MaterialButton::new(
                            format!("runtime-cancel-model-{}", component.id),
                            "取消",
                            ButtonStyle::Text,
                        )
                        .icon(MaterialIcon::Close)
                        .disabled(!active)
                        .view(),
                    ],
                )
                .with_layout(Layout {
                    direction: Direction::Wrap,
                    gap: 8.0,
                    ..Layout::default()
                }),
            ],
        )
        .with_layout(Layout {
            gap: 2.0,
            padding: 8.0,
            ..Layout::default()
        });
        children.push(details);
    }
    if let Some(task) = task {
        let mut task_rows = vec![
            View::group(
                format!("{key}.task-heading"),
                [
                    text(
                        &format!("{key}.task-phase"),
                        task.label(),
                        12.0,
                        ColorRole::OnSurface,
                        false,
                    ),
                    text(
                        &format!("{key}.task-bytes"),
                        &if task.total_bytes > 0 {
                            format!(
                                "{} / {}",
                                format_bytes(task.received_bytes),
                                format_bytes(task.total_bytes)
                            )
                        } else {
                            String::new()
                        },
                        12.0,
                        ColorRole::OnSurfaceVariant,
                        false,
                    ),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                gap: 8.0,
                ..Layout::default()
            }),
        ];
        if task.phase == TaskPhase::Downloading
            && let Some(progress) = task.progress()
        {
            task_rows.push(
                View::new(
                    format!("{key}.task-progress"),
                    Widget::ProgressBar {
                        label: format!("{} {}进度", component.display_name, task.label()),
                        value: Some(progress),
                        track: ColorRole::SurfaceContainerHighest,
                        thickness: 4.0,
                    },
                )
                .with_layout(Layout {
                    height: Some(4.0),
                    ..Layout::default()
                }),
            );
        }
        if let Some(feedback) = &task.feedback {
            task_rows.push(text(
                &format!("{key}.task-feedback"),
                feedback,
                12.0,
                ColorRole::OnSurfaceVariant,
                false,
            ));
        }
        if let Some(error) = &task.error {
            task_rows.push(text(
                &format!("{key}.task-error"),
                error,
                12.0,
                ColorRole::Error,
                false,
            ));
        }
        children.push(
            View::group(format!("{key}.task"), task_rows).with_layout(Layout {
                gap: 4.0,
                stretch_children: true,
                ..Layout::default()
            }),
        );
    }
    if let Some(installed) = installation {
        children.push(detail_line(
            &format!("{key}.installed"),
            &format!(
                "本地版本 {} · {} 个文件 · {} · {}",
                installed.version,
                installed.file_count,
                format_bytes(installed.total_bytes),
                installed.state.label()
            ),
        ));
    }
    View::group(key, children).with_layout(Layout {
        padding: 6.0,
        gap: 4.0,
        stretch_children: true,
        ..Layout::default()
    })
}

fn detail_line(key: &str, value: &str) -> View {
    text(key, value, 12.0, ColorRole::OnSurfaceVariant, false)
}

fn engine_dialog_header(descriptor: &RuntimeEngineDescriptor) -> String {
    descriptor.engine.label().into()
}

fn engine_dialog_body(
    descriptor: &RuntimeEngineDescriptor,
    installation: Option<&LocalInstallation>,
    task: Option<&TaskSnapshot>,
    version_check: Option<&VersionCheck>,
) -> View {
    let mut sections: Vec<(&str, String)> = vec![
        ("使用范围", descriptor.scope.into()),
        ("识别特征", descriptor.detection.into()),
        ("运行后端", descriptor.backend_description.into()),
        ("使用流程", descriptor.usage_flow.into()),
    ];
    let component = descriptor.runtime_component_id.and_then(component);
    if let Some(component) = component {
        let support = engine_runtime_status(descriptor, Some(component), task);
        if let Some(task) = task
            && matches!(task.transfer, Transfer::Local { .. })
        {
            let progress = if task.total_bytes > 0 {
                format!(
                    "{} · {} / {}",
                    task.label(),
                    format_bytes(task.received_bytes),
                    format_bytes(task.total_bytes)
                )
            } else {
                task.label().into()
            };
            sections.push(("本地文件导入", progress));
        }
        if let Some(reason) = target_support_message(component) {
            sections.push(("当前设备兼容性", reason));
        }
        sections.push(("运行组件状态", support));
        let shared = if component.id == "wine" {
            "；Wine-backed 引擎共享一次下载结果。"
        } else {
            ""
        };
        sections.push((
            "下载组件",
            format!(
                "{} · {}{}",
                component.display_name, component.repository, shared
            ),
        ));
        if let Some(check) = version_check {
            if check.checking {
                sections.push(("项目仓库版本", "正在检查项目兼容仓库的当前版本…".into()));
            } else if let Some(status) = &check.status {
                sections.push((
                    "项目仓库版本",
                    format!("{} · github.com", status.repository_version),
                ));
                sections.push((
                    "本地版本",
                    status
                        .installed_version
                        .clone()
                        .unwrap_or_else(|| "尚未安装".into()),
                ));
                sections.push((
                    "更新状态",
                    if status.current() {
                        "已是当前项目兼容版".into()
                    } else if status.update_available() {
                        "检测到项目仓库更新，可直接更新并导入".into()
                    } else {
                        "当前未安装，可直接下载并导入".into()
                    },
                ));
            } else if let Some(error) = &check.error {
                sections.push(("仓库版本检查", format!("检查失败：{error}")));
            }
        } else if let Some(installed) = installation {
            sections.push(("本地版本", installed.version.clone()));
            sections.push((
                "更新状态",
                format!(
                    "已检测到本地安装；{} · {} 个文件 · {}",
                    installed.state.label(),
                    installed.file_count,
                    format_bytes(installed.total_bytes)
                ),
            ));
        }
        if component.id == "wine" {
            sections.push((
                "上游同步策略",
                "GameLauncher 以 GameNative proton-wine 为直接上游，并把自身 Android、输入、窗口等改动保留为可重复 overlay；同步上游后在干净候选上三方应用、重新构建并验证，不会覆盖当前自改源码。".into(),
            ));
        }
        if let Some(error) = task.and_then(|task| task.error.as_deref()) {
            sections.push(("失败原因", error.to_owned()));
        }
    }
    let mut children = Vec::new();
    for (index, (title, body)) in sections.into_iter().enumerate() {
        children.push(
            View::group(
                format!("runtime-engine-detail-{index}"),
                [
                    View::new(
                        format!("runtime-engine-detail-{index}.title"),
                        Widget::Text {
                            text: title.into(),
                            size: 14.0,
                            color: ColorRole::OnSurface,
                            heading: false,
                        },
                    )
                    .with_text_format(TextFormat {
                        weight: 500.0,
                        line_height: Some(20.0 / 14.0),
                        ..TextFormat::default()
                    }),
                    text(
                        &format!("runtime-engine-detail-{index}.body"),
                        &body,
                        14.0,
                        ColorRole::OnSurfaceVariant,
                        false,
                    ),
                ],
            )
            .with_layout(Layout {
                gap: 3.0,
                stretch_children: true,
                ..Layout::default()
            }),
        );
    }
    if let Some(task) = task
        && task.phase == TaskPhase::Downloading
        && let Some(progress) = task.progress()
    {
        children.push(
            View::new(
                "runtime-engine-detail-progress",
                Widget::ProgressBar {
                    label: format!("{} 任务进度", descriptor.engine.label()),
                    value: Some(progress),
                    track: ColorRole::SurfaceContainerHighest,
                    thickness: 4.0,
                },
            )
            .with_layout(Layout {
                height: Some(4.0),
                ..Layout::default()
            }),
        );
        children.push(text(
            "runtime-engine-detail-progress-bytes",
            &format!(
                "{} / {}",
                format_bytes(task.received_bytes),
                format_bytes(task.total_bytes)
            ),
            12.0,
            ColorRole::OnSurfaceVariant,
            false,
        ));
    }
    View::group("runtime-engine-detail-content", children).with_layout(Layout {
        gap: 12.0,
        stretch_children: true,
        ..Layout::default()
    })
}

fn build_official_warning(
    content_width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> (
    &'static str,
    View,
    View,
    DialogChildMetrics,
    Vec<AppDialogAction>,
    AppMaterialDialog,
) {
    let title_text = "官方仓库兼容性警告";
    let body_text = "官方原版未经过 GameLauncher 的补丁与兼容性测试，可能无法启动、缺少功能或性能较低。仍建议使用默认的项目改版仓库。";
    let title = text(
        "runtime-official-title",
        title_text,
        20.0,
        ColorRole::OnSurface,
        true,
    );
    let body = text(
        "runtime-official-body",
        body_text,
        14.0,
        ColorRole::OnSurfaceVariant,
        false,
    );
    let metrics = DialogChildMetrics {
        icon_height: None,
        title_height: measure_text_height(font, theme, title_text, 20.0, content_width, 600.0, 1.4),
        content_height: measure_text_height(
            font,
            theme,
            body_text,
            14.0,
            content_width,
            400.0,
            20.0 / 14.0,
        ),
        actions_height: 48.0,
    };
    let actions = vec![
        action_button(
            OFFICIAL_BACK,
            "返回默认源",
            ButtonStyle::Text,
            false,
            font,
            theme,
        ),
        action_button(
            OFFICIAL_CONFIRM,
            "仍然使用官方源",
            ButtonStyle::Filled,
            false,
            font,
            theme,
        ),
    ];
    let dialog = AppMaterialDialog {
        semantic_title: title_text.into(),
        ..AppMaterialDialog::default()
    };
    (OFFICIAL_DIALOG, title, body, metrics, actions, dialog)
}

fn build_engine_dialog(
    engine: RuntimeEngineId,
    installation: Option<&LocalInstallation>,
    task: Option<&TaskSnapshot>,
    version_check: Option<&VersionCheck>,
    content_width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> (
    &'static str,
    View,
    View,
    DialogChildMetrics,
    Vec<AppDialogAction>,
    AppMaterialDialog,
) {
    let descriptor = RUNTIME_ENGINES
        .iter()
        .find(|descriptor| descriptor.engine == engine)
        .expect("catalogued engine");
    let title_text = engine_dialog_header(descriptor);
    let title = View::group(
        "runtime-engine-dialog-title-row",
        [
            View::new(
                "runtime-engine-dialog-icon",
                Widget::Icon {
                    icon: descriptor.engine.icon(),
                    size: 24.0,
                    color: descriptor.engine.accent(),
                },
            ),
            text(
                "runtime-engine-dialog-title",
                &title_text,
                20.0,
                ColorRole::OnSurface,
                true,
            ),
        ],
    )
    .with_layout(Layout {
        direction: Direction::Row,
        gap: 10.0,
        ..Layout::default()
    });
    // The dialog body is rebuilt by the caller with local installation data;
    // this keeps metrics independent of retained modal state.
    let body = engine_dialog_body(descriptor, installation, task, version_check);
    let content_height = estimate_body_height(&body, font, theme, content_width);
    let metrics = DialogChildMetrics {
        icon_height: None,
        title_height: 28.0,
        content_height,
        actions_height: 48.0,
    };
    let component = descriptor.runtime_component_id.and_then(component);
    let project_target_supported = component
        .is_none_or(|item| target_support_message(item).is_none() && item.blocker.is_none());
    let mut actions = Vec::new();
    if component.is_some_and(|item| {
        item.repository.starts_with("Gamelauncher-engine-") && project_target_supported
    }) {
        actions.push(action_button(
            &format!("engine-check-update-{}", engine.wire_name()),
            "检查更新",
            ButtonStyle::Text,
            false,
            font,
            theme,
        ));
    }
    if component.is_some_and(|item| item.supports_platform(client_target().0)) {
        actions.push(action_button(
            &format!("runtime-engine-import-{}", engine.wire_name()),
            "导入本地运行时",
            ButtonStyle::Text,
            task.is_some_and(|task| task.phase.active()),
            font,
            theme,
        ));
    }
    let active = task.is_some_and(|task| task.phase.active());
    let failed =
        task.is_some_and(|task| matches!(task.phase, TaskPhase::Failed | TaskPhase::Cancelled));
    let update_available = version_check
        .and_then(|check| check.status.as_ref())
        .is_some_and(VersionStatus::update_available);
    if component.is_some_and(|item| project_target_supported && item.default_downloadable)
        && (task.is_none()
            || (task.is_some_and(|task| task.phase == TaskPhase::Installed) && update_available))
    {
        actions.push(action_button(
            &format!("runtime-engine-detail-download-{}", engine.wire_name()),
            if update_available {
                "更新并导入"
            } else {
                "下载并导入"
            },
            ButtonStyle::Filled,
            false,
            font,
            theme,
        ));
    } else if component.is_some() && failed {
        actions.push(action_button(
            &format!("runtime-engine-detail-retry-{}", engine.wire_name()),
            "重试",
            ButtonStyle::Filled,
            false,
            font,
            theme,
        ));
    } else if component.is_some() && active {
        actions.push(action_button(
            &format!("runtime-engine-detail-cancel-{}", engine.wire_name()),
            "取消任务",
            ButtonStyle::Text,
            false,
            font,
            theme,
        ));
    }
    actions.push(action_button(
        DIALOG_CLOSE,
        "关闭",
        ButtonStyle::Text,
        false,
        font,
        theme,
    ));
    let dialog = AppMaterialDialog {
        semantic_title: title_text,
        ..AppMaterialDialog::default()
    };
    (ENGINE_DIALOG, title, body, metrics, actions, dialog)
}

fn build_delete_dialog(
    descriptor: &RuntimeComponentDescriptor,
    content_width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> (
    &'static str,
    View,
    View,
    DialogChildMetrics,
    Vec<AppDialogAction>,
    AppMaterialDialog,
) {
    let title_text = format!("删除 {}？", descriptor.display_name);
    // The Flutter downloader accepts payloads by declared size and container
    // structure rather than a stored digest. Keep the native copy truthful.
    let body_text = "只删除该固定版本的本地套件；之后仍可重新下载安装。";
    let title = text(
        "runtime-delete-title",
        &title_text,
        20.0,
        ColorRole::OnSurface,
        true,
    );
    let body = text(
        "runtime-delete-body",
        body_text,
        14.0,
        ColorRole::OnSurfaceVariant,
        false,
    );
    let metrics = DialogChildMetrics {
        icon_height: None,
        title_height: measure_text_height(
            font,
            theme,
            &title_text,
            20.0,
            content_width,
            600.0,
            1.4,
        ),
        content_height: measure_text_height(
            font,
            theme,
            body_text,
            14.0,
            content_width,
            400.0,
            20.0 / 14.0,
        ),
        actions_height: 48.0,
    };
    let actions = vec![
        action_button(DELETE_CANCEL, "取消", ButtonStyle::Text, false, font, theme),
        action_button(
            DELETE_CONFIRM,
            "删除",
            ButtonStyle::Filled,
            false,
            font,
            theme,
        ),
    ];
    let dialog = AppMaterialDialog {
        semantic_title: title_text,
        ..AppMaterialDialog::default()
    };
    (DELETE_DIALOG, title, body, metrics, actions, dialog)
}

fn estimate_body_height(
    body: &View,
    font: &mut CpuRenderer,
    theme: &Theme,
    content_width: f32,
) -> f64 {
    let mut height = 0.0;
    for child in &body.children {
        for line in &child.children {
            if let Widget::Text { text, size, .. } = &line.widget {
                let weight = line
                    .text_format
                    .map(|format| format.weight)
                    .unwrap_or(400.0);
                height += measure_text_height(
                    font,
                    theme,
                    text,
                    *size,
                    content_width,
                    weight,
                    20.0 / 14.0,
                );
            } else {
                height += 20.0;
            }
        }
        height += 15.0;
    }
    height
}

fn action_button(
    key: &str,
    label: &str,
    style: ButtonStyle,
    disabled: bool,
    font: &mut CpuRenderer,
    theme: &Theme,
) -> AppDialogAction {
    let label_width = measure_styled(
        font,
        theme,
        label,
        14.0,
        None,
        Some(TextFormat {
            weight: 500.0,
            line_height: Some(20.0 / 14.0),
            platform_even_leading: true,
            ..TextFormat::default()
        }),
    )
    .width;
    let width = (label_width + 24.0).max(64.0);
    AppDialogAction {
        view: AppExpressiveButton::new(label, style)
            .size(AppButtonSize::Small)
            .disabled(disabled)
            .width(width)
            .view(key),
        width,
    }
}

fn measure_text_height(
    font: &mut CpuRenderer,
    theme: &Theme,
    text: &str,
    size: f32,
    width: f32,
    weight: f32,
    line_height: f32,
) -> f64 {
    f64::from(
        measure_styled(
            font,
            theme,
            text,
            size,
            Some(width),
            Some(TextFormat {
                weight,
                line_height: Some(line_height),
                platform_even_leading: true,
                ..TextFormat::default()
            }),
        )
        .height,
    )
}

fn format_bytes(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    const KIB: f64 = 1024.0;
    if bytes as f64 >= MIB {
        format!("{:.1} MB", bytes as f64 / MIB)
    } else if bytes as f64 >= KIB {
        format!("{:.1} KB", bytes as f64 / KIB)
    } else {
        format!("{bytes} B")
    }
}

fn component_for_engine(engine_id: &str) -> Option<&'static str> {
    RUNTIME_ENGINES
        .iter()
        .find(|descriptor| descriptor.engine.wire_name() == engine_id)
        .and_then(|descriptor| descriptor.runtime_component_id)
}

fn outcome(changed: bool) -> RuntimeComponentsOutcome {
    if changed {
        RuntimeComponentsOutcome::Changed
    } else {
        RuntimeComponentsOutcome::Unchanged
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

fn spacer(key: &str, width: f32, height: f32) -> View {
    View::group(key, [])
        .with_layout(Layout {
            width: (width > 0.0).then_some(width),
            height: (height > 0.0).then_some(height),
            ..Layout::default()
        })
        .with_semantics_excluded()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustui::{
        core::{Size, UiTree},
        material::{Density, ThemeConfig},
    };
    use std::{
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    fn isolated_root() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "gamelauncher-runtime-components-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).expect("root");
        root
    }

    #[test]
    fn page_matches_source_sections_and_engine_card_keys() {
        let mut ui = RuntimeComponentsUi::new_with_root(isolated_root());
        let theme = Theme::new(ThemeConfig {
            density: Density::Standard,
            ..ThemeConfig::default()
        });
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let view = ui.view_page(1040.0, 760.0, &theme, &mut font, false);
        let mut tree = UiTree::default();
        tree.reconcile(View::group("test-root", [view])).unwrap();
        tree.layout(Size::new(1040.0, 760.0), |_, size, _| {
            Size::new(size, if size < 48.0 { 20.0 } else { 48.0 })
        })
        .unwrap();
        let snapshot = tree.snapshot(1);
        for key in [
            "settings.full.open",
            "settings.resource-search.open",
            "settings.engine-status.open",
            "runtime-source.project",
            "runtime-section.engines",
            "runtime-engine-card-kr2",
            "runtime-engine-card-windows",
        ] {
            assert!(
                snapshot.nodes.iter().any(|node| node.key == key),
                "missing {key}"
            );
        }
        assert!(
            !snapshot
                .nodes
                .iter()
                .any(|node| node.key == "runtime-component-rife")
        );
    }

    #[test]
    fn software_segment_shows_models_and_packaging_shells() {
        let mut ui = RuntimeComponentsUi::new_with_root(isolated_root());
        ui.section = RuntimeCatalogSection::Software;
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let view = ui.view_page(1040.0, 2400.0, &theme, &mut font, false);
        let mut tree = UiTree::default();
        tree.reconcile(View::group("test-root", [view])).unwrap();
        tree.layout(Size::new(1040.0, 2400.0), |_, size, _| {
            Size::new(size, 24.0)
        })
        .unwrap();
        let snapshot = tree.snapshot(1);
        for key in [
            "runtime-component-rife",
            "runtime-component-realesrgan",
            "runtime-component-krkr-android-shell",
            "runtime-verify-rife",
        ] {
            assert!(
                snapshot.nodes.iter().any(|node| node.key == key),
                "missing {key}"
            );
        }
    }

    #[test]
    fn official_source_uses_confirmation_modal_before_switching() {
        let mut ui = RuntimeComponentsUi::new_with_root(isolated_root());
        ui.handle_command(
            &Command::Click {
                key: "runtime-source.official".into(),
            },
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert!(ui.has_dialog());
        assert_eq!(ui.source, RuntimeComponentSource::Project);
        ui.handle_command(
            &Command::Click {
                key: OFFICIAL_CONFIRM.into(),
            },
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert_eq!(ui.source, RuntimeComponentSource::Official);
    }

    #[test]
    fn engine_card_click_opens_shared_material_dialog() {
        let mut ui = RuntimeComponentsUi::new_with_root(isolated_root());
        ui.handle_command(
            &Command::Click {
                key: "runtime-engine-card-kr2".into(),
            },
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert!(ui.has_dialog());
        assert!(matches!(
            ui.dialog.as_ref().map(|(_, kind)| kind),
            Some(DialogKind::EngineDetail(RuntimeEngineId::Kr2))
        ));
        ui.handle_command(
            &Command::Click {
                key: DIALOG_CLOSE.into(),
            },
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert!(!ui.has_dialog());
    }

    #[test]
    fn custom_source_rejects_a_missing_manifest_before_queueing() {
        let mut ui = RuntimeComponentsUi::new_with_root(isolated_root());
        ui.handle_command(
            &Command::Click {
                key: "runtime-source.custom".into(),
            },
            true,
            AppMaterialDialogMotion::Spatial,
        );
        ui.handle_command(
            &Command::Click {
                key: "runtime-download-rife".into(),
            },
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert_eq!(
            ui.input_error.as_deref(),
            Some("Manifest 地址必须是完整 HTTPS URL")
        );
        assert!(ui.tasks.is_empty());
        assert!(!ui.is_busy());
    }

    #[test]
    fn installed_model_delete_uses_confirmation_and_removes_fixed_version() {
        let root = isolated_root();
        let directory = root
            .join("components")
            .join("model")
            .join("rife")
            .join("20221029")
            .join("windows")
            .join("x64");
        std::fs::create_dir_all(&directory).expect("model dir");
        std::fs::write(directory.join("rife.exe"), b"MZ").expect("payload");
        std::fs::write(
            directory.join("installed-manifest.json"),
            br#"{"schemaVersion":2,"id":"rife","kind":"model","version":"20221029","platform":"windows","abi":"x64"}"#,
        )
        .expect("installed manifest");
        let mut ui = RuntimeComponentsUi::new_with_root(root);
        assert!(ui.installs.get("rife").is_some());
        ui.handle_command(
            &Command::Click {
                key: "runtime-delete-rife".into(),
            },
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert!(matches!(
            ui.dialog.as_ref().map(|(_, kind)| kind),
            Some(DialogKind::DeleteModel("rife"))
        ));
        ui.handle_command(
            &Command::Click {
                key: DELETE_CONFIRM.into(),
            },
            true,
            AppMaterialDialogMotion::Spatial,
        );
        assert!(ui.installs.get("rife").is_none());
        assert!(!directory.exists());
    }
}
