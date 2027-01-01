//! Flutter `CompatibilityLabPage` using the shared FlutterDesign master-detail
//! tiles, section cards, anchored dropdowns, switches and action controls.
//!
//! All stage, evidence and history mutations are delegated to
//! `compatibility_lab::CompatibilityLabService`. Windows launch dispatch uses
//! the same library launch path as the home page and never claims a first frame
//! was verified.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use rustui::{
    core::{
        ButtonStyle, ColorRole, Command, Direction, Layout, MaterialIcon, Size, Snapshot,
        TextFormat, View, Widget, model::TextOverflow,
    },
    flutterdesign::{
        controls::{
            AppAnchoredDropdown, AppDropdownItem, AppTextButtonIcon, DropdownOutput,
            DropdownUiContent, DropdownUiOptions,
        },
        settings::{
            AppMasterDetailPaneHeader, AppMasterDetailSelectionTile,
            AppMasterDetailSelectionTransition, AppPageHeader, AppSettingsSectionCard,
        },
        settings_tiles::{AppSettingsSwitchListTile, SettingsLabel},
        sidebar::AppSidebarMasterDetailLayout,
    },
    material::{AppExpressiveButton, Theme},
    render::{CpuRenderer, Rect, Size as DrawSize, TextStyle},
};

use crate::game_launcher_layout::{MaterialButton, MaterialIconButton};
use crate::{
    compatibility_lab::{
        CompatibilityLabAutomatedSignal, CompatibilityLabEngine, CompatibilityLabError,
        CompatibilityLabObservation, CompatibilityLabOutcome as RunOutcome, CompatibilityLabRun,
        CompatibilityLabRuntimeStatus, CompatibilityLabService, CompatibilityLabStage,
        CompatibilityLabStageId, CompatibilityLabStageStatus, LaunchOutcome, StartRunRequest,
        accepted_evidence_kinds, evidence_requirement_label, runtime_component_supported_on_host,
    },
    game_scanner::{ScannedStartFile, inspect_game_directory, inspect_start_file_candidates},
    runtime_component_manager::{InstallRequest, check_component_version, install_component},
    runtime_components::{LocalInstallIndex, RuntimeComponentSource, component},
    state::{AppState, GameEntry},
};

mod layout;

const PAGE_KEY: &str = "compatibility-lab";
const HEADER_KEY: &str = "compatibility-lab-header";
const ENGINE_DROPDOWN: &str = "compatibility-lab-engine-dropdown";
const START_FILE_DROPDOWN: &str = "compatibility-lab-start-file-dropdown";
const OBSERVATION_DROPDOWN: &str = "compatibility-lab-observation-kind";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompatibilityLabOutcome {
    Unchanged,
    Changed,
    Close,
    LaunchGame { path: String },
    AddGame,
    ScanGames,
}

struct LabDropdown {
    base: String,
    menu: AppAnchoredDropdown<String>,
    item_ids: Vec<String>,
    trigger: Rect,
    leading: Option<MaterialIcon>,
}

pub struct CompatibilityLabUi {
    service: CompatibilityLabService,
    support_root: PathBuf,
    runs: Vec<CompatibilityLabRun>,
    active_run: Option<CompatibilityLabRun>,
    reviewed_id: Option<String>,
    selected_game_path: Option<String>,
    engine: CompatibilityLabEngine,
    engine_manual: bool,
    candidates: Vec<ScannedStartFile>,
    start_file: String,
    start_file_manual: bool,
    manual_start_file: String,
    observation_stage: CompatibilityLabStageId,
    evidence_path: String,
    observation_detail: String,
    audio_heard: bool,
    runtime_status: Option<CompatibilityLabRuntimeStatus>,
    message: Option<String>,
    dropdowns: HashMap<String, LabDropdown>,
    viewport: Rect,
    sidebar: AppSidebarMasterDetailLayout,
}

impl CompatibilityLabUi {
    pub fn new(state: &AppState) -> Self {
        Self::with_service_and_root(
            CompatibilityLabService::new(),
            LocalInstallIndex::default_root(),
            state,
        )
    }

    pub fn with_service_and_root(
        service: CompatibilityLabService,
        support_root: PathBuf,
        state: &AppState,
    ) -> Self {
        let mut ui = Self {
            service,
            support_root,
            runs: Vec::new(),
            active_run: None,
            reviewed_id: None,
            selected_game_path: None,
            engine: CompatibilityLabEngine::Windows,
            engine_manual: false,
            candidates: Vec::new(),
            start_file: String::new(),
            start_file_manual: false,
            manual_start_file: String::new(),
            observation_stage: CompatibilityLabStageId::FirstFrame,
            evidence_path: String::new(),
            observation_detail: String::new(),
            audio_heard: false,
            runtime_status: None,
            message: None,
            dropdowns: HashMap::new(),
            viewport: Rect::new(0.0, 0.0, 1280.0, 820.0),
            sidebar: layout::layout_state(),
        };
        ui.reload_runs();
        if !state.games.is_empty() {
            ui.prepare_game(state.games[0].clone(), state);
        }
        ui
    }

    fn reload_runs(&mut self) {
        match self.service.restore_runs() {
            Ok(runs) => self.runs = runs,
            Err(error) => self.message = Some(format!("读取历史运行失败：{error}")),
        }
    }

    fn current_run(&self) -> Option<&CompatibilityLabRun> {
        if let Some(id) = self.reviewed_id.as_deref() {
            return self.runs.iter().find(|run| run.id == id);
        }
        self.active_run.as_ref()
    }

    fn reviewing_history(&self) -> bool {
        self.reviewed_id
            .as_deref()
            .is_some_and(|id| self.active_run.as_ref().is_none_or(|run| run.id != id))
    }

    fn set_active_run(&mut self, run: CompatibilityLabRun) {
        self.active_run = Some(run);
        self.reviewed_id = None;
        self.reload_runs();
    }

    fn selected_game<'a>(&self, state: &'a AppState) -> Option<&'a GameEntry> {
        self.selected_game_path
            .as_deref()
            .and_then(|path| state.games.iter().find(|game| game.path == path))
    }

    fn prepare_game(&mut self, game: GameEntry, state: &AppState) {
        self.selected_game_path = Some(game.path.clone());
        self.candidates.clear();
        self.runtime_status = None;
        self.reviewed_id = None;
        self.engine_manual = false;
        self.start_file_manual = false;
        let path = Path::new(&game.path);
        let scanned = if path.is_dir() {
            inspect_game_directory(path)
        } else {
            None
        };
        if let Some(scanned) = &scanned {
            self.candidates = inspect_start_file_candidates(path);
        }
        self.engine = engine_from_hint(game.engine.as_deref())
            .or_else(|| {
                scanned
                    .as_ref()
                    .and_then(|entry| CompatibilityLabEngine::from_id(&entry.engine_id))
            })
            .unwrap_or(CompatibilityLabEngine::Windows);
        let suggested = game
            .launch_target
            .clone()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| {
                scanned
                    .as_ref()
                    .and_then(|entry| entry.launch_target.clone())
            })
            .or_else(|| {
                self.candidates
                    .first()
                    .map(|item| item.relative_path.clone())
            })
            .unwrap_or_else(|| {
                if path.is_file() {
                    path.file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default()
                } else {
                    String::new()
                }
            });
        self.start_file = suggested.clone();
        self.manual_start_file = suggested;
        self.start_new_run(state);
    }

    fn start_new_run(&mut self, state: &AppState) {
        let Some(game) = self.selected_game(state).cloned() else {
            self.active_run = None;
            return;
        };
        let mut request = StartRunRequest::new(
            game.path.clone(),
            game.display_title_lab(),
            self.engine,
            self.start_file.clone(),
            "windows",
            if cfg!(target_arch = "aarch64") {
                "arm64"
            } else {
                "x64"
            },
        );
        request.engine_manual = self.engine_manual;
        request.start_file_manual = self.start_file_manual;
        request.runtime_version = self
            .runtime_status
            .as_ref()
            .and_then(|status| status.installed_version.clone());
        match self.service.start_run(&request) {
            Ok(run) => {
                self.active_run = Some(run);
                self.reviewed_id = None;
                self.reload_runs();
            }
            Err(error) => {
                self.message = Some(format!("无法开始兼容性运行：{error}"));
            }
        }
    }

    fn apply_selection(
        &mut self,
        engine: Option<CompatibilityLabEngine>,
        start_file: Option<String>,
        engine_manual: bool,
        start_file_manual: bool,
        state: &AppState,
    ) {
        if let Some(next) = engine {
            if next != self.engine {
                self.engine = next;
                self.runtime_status = None;
            }
            self.engine_manual = engine_manual;
        }
        if let Some(next) = start_file {
            self.start_file = next.clone();
            self.manual_start_file = next;
            self.start_file_manual = start_file_manual;
        }
        let run = self.current_run().cloned();
        if run.is_none()
            || self.reviewing_history()
            || run.as_ref().is_some_and(|run| run.dispatch_count > 0)
        {
            self.start_new_run(state);
            return;
        }
        let Some(run) = run else {
            return;
        };
        match self.service.select_engine_and_start_file(
            &run,
            self.engine,
            &self.start_file,
            self.engine_manual,
            self.start_file_manual,
        ) {
            Ok(updated) => self.set_active_run(updated),
            Err(error) => self.message = Some(error.to_string()),
        }
    }

    fn dispatch_dropdowns(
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
        state: &mut AppState,
        reduce_motion: bool,
    ) -> CompatibilityLabOutcome {
        if let Some((id, value)) = self.dispatch_dropdowns(command, reduce_motion) {
            if !value.is_empty() {
                match id.as_str() {
                    ENGINE_DROPDOWN => {
                        if let Some(engine) = CompatibilityLabEngine::from_id(&value) {
                            self.apply_selection(Some(engine), None, true, false, state);
                        }
                    }
                    START_FILE_DROPDOWN => {
                        self.apply_selection(None, Some(value), false, true, state);
                    }
                    OBSERVATION_DROPDOWN => {
                        if let Some(stage) = normalise_manual_stage(&value) {
                            self.observation_stage = stage;
                            self.audio_heard = false;
                        }
                    }
                    _ => {}
                }
            }
            return CompatibilityLabOutcome::Changed;
        }
        if self.handle_sidebar(command, reduce_motion) {
            return CompatibilityLabOutcome::Changed;
        }
        if matches!(command, Command::Back)
            || matches!(command, Command::Click { key } if key == "compatibility-lab-header.back" || key == "compatibility-lab-back")
        {
            return CompatibilityLabOutcome::Close;
        }
        match command {
            Command::ChangeBool { key, value } if key == "compatibility-lab-audio-heard.switch" => {
                self.audio_heard = *value;
                CompatibilityLabOutcome::Changed
            }
            Command::ChangeText { key, value } => match key.as_str() {
                "compatibility-lab-manual-start-file" => {
                    self.manual_start_file = value.clone();
                    CompatibilityLabOutcome::Changed
                }
                "compatibility-lab-evidence-path" => {
                    self.evidence_path = value.clone();
                    CompatibilityLabOutcome::Changed
                }
                "compatibility-lab-observation-detail" => {
                    self.observation_detail = value.clone();
                    CompatibilityLabOutcome::Changed
                }
                _ => CompatibilityLabOutcome::Unchanged,
            },
            Command::Click { key } => self.handle_click(key, state),
            _ => CompatibilityLabOutcome::Unchanged,
        }
    }

    fn handle_click(&mut self, key: &str, state: &mut AppState) -> CompatibilityLabOutcome {
        if let Some(path) = key.strip_prefix("compatibility-lab-game-") {
            if let Some(game) = state.games.iter().find(|game| game.path == path).cloned() {
                self.prepare_game(game, state);
                return CompatibilityLabOutcome::Changed;
            }
        }
        if let Some(id) = key.strip_prefix("compatibility-lab-history-") {
            let active_id = self.active_run.as_ref().map(|run| run.id.as_str());
            if self.reviewed_id.as_deref() == Some(id) || active_id == Some(id) {
                self.reviewed_id = None;
            } else if self.runs.iter().any(|run| run.id == id) {
                self.reviewed_id = Some(id.to_owned());
            }
            return CompatibilityLabOutcome::Changed;
        }
        match key {
            "compatibility-lab-resume-current" | "compatibility-lab-resume-current.open" => {
                self.reviewed_id = None;
                CompatibilityLabOutcome::Changed
            }
            "compatibility-lab-manual-start-file-apply" => {
                self.apply_selection(
                    None,
                    Some(self.manual_start_file.clone()),
                    false,
                    true,
                    state,
                );
                CompatibilityLabOutcome::Changed
            }
            "compatibility-lab-check-runtime" => {
                self.check_runtime();
                CompatibilityLabOutcome::Changed
            }
            "compatibility-lab-install-runtime" => {
                self.install_or_update_runtime();
                CompatibilityLabOutcome::Changed
            }
            "compatibility-lab-launch" => {
                if let Some(run) = self.current_run().cloned()
                    && !self.reviewing_history()
                {
                    CompatibilityLabOutcome::LaunchGame {
                        path: run.game_path,
                    }
                } else {
                    CompatibilityLabOutcome::Unchanged
                }
            }
            "compatibility-lab-record-pass" => {
                self.record_observation(CompatibilityLabStageStatus::Satisfied);
                CompatibilityLabOutcome::Changed
            }
            "compatibility-lab-record-fail" => {
                self.record_observation(CompatibilityLabStageStatus::Failed);
                CompatibilityLabOutcome::Changed
            }
            "compatibility-lab-export" | "compatibility-lab-export-section-button" => {
                self.export();
                CompatibilityLabOutcome::Changed
            }
            "compatibility-lab-refresh" => {
                self.reload_runs();
                CompatibilityLabOutcome::Changed
            }
            "compatibility-lab-add-game" => CompatibilityLabOutcome::AddGame,
            "compatibility-lab-scan-games" => CompatibilityLabOutcome::ScanGames,
            _ => CompatibilityLabOutcome::Unchanged,
        }
    }

    fn check_runtime(&mut self) {
        let Some(run) = self.current_run().cloned() else {
            return;
        };
        if self.reviewing_history() {
            return;
        }
        let Some(component_id) = run.runtime_component_id.clone() else {
            let reason = format!(
                "{} 使用应用内置运行链，没有可下载的远程运行组件",
                run.engine_label
            );
            match self.service.mark_runtime_not_required(&run, &reason) {
                Ok(updated) => {
                    self.set_active_run(updated);
                    self.message =
                        Some("当前引擎使用内置运行链，运行组件阶段标记为无需执行".into());
                }
                Err(error) => self.message = Some(error.to_string()),
            }
            return;
        };
        let Some(descriptor) = component(&component_id) else {
            self.message = Some(format!("未知运行组件：{component_id}"));
            return;
        };
        let display_name = descriptor.display_name.to_owned();
        let supported = runtime_component_supported_on_host(&component_id, &run.platform);
        if !supported {
            let platforms = descriptor
                .supported_platforms
                .iter()
                .map(|platform| platform.wire_name())
                .collect::<Vec<_>>()
                .join("/");
            let reason = format!(
                "运行组件 {component_id} 声明支持 {platforms}，不适用于 {}/{}",
                run.platform, run.abi
            );
            match self.service.mark_runtime_not_required(&run, &reason) {
                Ok(updated) => {
                    self.runtime_status = Some(CompatibilityLabRuntimeStatus {
                        component_id: component_id.clone(),
                        display_name,
                        supported_on_host: false,
                        repository_version: None,
                        installed_version: None,
                        manifest_uri: None,
                        detail: reason.clone(),
                    });
                    self.set_active_run(updated);
                    self.message = Some(reason);
                }
                Err(error) => self.message = Some(error.to_string()),
            }
            return;
        }
        if let Some(blocker) = descriptor.blocker {
            let detail = format!("运行组件检查失败：{blocker}");
            match self.service.record_runtime_signal(
                &run,
                CompatibilityLabAutomatedSignal::RuntimeChecked,
                CompatibilityLabStageStatus::Failed,
                &detail,
            ) {
                Ok(updated) => self.set_active_run(updated),
                Err(error) => self.message = Some(error.to_string()),
            }
            self.message = Some(detail);
            return;
        }
        match check_component_version(&self.support_root, &component_id) {
            Ok(version) => {
                let detail = format!(
                    "远端 {}；本地 {}；来源 本地组件目录",
                    version.repository_version,
                    version.installed_version.as_deref().unwrap_or("未安装")
                );
                let mut working = run.clone();
                working.runtime_component_id = Some(component_id.clone());
                working.runtime_version = version
                    .installed_version
                    .clone()
                    .unwrap_or_else(|| "unknown".into());
                working.remote_runtime_version = Some(version.repository_version.clone());
                match self.service.record_runtime_signal(
                    &working,
                    CompatibilityLabAutomatedSignal::RuntimeChecked,
                    CompatibilityLabStageStatus::Satisfied,
                    &detail,
                ) {
                    Ok(updated) => {
                        self.runtime_status = Some(CompatibilityLabRuntimeStatus {
                            component_id,
                            display_name,
                            supported_on_host: true,
                            repository_version: Some(version.repository_version),
                            installed_version: version.installed_version,
                            manifest_uri: None,
                            detail: detail.clone(),
                        });
                        self.set_active_run(updated);
                        self.message = Some(detail);
                    }
                    Err(error) => self.message = Some(error.to_string()),
                }
            }
            Err(error) => {
                let detail = format!("运行组件检查失败：{error}");
                match self.service.record_runtime_signal(
                    &run,
                    CompatibilityLabAutomatedSignal::RuntimeChecked,
                    CompatibilityLabStageStatus::Failed,
                    &detail,
                ) {
                    Ok(updated) => self.set_active_run(updated),
                    Err(error) => self.message = Some(error.to_string()),
                }
                self.message = Some(detail);
            }
        }
    }

    fn install_or_update_runtime(&mut self) {
        let Some(run) = self.current_run().cloned() else {
            return;
        };
        if self.reviewing_history() {
            return;
        }
        let Some(component_id) = run.runtime_component_id.clone() else {
            self.message = Some("当前引擎使用内置运行时，没有可下载的运行组件".into());
            return;
        };
        let Some(descriptor) = component(&component_id) else {
            self.message = Some(format!("未知运行组件：{component_id}"));
            return;
        };
        let display_name = descriptor.display_name.to_owned();
        let supported = runtime_component_supported_on_host(&component_id, &run.platform);
        if !supported {
            let reason = format!(
                "运行组件 {component_id} 不适用于 {}/{}，本平台使用内置运行链",
                run.platform, run.abi
            );
            let mut working = run.clone();
            set_stage_local(
                &mut working,
                CompatibilityLabStageId::RuntimeUpdate,
                CompatibilityLabStageStatus::NotRequired,
                &reason,
            );
            match self.service.record_runtime_signal(
                &working,
                CompatibilityLabAutomatedSignal::RuntimeInstalled,
                CompatibilityLabStageStatus::NotRequired,
                &reason,
            ) {
                Ok(updated) => self.set_active_run(updated),
                Err(error) => self.message = Some(error.to_string()),
            }
            self.runtime_status = Some(CompatibilityLabRuntimeStatus {
                component_id,
                display_name,
                supported_on_host: false,
                repository_version: run.remote_runtime_version.clone(),
                installed_version: None,
                manifest_uri: None,
                detail: reason.clone(),
            });
            self.message = Some(reason);
            return;
        }
        let installed_version =
            (run.runtime_version != "unknown").then(|| run.runtime_version.clone());
        let remote_version = run.remote_runtime_version.clone();
        let needs_update = installed_version.is_some()
            && remote_version.is_some()
            && installed_version != remote_version;
        let request = InstallRequest {
            component_id: component_id.clone(),
            source: RuntimeComponentSource::Project,
            manifest_url: None,
            force_reinstall: needs_update,
        };
        match install_component(
            &self.support_root,
            &request,
            &AtomicBool::new(false),
            |_| {},
        ) {
            Ok(outcome) => {
                let detail = format!(
                    "运行组件 {} 已就绪：{}",
                    outcome.version,
                    outcome.directory.display()
                );
                let mut working = run.clone();
                working.runtime_version = outcome.version.clone();
                let updated = if needs_update {
                    match self.service.record_runtime_signal(
                        &working,
                        CompatibilityLabAutomatedSignal::RuntimeInstalled,
                        CompatibilityLabStageStatus::Satisfied,
                        &detail,
                    ) {
                        Ok(updated) => updated,
                        Err(error) => {
                            self.message = Some(error.to_string());
                            return;
                        }
                    }
                } else {
                    let reason = if installed_version.is_none() {
                        format!("运行组件 {} 已安装；没有旧版本可更新", outcome.version)
                    } else {
                        format!("运行组件 {} 已是当前版本，无需更新", outcome.version)
                    };
                    set_stage_local(
                        &mut working,
                        CompatibilityLabStageId::RuntimeUpdate,
                        CompatibilityLabStageStatus::NotRequired,
                        &reason,
                    );
                    match self.service.record_runtime_signal(
                        &working,
                        CompatibilityLabAutomatedSignal::RuntimeInstalled,
                        CompatibilityLabStageStatus::Satisfied,
                        &detail,
                    ) {
                        Ok(updated) => updated,
                        Err(error) => {
                            self.message = Some(error.to_string());
                            return;
                        }
                    }
                };
                let final_run = if needs_update {
                    let update_detail = format!(
                        "已更新到 {}（原 {}）",
                        outcome.version,
                        installed_version.as_deref().unwrap_or("未安装")
                    );
                    match self.service.record_runtime_signal(
                        &updated,
                        CompatibilityLabAutomatedSignal::RuntimeUpdated,
                        CompatibilityLabStageStatus::Satisfied,
                        &update_detail,
                    ) {
                        Ok(updated) => updated,
                        Err(error) => {
                            self.message = Some(error.to_string());
                            return;
                        }
                    }
                } else {
                    updated
                };
                self.runtime_status = Some(CompatibilityLabRuntimeStatus {
                    component_id,
                    display_name,
                    supported_on_host: true,
                    repository_version: Some(outcome.version.clone()),
                    installed_version: Some(outcome.version),
                    manifest_uri: None,
                    detail: detail.clone(),
                });
                self.set_active_run(final_run);
                self.message = Some(detail);
            }
            Err(error) => {
                let detail = format!("运行组件安装/更新失败：{error}");
                match self.service.record_runtime_signal(
                    &run,
                    CompatibilityLabAutomatedSignal::RuntimeInstalled,
                    CompatibilityLabStageStatus::Failed,
                    &detail,
                ) {
                    Ok(updated) => self.set_active_run(updated),
                    Err(error) => self.message = Some(error.to_string()),
                }
                self.message = Some(detail);
            }
        }
    }

    pub fn record_launch_dispatch(&mut self, game_path: &str, start_error: Option<String>) -> bool {
        let Some(run) = self.current_run().cloned() else {
            return false;
        };
        if self.reviewing_history() || run.game_path != game_path {
            return false;
        }
        let result = self.service.dispatch_launch(&run, || match start_error {
            Some(error) => Err(error),
            None => Ok(LaunchOutcome::unknown(
                "桌面启动会话已创建；启动页验证窗口与绘制样本，兼容性人工观察仍需记录",
            )),
        });
        match result {
            Ok(updated) => {
                self.set_active_run(updated);
                self.message =
                    Some("生产启动会话已派发。派发成功不是首帧证据；请继续记录人工观察。".into());
                true
            }
            Err(error) => {
                self.reload_runs();
                if let Some(updated) = self.runs.iter().find(|entry| entry.id == run.id).cloned() {
                    self.active_run = Some(updated);
                }
                self.message = Some(error.to_string());
                true
            }
        }
    }

    fn record_observation(&mut self, status: CompatibilityLabStageStatus) {
        let Some(run) = self.current_run().cloned() else {
            return;
        };
        if self.reviewing_history() {
            return;
        }
        let stage = self.observation_stage;
        let evidence = Some(self.evidence_path.as_str());
        match self.service.record_manual_observation(
            &run,
            stage,
            status,
            &self.observation_detail,
            evidence,
            stage == CompatibilityLabStageId::Audio && self.audio_heard,
        ) {
            Ok(updated) => {
                self.evidence_path.clear();
                self.observation_detail.clear();
                self.audio_heard = false;
                self.set_active_run(updated);
                self.message = Some(format!(
                    "{} 已记录为{}",
                    stage.label(),
                    if status == CompatibilityLabStageStatus::Satisfied {
                        "通过"
                    } else {
                        "失败"
                    }
                ));
            }
            Err(error) => self.message = Some(error.to_string()),
        }
    }

    fn export(&mut self) {
        let Some(run) = self.current_run().cloned() else {
            return;
        };
        let was_reviewing = self.reviewing_history();
        match self.service.export_run(&run) {
            Ok(exported) => {
                let path = exported.evidence_path.clone().unwrap_or_default();
                self.reload_runs();
                if was_reviewing {
                    self.reviewed_id = Some(exported.id.clone());
                } else {
                    self.active_run = Some(exported);
                }
                self.message = Some(format!("证据已导出：{path}"));
            }
            Err(error) => {
                self.reload_runs();
                if !was_reviewing {
                    if let Some(updated) =
                        self.runs.iter().find(|entry| entry.id == run.id).cloned()
                    {
                        self.active_run = Some(updated);
                    }
                }
                self.message = Some(error.to_string());
            }
        }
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
        let current_run = self.current_run();
        let subtitle = match current_run {
            Some(run) => format!(
                "{} · {} · {}",
                run.game_title,
                run.engine_label,
                run.outcome().label()
            ),
            None => "选择游戏与引擎后走生产启动路径并记录真实证据".to_owned(),
        };
        let mut header = AppPageHeader::new("兼容性测试中心");
        header.subtitle = Some(subtitle);
        header.actions = vec![
            MaterialIconButton::new(
                "compatibility-lab-export",
                "导出审计证据",
                MaterialIcon::FileDownloadOutlined,
            )
            .disabled(current_run.is_none())
            .page_action(),
            MaterialIconButton::new(
                "compatibility-lab-refresh",
                "刷新历史运行",
                MaterialIcon::Refresh,
            )
            .page_action(),
        ];
        let header_height = layout::header_height(&header, width, theme, font);
        let mut header = header.view(
            HEADER_KEY,
            crate::game_launcher_layout::DESKTOP_LAYOUT,
            0.0,
            true,
        );
        layout::adapt_header(&mut header);
        let body = self.workspace(
            state,
            width,
            (height - header_height).max(0.0),
            theme,
            font,
            reduce_motion,
        );
        View::new(
            PAGE_KEY,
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
        .with_children([header, body])
    }

    fn sidebar_view(
        &mut self,
        state: &AppState,
        width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let sidebar_header = AppMasterDetailPaneHeader {
            title: "测试上下文".into(),
            subtitle: Some("游戏 · 引擎 · 启动入口 · 运行组件".into()),
            leading: None,
            actions: vec![
                MaterialIconButton::new(
                    "compatibility-lab-add-game",
                    "添加游戏",
                    MaterialIcon::AddCircleOutline,
                )
                .page_action(),
                MaterialIconButton::new(
                    "compatibility-lab-scan-games",
                    "扫描本地游戏",
                    MaterialIcon::ManageSearch,
                )
                .page_action(),
            ],
        };
        let mut sidebar_header = crate::game_launcher_layout::pane_header_view(
            &sidebar_header,
            "compatibility-lab-sidebar-header",
            0.0,
        );
        layout::adapt_header(&mut sidebar_header);
        let mut children = Vec::new();
        let inner = (width - 64.0).max(1.0);
        let mut game_rows = Vec::new();
        for game in &state.games {
            let selected = self.selected_game_path.as_deref() == Some(game.path.as_str());
            game_rows.push(
                AppMasterDetailSelectionTile::new(game.display_title_lab())
                    .subtitle(format!("{} · {}", game.engine_label(), game.path))
                    .view(
                        &format!("compatibility-lab-game-{}", game.path),
                        &AppMasterDetailSelectionTransition::new(selected, reduce_motion),
                        crate::game_launcher_layout::DESKTOP_LAYOUT,
                    ),
            );
        }
        if game_rows.is_empty() {
            game_rows.push(hint(
                "compatibility-lab-games-empty",
                "游戏库为空，请先添加或扫描本地游戏。",
            ));
        }
        children.push(layout::section(
            "compatibility-lab-games-section",
            "游戏库",
            &format!("共 {} 个条目", state.games.len()),
            game_rows,
        ));
        let engine_items: Vec<(String, String)> = CompatibilityLabEngine::ALL
            .into_iter()
            .map(|engine| {
                (
                    engine.id().to_owned(),
                    format!("{} · {}", engine.label(), engine.runtime_label()),
                )
            })
            .collect();
        let engine_dropdown = self.dropdown_view(
            ENGINE_DROPDOWN,
            engine_items,
            Some(self.engine.id()),
            "选择引擎",
            "选择引擎",
            Some(MaterialIcon::MemoryOutlined),
            self.selected_game_path.is_some(),
            inner,
            theme,
            font,
            reduce_motion,
        );
        let start_items: Vec<(String, String)> = self
            .candidates
            .iter()
            .map(|candidate| {
                (
                    candidate.relative_path.clone(),
                    format!(
                        "{} · {} · {}",
                        candidate.relative_path, candidate.kind, candidate.score
                    ),
                )
            })
            .collect();
        let start_placeholder = if self.start_file.is_empty() {
            "尚未确定启动入口".to_owned()
        } else {
            self.start_file.clone()
        };
        let start_current = self
            .candidates
            .iter()
            .any(|candidate| candidate.relative_path == self.start_file)
            .then(|| self.start_file.clone());
        let start_dropdown = self.dropdown_view(
            START_FILE_DROPDOWN,
            start_items,
            start_current.as_deref(),
            "选择启动文件",
            &start_placeholder,
            Some(MaterialIcon::PlayCircleOutline),
            self.selected_game_path.is_some() && !self.candidates.is_empty(),
            inner,
            theme,
            font,
            reduce_motion,
        );
        let manual_start_file = self.manual_start_file.clone();
        let field_key = "compatibility-lab-manual-start-file";
        let field_label = "手动启动入口（相对路径或文件）";
        let manual_input = if crate::game_launcher_layout::DESKTOP_LAYOUT {
            let mut field = crate::game_launcher_layout::text_field(
                field_key,
                field_label,
                &manual_start_file,
                "",
                None,
                inner,
                self.selected_game_path.is_some(),
            )
            .with_surface_color(theme.color(ColorRole::SurfaceContainerHighest).to_rgba8());
            field.layout.height = Some(32.0);
            field
        } else {
            input(field_key, field_label, &manual_start_file, inner)
                .disabled(self.selected_game_path.is_none())
        };
        let manual_apply = filled_action(
            "compatibility-lab-manual-start-file-apply",
            "应用手动入口",
            MaterialIcon::Check,
            true,
        );
        let run = self.current_run();
        let current_start = match run {
            Some(run) if !run.start_file.is_empty() => format!(
                "{}（{}）",
                run.start_file,
                if run.start_file_manual {
                    "手动"
                } else {
                    "自动"
                }
            ),
            _ => "未确定".into(),
        };
        let mut context_children = vec![
            engine_dropdown,
            crate::game_launcher_layout::vertical_spacer("compatibility-lab-engine-gap", 8.0),
            start_dropdown,
            crate::game_launcher_layout::vertical_spacer("compatibility-lab-file-gap", 8.0),
            manual_input,
            crate::game_launcher_layout::vertical_spacer("compatibility-lab-manual-gap", 8.0),
        ];
        if run.is_some() {
            context_children.push(manual_apply);
            context_children.push(key_value(
                "compatibility-lab-current-start",
                "当前启动入口",
                &current_start,
            ));
        }
        children.push(layout::section(
            "compatibility-lab-context-section",
            "引擎与启动入口",
            "可自动识别，也可手动指定",
            context_children,
        ));

        let mut runtime_children = vec![crate::game_launcher_layout::vertical_spacer(
            "compatibility-lab-runtime-top",
            4.0,
        )];
        if let Some(component_id) = self.engine.runtime_component_id() {
            if let Some(descriptor) = component(component_id) {
                let status = self
                    .runtime_status
                    .as_ref()
                    .filter(|status| status.component_id == component_id);
                let detail = status
                    .map(|status| status.detail.clone())
                    .unwrap_or_else(|| {
                        format!(
                            "远端未检查 · 支持 {}",
                            descriptor
                                .supported_platforms
                                .iter()
                                .map(|platform| platform.wire_name())
                                .collect::<Vec<_>>()
                                .join("/")
                        )
                    });
                runtime_children.push(
                    text(
                        &format!("compatibility-lab-runtime-{component_id}-name"),
                        descriptor.display_name,
                        if crate::game_launcher_layout::DESKTOP_LAYOUT {
                            13.0
                        } else {
                            14.0
                        },
                        ColorRole::OnSurface,
                        false,
                    )
                    .with_text_format(
                        if crate::game_launcher_layout::DESKTOP_LAYOUT {
                            layout::format(13.0, 18.0)
                        } else {
                            layout::format(14.0, 20.0)
                        },
                    ),
                );
                runtime_children.push(
                    text(
                        &format!("compatibility-lab-runtime-{component_id}-detail"),
                        &detail,
                        12.0,
                        ColorRole::OnSurfaceVariant,
                        false,
                    )
                    .with_text_format(layout::format(12.0, 16.0)),
                );
                if let Some(blocker) = descriptor.blocker {
                    runtime_children.push(text(
                        &format!("compatibility-lab-runtime-{component_id}-blocker"),
                        blocker,
                        12.0,
                        ColorRole::Error,
                        false,
                    ));
                }
            }
        } else {
            runtime_children.push(hint(
                "compatibility-lab-runtime-none",
                "当前引擎使用内置运行链，没有可下载的运行组件。",
            ));
        }
        let runtime_enabled = run.is_some() && !self.reviewing_history();
        let action_width = ((inner - 8.0) * 0.5).max(1.0);
        runtime_children.push(crate::game_launcher_layout::vertical_spacer(
            "compatibility-lab-runtime-gap",
            12.0,
        ));
        runtime_children.push(
            View::group(
                "compatibility-lab-runtime-actions",
                [
                    layout::runtime_action(
                        "compatibility-lab-check-runtime",
                        "检查",
                        ButtonStyle::Outlined,
                        MaterialIcon::FactCheckOutlined,
                        runtime_enabled,
                        action_width,
                        theme,
                        font,
                    ),
                    layout::runtime_action(
                        "compatibility-lab-install-runtime",
                        "安装/更新",
                        ButtonStyle::Filled,
                        MaterialIcon::DownloadOutlined,
                        runtime_enabled,
                        action_width,
                        theme,
                        font,
                    ),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                gap: 8.0,
                ..Layout::default()
            }),
        );
        children.push(layout::section(
            "compatibility-lab-runtime-section",
            "运行组件",
            "生产远程下载 / 导入 / 更新路径",
            runtime_children,
        ));

        let mut history_children = Vec::new();
        if self.runs.is_empty() {
            history_children.push(hint(
                "compatibility-lab-history-empty",
                "尚无已保存的兼容性运行记录。",
            ));
        } else {
            for entry in &self.runs {
                let selected = run.is_some_and(|run| run.id == entry.id);
                history_children.push(
                    AppMasterDetailSelectionTile::new(format!(
                        "{} · {}",
                        entry.game_title, entry.engine_label
                    ))
                    .subtitle(format!(
                        "{} · {}/{} · {} · 派发 {} 次",
                        entry.outcome().label(),
                        entry.platform,
                        entry.abi,
                        entry.runtime_version,
                        entry.dispatch_count
                    ))
                    .view(
                        &format!("compatibility-lab-history-{}", entry.id),
                        &AppMasterDetailSelectionTransition::new(selected, reduce_motion),
                        crate::game_launcher_layout::DESKTOP_LAYOUT,
                    ),
                );
            }
        }
        children.push(layout::section(
            "compatibility-lab-history-section",
            "历史运行",
            "持久保存，重启后恢复",
            history_children,
        ));
        let cards = View::group("compatibility-lab-sidebar-cards", children).with_layout(Layout {
            width: Some((width - 24.0).max(1.0)),
            gap: 12.0,
            stretch_children: true,
            ..Layout::default()
        });
        View::group(
            "compatibility-lab-sidebar",
            [
                sidebar_header,
                layout::scroll("compatibility-lab-sidebar-scroll", cards, 12.0),
            ],
        )
        .with_layout(Layout {
            stretch_children: true,
            ..Layout::default()
        })
    }

    fn detail_view(
        &mut self,
        run: CompatibilityLabRun,
        width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        let reviewing = self.reviewing_history();
        let mut children = Vec::new();
        if reviewing {
            let banner = View::new(
                "compatibility-lab-review-banner",
                Widget::Surface {
                    color: ColorRole::SurfaceContainerHigh,
                    radius: 12.0,
                },
            )
            .with_layout(Layout {
                direction: Direction::Row,
                gap: 8.0,
                padding: 10.0,
                ..Layout::default()
            })
            .with_children([
                View::new(
                    "compatibility-lab-review-icon",
                    Widget::Icon {
                        icon: MaterialIcon::History,
                        size: 24.0,
                        color: ColorRole::Primary,
                    },
                ),
                View::new(
                    "compatibility-lab-review-text",
                    Widget::Text {
                        text: "正在查看历史运行（只读）".into(),
                        size: 13.0,
                        color: ColorRole::OnSurface,
                        heading: false,
                    },
                )
                .with_layout(Layout {
                    grow: 1.0,
                    ..Layout::default()
                }),
                MaterialButton::new(
                    "compatibility-lab-resume-current",
                    "返回当前运行",
                    ButtonStyle::Text,
                )
                .view(),
            ]);
            children.push(banner);
        }
        let outcome = run.outcome();
        let outcome_role = match outcome {
            RunOutcome::Passed => ColorRole::Primary,
            RunOutcome::Failed => ColorRole::Error,
            RunOutcome::Incomplete => ColorRole::OnSurfaceVariant,
        };
        let summary = vec![
            View::group(
                "compatibility-lab-run-heading",
                [
                    text(
                        "compatibility-lab-run-game-title",
                        &run.game_title,
                        18.0,
                        ColorRole::OnSurface,
                        true,
                    ),
                    status_pill(
                        "compatibility-lab-run-status",
                        outcome.label(),
                        outcome_role,
                    ),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                gap: 8.0,
                ..Layout::default()
            }),
            key_value("compatibility-lab-run-id", "运行", &run.id),
            key_value("compatibility-lab-run-session", "会话", &run.session_id),
            key_value(
                "compatibility-lab-run-time",
                "时间",
                &run.started_at.to_string(),
            ),
            key_value(
                "compatibility-lab-run-platform",
                "平台 / ABI",
                &format!("{} / {}", run.platform, run.abi),
            ),
            key_value("compatibility-lab-run-engine", "引擎", &run.engine_label),
            key_value(
                "compatibility-lab-run-runtime",
                "运行组件",
                &format!(
                    "{} · 本地 {} · 远端 {}",
                    run.runtime_component_id.as_deref().unwrap_or("内置"),
                    run.runtime_version,
                    run.remote_runtime_version.as_deref().unwrap_or("未检查")
                ),
            ),
            key_value(
                "compatibility-lab-run-start-file",
                "启动入口",
                if run.start_file.is_empty() {
                    "未确定"
                } else {
                    &run.start_file
                },
            ),
            key_value(
                "compatibility-lab-run-dispatch-count",
                "派发次数",
                &run.dispatch_count.to_string(),
            ),
            text(
                "compatibility-lab-run-notice",
                "派发成功或进程创建不是首帧证据，也不构成通过；首帧、输入、音频、退出与第二次启动必须人工记录真实证据。",
                12.0,
                ColorRole::OnSurfaceVariant,
                false,
            ),
            filled_action(
                "compatibility-lab-launch",
                "通过生产路径启动游戏",
                MaterialIcon::PlayArrow,
                !reviewing,
            ),
        ];
        children.push(
            AppSettingsSectionCard::new(run.game_title.clone(), summary)
                .view("compatibility-lab-run-summary"),
        );

        let stage_rows: Vec<View> = run
            .stages
            .iter()
            .map(|stage| stage_row(stage, width - 40.0, theme))
            .collect();
        children.push(
            AppSettingsSectionCard::new("验收阶段", stage_rows).view("compatibility-lab-stages"),
        );

        let automated = run.automated_observations();
        let mut auto_rows = vec![hint(
            "compatibility-lab-automated-subtitle",
            "派发成功、进程创建、安装成功都不等于通过",
        )];
        if automated.is_empty() {
            auto_rows.push(hint("compatibility-lab-automated-empty", "尚无自动信号。"));
        } else {
            auto_rows.extend(
                automated
                    .iter()
                    .enumerate()
                    .map(|(index, observation)| observation_row(observation, index, theme)),
            );
        }
        children.push(
            AppSettingsSectionCard::new("自动信号（非人工证据）", auto_rows)
                .view("compatibility-lab-automated"),
        );

        let obs_items: Vec<(String, String)> = CompatibilityLabStageId::MANUAL_OBSERVATION_STAGES
            .into_iter()
            .map(|stage| (stage.as_str().to_owned(), stage.label().to_owned()))
            .collect();
        let obs_dropdown = self.dropdown_view(
            OBSERVATION_DROPDOWN,
            obs_items,
            Some(self.observation_stage.as_str()),
            "观察项",
            "观察项",
            Some(MaterialIcon::VisibilityOutlined),
            !reviewing,
            width - 40.0,
            theme,
            font,
            reduce_motion,
        );
        let evidence_path = self.evidence_path.clone();
        let observation_detail = self.observation_detail.clone();
        let mut manual_rows = vec![
            hint(
                "compatibility-lab-manual-subtitle",
                "必须提供可校验的真实截图、录屏或录音，并与本次派发会话对应",
            ),
            obs_dropdown,
            input(
                "compatibility-lab-evidence-path",
                "证据文件路径（截图 / 录屏 / 录音）",
                &evidence_path,
                width - 40.0,
            ),
            hint(
                "compatibility-lab-evidence-requirement",
                &format!(
                    "{}要求：{}",
                    self.observation_stage.label(),
                    evidence_requirement_label(self.observation_stage)
                ),
            ),
            AppSettingsSwitchTile::new("我确认确实听到声音", self.audio_heard)
                .enabled(self.observation_stage == CompatibilityLabStageId::Audio && !reviewing)
                .view("compatibility-lab-audio-heard"),
            input(
                "compatibility-lab-observation-detail",
                "观察说明（画面 / 输入 / 音频 / 退出）",
                &observation_detail,
                width - 40.0,
            ),
            View::group(
                "compatibility-lab-observation-actions",
                [
                    filled_action(
                        "compatibility-lab-record-pass",
                        "记录通过",
                        MaterialIcon::CheckCircleOutline,
                        !reviewing,
                    ),
                    outline_action(
                        "compatibility-lab-record-fail",
                        "记录失败",
                        MaterialIcon::CancelOutlined,
                        !reviewing,
                    ),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                gap: 8.0,
                ..Layout::default()
            }),
        ];
        let manual = run.manual_observations();
        if manual.is_empty() {
            manual_rows.push(hint("compatibility-lab-manual-empty", "尚无人工观察记录。"));
        } else {
            manual_rows.extend(manual.iter().map(|observation| {
                let title = format!(
                    "人工 · {} · {}",
                    observation
                        .stage_id
                        .map(CompatibilityLabStageId::label)
                        .unwrap_or("观察"),
                    observation.status.label()
                );
                observation_detail_view(observation, &title, theme)
            }));
        }
        children.push(
            AppSettingsSectionCard::new("人工真实观察", manual_rows)
                .view("compatibility-lab-manual"),
        );

        let mut export_rows = Vec::new();
        if let Some(path) = &run.evidence_path {
            export_rows.push(key_value("compatibility-lab-exported-path", "已导出", path));
        } else {
            export_rows.push(hint(
                "compatibility-lab-export-empty",
                "尚未导出。导出不会让未完成的运行变为通过。",
            ));
        }
        export_rows.push(filled_action(
            "compatibility-lab-export-section-button",
            "导出证据",
            MaterialIcon::FileDownloadOutlined,
            true,
        ));
        children.push(
            AppSettingsSectionCard::new("审计证据导出", export_rows)
                .view("compatibility-lab-export-section"),
        );

        View::group("compatibility-lab-run-content", children).with_layout(Layout {
            width: Some(width),
            gap: 12.0,
            ..Layout::default()
        })
    }

    fn dropdown_view(
        &mut self,
        base: &str,
        items: Vec<(String, String)>,
        current: Option<&str>,
        label: &str,
        placeholder: &str,
        leading: Option<MaterialIcon>,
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
            .or_insert_with(|| LabDropdown {
                base: base.to_owned(),
                menu: AppAnchoredDropdown::new(menu_items.clone()),
                item_ids: item_ids.clone(),
                trigger: Rect::new(0.0, 0.0, f64::from(width), 40.0),
                leading,
            });
        state.base = base.to_owned();
        state.leading = leading;
        state.item_ids = item_ids;
        state.menu.items = menu_items;
        state.menu.value = current.map(str::to_owned);
        state.menu.label = Some(label.to_owned());
        state.menu.placeholder = placeholder.to_owned();
        state.menu.enabled = enabled;
        let local = Rect::new(0.0, 0.0, f64::from(width), 40.0);
        let mut options = DropdownUiOptions::new(&state.base, local, viewport);
        options.reduced_motion = reduce_motion;
        options.item_ids = &state.item_ids;
        options.text_format = Some(dropdown_text_format());
        let mut measure = |label: &str, mut style: TextStyle| {
            style.size = theme.text_dp(style.size);
            let metrics = font.measure_styled_text(label, style);
            DrawSize::new(
                f64::from(metrics.width),
                f64::from(metrics.height),
            )
        };
        let content = DropdownUiContent {
            trigger_leading: state.leading.map(|icon| {
                View::new(
                    format!("{base}/trigger-leading"),
                    Widget::Icon {
                        icon,
                        size: 18.0,
                        color: if enabled {
                            ColorRole::OnSurfaceVariant
                        } else {
                            ColorRole::Disabled
                        },
                    },
                )
            }),
            ..DropdownUiContent::default()
        };
        let mut trigger = state
            .menu
            .trigger_view_styled(options, &content, &mut measure);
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
        let mut overlays = Vec::new();
        for state in self.dropdowns.values_mut() {
            if !state.menu.overlay_visible() {
                continue;
            }
            let mut options = DropdownUiOptions::new(&state.base, state.trigger, viewport);
            options.reduced_motion = reduce_motion;
            options.item_ids = &state.item_ids;
            options.text_format = Some(dropdown_text_format());
            let content = DropdownUiContent {
                trigger_leading: state.leading.map(|icon| {
                    View::new(
                        format!("{}/trigger-leading", state.base),
                        Widget::Icon {
                            icon,
                            size: 24.0,
                            color: ColorRole::OnSurfaceVariant,
                        },
                    )
                }),
                ..DropdownUiContent::default()
            };
            let mut measure = |label: &str, mut style: TextStyle| {
                style.size = theme.text_dp(style.size);
                let metrics = font.measure_styled_text(label, style);
                DrawSize::new(
                    f64::from(metrics.width.ceil() + 1.0),
                    f64::from(metrics.height),
                )
            };
            if let Some(overlay) = state
                .menu
                .overlay_view_styled(options, &content, &mut measure)
            {
                overlays.push(overlay);
            }
        }
        if overlays.is_empty() {
            return host;
        }
        let mut children = vec![host];
        children.extend(overlays);
        View::group("compatibility-lab-overlay-root", children).with_layout(Layout {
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
        let mut active = self.sidebar.is_animating();
        self.sidebar.set_reduce_motion(reduce_motion);
        self.sidebar.advance(elapsed);
        for state in self.dropdowns.values_mut() {
            let was_visible = state.menu.overlay_visible();
            state.menu.advance(elapsed.as_secs_f64(), reduce_motion);
            active |= was_visible || state.menu.overlay_visible();
        }
        active
    }

    pub fn is_animating(&self) -> bool {
        self.sidebar.is_animating()
            || self
                .dropdowns
                .values()
                .any(|state| state.menu.overlay_visible())
    }
}

impl CompatibilityLabEngine {
    const ALL: [Self; 13] = [
        Self::Kr2,
        Self::Artemis,
        Self::Tyrano,
        Self::Rpg,
        Self::RpgRgss,
        Self::Rmmz,
        Self::Vn,
        Self::WebOther,
        Self::Ons,
        Self::Renpy,
        Self::Godot,
        Self::Siglus,
        Self::Windows,
    ];

    fn runtime_label(self) -> &'static str {
        match self {
            Self::Windows | Self::RpgRgss | Self::Renpy | Self::Godot | Self::Siglus => {
                "Downloaded Wine compatibility runtime"
            }
            Self::Kr2 => "Downloaded KRKR runtime",
            Self::Artemis => "Artemis script adapter",
            Self::Tyrano => "Tyrano-style Web runtime",
            Self::Rpg => "Downloaded EasyRPG runtime",
            Self::Rmmz => "RPG Maker MV/MZ Web runtime",
            Self::Vn => "Visual Novel Web runtime",
            Self::WebOther => "Generic local Web runtime",
            Self::Ons => "Downloaded ONScripterYuri runtime",
        }
    }
}

trait GameEntryLabExt {
    fn display_title_lab(&self) -> String;
}

impl GameEntryLabExt for GameEntry {
    fn display_title_lab(&self) -> String {
        if self.title.trim().is_empty() {
            Path::new(&self.path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "未命名游戏".into())
        } else {
            self.title.clone()
        }
    }
}

fn engine_from_hint(hint: Option<&str>) -> Option<CompatibilityLabEngine> {
    let value = hint?.trim().to_ascii_lowercase();
    let mapped = match value.as_str() {
        "kr2" | "krkr" | "kirikiri" => "kr2",
        "artemis" => "artemis",
        "tyrano" => "tyrano",
        "rpg" | "rpgmaker" => "rpg",
        "rpgrgss" => "rpgRgss",
        "rmmz" => "rmmz",
        "vn" => "vn",
        "webother" | "web" => "webOther",
        "ons" | "onscripter" => "ons",
        "renpy" | "ren'py" => "renpy",
        "godot" => "godot",
        "siglus" => "siglus",
        "windows" | "wine" => "windows",
        _ => value.as_str(),
    };
    CompatibilityLabEngine::from_id(mapped)
}

fn normalise_manual_stage(value: &str) -> Option<CompatibilityLabStageId> {
    CompatibilityLabStageId::MANUAL_OBSERVATION_STAGES
        .into_iter()
        .find(|stage| stage.as_str() == value)
}

fn set_stage_local(
    run: &mut CompatibilityLabRun,
    id: CompatibilityLabStageId,
    status: CompatibilityLabStageStatus,
    detail: &str,
) {
    if let Some(stage) = run.stages.iter_mut().find(|stage| stage.id == id) {
        stage.status = status;
        stage.detail = detail.to_owned();
    }
}

fn stage_row(stage: &CompatibilityLabStage, width: f32, theme: &Theme) -> View {
    let _ = theme;
    let (icon, role) = match stage.status {
        CompatibilityLabStageStatus::Satisfied => (MaterialIcon::CheckCircle, ColorRole::Primary),
        CompatibilityLabStageStatus::Failed => (MaterialIcon::Error, ColorRole::Error),
        CompatibilityLabStageStatus::Running => (MaterialIcon::Autorenew, ColorRole::Tertiary),
        CompatibilityLabStageStatus::NotRequired => (
            MaterialIcon::RemoveCircleOutline,
            ColorRole::OnSurfaceVariant,
        ),
        CompatibilityLabStageStatus::Pending => {
            (MaterialIcon::RadioButtonUnchecked, ColorRole::Outline)
        }
    };
    let key = format!("compatibility-lab-stage-{}", stage.id.as_str());
    View::group(
        key.clone(),
        [
            View::new(
                format!("{key}-icon"),
                Widget::Icon {
                    icon,
                    size: 18.0,
                    color: role,
                },
            ),
            View::group(
                format!("{key}-labels"),
                [
                    View::group(
                        format!("{key}-heading"),
                        [
                            text(
                                &format!("{key}-title"),
                                stage.id.label(),
                                14.0,
                                ColorRole::OnSurface,
                                false,
                            ),
                            tag(
                                &format!("{key}-kind"),
                                if stage.id.requires_manual_observation() {
                                    "人工观察"
                                } else {
                                    "自动"
                                },
                            ),
                        ],
                    )
                    .with_layout(Layout {
                        direction: Direction::Row,
                        gap: 6.0,
                        ..Layout::default()
                    }),
                    text(
                        &format!("{key}-detail"),
                        &format!("{} · {}", stage.status.label(), stage.detail),
                        12.0,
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
        ],
    )
    .with_layout(Layout {
        direction: Direction::Row,
        gap: 8.0,
        width: Some(width),
        padding: 4.0,
        ..Layout::default()
    })
}

fn observation_row(observation: &CompatibilityLabObservation, index: usize, theme: &Theme) -> View {
    let title = if observation.is_manual() {
        format!(
            "人工 · {}",
            observation
                .stage_id
                .map(CompatibilityLabStageId::label)
                .unwrap_or("观察")
        )
    } else {
        format!(
            "自动 · {} {}",
            observation
                .signal
                .map(CompatibilityLabAutomatedSignal::as_str)
                .unwrap_or("signal"),
            if observation.stage_id.is_none() {
                "（不作为阶段证据）"
            } else {
                ""
            }
        )
    };
    let mut view = observation_detail_view(observation, &title, theme);
    view.key = format!("compatibility-lab-observation-{index}");
    view
}

fn observation_detail_view(
    observation: &CompatibilityLabObservation,
    title: &str,
    theme: &Theme,
) -> View {
    let _ = theme;
    let role = match observation.status {
        CompatibilityLabStageStatus::Satisfied => ColorRole::Primary,
        CompatibilityLabStageStatus::Failed => ColorRole::Error,
        _ => ColorRole::OnSurfaceVariant,
    };
    let key = format!(
        "compatibility-lab-observation-{}",
        observation.recorded_at.unix_timestamp_nanos()
    );
    let mut children = vec![
        View::group(
            format!("{key}-heading"),
            [
                text(
                    &format!("{key}-title"),
                    title,
                    14.0,
                    ColorRole::OnSurface,
                    false,
                ),
                status_pill(&format!("{key}-status"), observation.status.label(), role),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            gap: 8.0,
            ..Layout::default()
        }),
        text(
            &format!("{key}-detail"),
            &observation.detail,
            12.0,
            ColorRole::OnSurfaceVariant,
            false,
        ),
    ];
    if let Some(path) = &observation.evidence_path {
        children.push(text(
            &format!("{key}-evidence"),
            &format!(
                "证据：{} · {} B",
                path,
                observation.evidence_bytes.unwrap_or(0)
            ),
            12.0,
            ColorRole::Primary,
            false,
        ));
    }
    if observation.audio_heard {
        children.push(text(
            &format!("{key}-audio"),
            "人工确认：确实听到声音",
            12.0,
            ColorRole::Primary,
            false,
        ));
    }
    children.push(text(
        &format!("{key}-meta"),
        &format!(
            "{} · {}/{} · runtime {}",
            observation.recorded_at,
            observation.platform,
            observation.abi,
            observation.runtime_version
        ),
        11.0,
        ColorRole::OnSurfaceVariant,
        false,
    ));
    View::group(key, children).with_layout(Layout {
        gap: 4.0,
        padding: 4.0,
        ..Layout::default()
    })
}

struct AppSettingsSwitchTile {
    title: String,
    checked: bool,
    enabled: bool,
}

impl AppSettingsSwitchTile {
    fn new(title: impl Into<String>, checked: bool) -> Self {
        Self {
            title: title.into(),
            checked,
            enabled: true,
        }
    }

    fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    fn view(self, key: &str) -> View {
        AppSettingsSwitchListTile::new(
            SettingsLabel::new(self.title).disabled(!self.enabled),
            self.checked,
        )
        .view(key)
        .disabled(!self.enabled)
    }
}

fn key_value(key: &str, label: &str, value: &str) -> View {
    View::group(
        key,
        [
            text(
                &format!("{key}-label"),
                label,
                12.0,
                ColorRole::OnSurfaceVariant,
                false,
            ),
            text(
                &format!("{key}-value"),
                value,
                13.0,
                ColorRole::OnSurface,
                false,
            ),
        ],
    )
    .with_layout(Layout {
        direction: Direction::Row,
        gap: 8.0,
        min_height: 24.0,
        ..Layout::default()
    })
}

fn status_pill(key: &str, label: &str, role: ColorRole) -> View {
    View::new(
        key,
        Widget::Surface {
            color: ColorRole::SurfaceContainerHighest,
            radius: 999.0,
        },
    )
    .with_layout(Layout {
        padding: 6.0,
        ..Layout::default()
    })
    .with_children([text(&format!("{key}-label"), label, 12.0, role, false)])
}

fn tag(key: &str, label: &str) -> View {
    View::new(
        key,
        Widget::Surface {
            color: ColorRole::SurfaceContainerHighest,
            radius: 6.0,
        },
    )
    .with_layout(Layout {
        padding: 4.0,
        ..Layout::default()
    })
    .with_children([text(
        &format!("{key}-label"),
        label,
        11.0,
        ColorRole::OnSurfaceVariant,
        false,
    )])
}

fn hint(key: &str, value: &str) -> View {
    text(key, value, 12.0, ColorRole::OnSurfaceVariant, false)
        .with_text_format(layout::format(12.0, 16.0))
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

fn text_action(
    key: &str,
    label: &str,
    icon: MaterialIcon,
    color: ColorRole,
    enabled: bool,
) -> View {
    AppTextButtonIcon {
        label: label.into(),
        icon,
        icon_size: 18.0,
        font_size: 14.0,
        line_height: 20.0 / 14.0,
        weight: 500.0,
        color,
        icon_gap: 6.0,
        horizontal_padding: 10.0,
        min_height: 36.0,
        rtl: false,
    }
    .view(key)
    .disabled(!enabled)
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
    let desktop = crate::game_launcher_layout::DESKTOP_LAYOUT;
    TextFormat {
        font_size: Some(if desktop { 13.0 } else { 14.0 }),
        weight: 400.0,
        line_height: Some(if desktop { 18.0 / 13.0 } else { 20.0 / 14.0 }),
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
        state::{AppSettings, AppState, GameEntry, Section},
    };
    use rustui::{core::UiTree, material::ThemeConfig};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn fixture(name: &str) -> (AppState, PathBuf, PathBuf) {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "must-you-compatibility-ui-{name}-{}-{nonce}",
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
        let store = root.join("compatibility-lab-runs.json");
        let support = root.join("support");
        std::fs::create_dir_all(&support).unwrap();
        (state, store, support)
    }

    fn has_key(root: &View, key: &str) -> bool {
        root.key == key || root.children.iter().any(|child| has_key(child, key))
    }

    fn snapshot(view: View, width: f32, height: f32) -> Snapshot {
        let mut tree = UiTree::default();
        tree.reconcile(View::group("test-root", [view])).unwrap();
        tree.layout(Size::new(width, height), |_, size, _| {
            Size::new(size, if size >= 48.0 { 48.0 } else { 20.0 })
        })
        .unwrap();
        tree.snapshot(1)
    }

    fn theme() -> Theme {
        Theme::new(ThemeConfig {
            reduce_motion: true,
            ..ThemeConfig::default()
        })
    }

    #[test]
    fn page_uses_shared_master_detail_cards_buttons_and_real_engine_dropdown() {
        let (mut state, store_path, support) = fixture("page");
        let service = CompatibilityLabService::at(&store_path);
        let mut ui = CompatibilityLabUi::with_service_and_root(service, support, &state);
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let game_key = format!("compatibility-lab-game-{}", state.games[0].path);
        let view = ui.view(&state, 1440.0, 1000.0, &theme(), &mut font, true);
        for key in [
            "compatibility-lab-header",
            game_key.as_str(),
            "compatibility-lab-engine-dropdown/trigger",
            "compatibility-lab-start-file-dropdown/trigger",
            "compatibility-lab-check-runtime",
            "compatibility-lab-install-runtime",
            "compatibility-lab-launch",
            "compatibility-lab-run-status",
            "compatibility-lab-stage-firstFrame",
            "compatibility-lab-manual",
            "compatibility-lab-record-pass",
            "compatibility-lab-export",
            "compatibility-lab-add-game",
            "compatibility-lab-scan-games",
        ] {
            assert!(has_key(&view, key), "missing shared component key {key}");
        }
        let before = snapshot(view, 1440.0, 1000.0);
        assert_eq!(
            ui.handle_command(
                &Command::Click {
                    key: "compatibility-lab-add-game".into(),
                },
                &mut state,
                true,
            ),
            CompatibilityLabOutcome::AddGame
        );
        assert_eq!(
            ui.handle_command(
                &Command::Click {
                    key: "compatibility-lab-scan-games".into(),
                },
                &mut state,
                true,
            ),
            CompatibilityLabOutcome::ScanGames
        );
        assert!(ui.sync_overlay_snapshot(&before));
        let opened = ui.handle_command(
            &Command::Click {
                key: format!("{ENGINE_DROPDOWN}/trigger"),
            },
            &mut state,
            true,
        );
        assert_eq!(opened, CompatibilityLabOutcome::Changed);
        let host = ui.view(&state, 1440.0, 1000.0, &theme(), &mut font, true);
        let mounted = ui.mount_overlay(host, 1440.0, 1000.0, &theme(), &mut font, true);
        let overlay = snapshot(mounted, 1440.0, 1000.0);
        let item_key = format!("{ENGINE_DROPDOWN}/item/id/ons");
        assert!(
            overlay.nodes.iter().any(|node| node.key == item_key),
            "missing anchored dropdown item {item_key}"
        );
        assert_eq!(
            ui.handle_command(&Command::Click { key: item_key }, &mut state, true,),
            CompatibilityLabOutcome::Changed
        );
        assert_eq!(ui.engine, CompatibilityLabEngine::Ons);
        let run = ui.active_run.as_ref().unwrap();
        assert_eq!(run.engine_id, "ons");
        assert_eq!(run.start_file, "Game.exe");
        assert_eq!(ui.service.restore_runs().unwrap().len(), 1);
        std::fs::remove_dir_all(store_path.parent().unwrap()).unwrap();
    }

    #[test]
    fn failed_manual_observation_and_incomplete_export_persist_through_service() {
        let (state, store_path, support) = fixture("evidence");
        let service = CompatibilityLabService::at(&store_path);
        let mut ui = CompatibilityLabUi::with_service_and_root(service, support, &state);
        let mut state = state;
        ui.handle_command(
            &Command::ChangeText {
                key: "compatibility-lab-observation-detail".into(),
                value: "游戏没有显示首帧".into(),
            },
            &mut state,
            true,
        );
        ui.handle_command(
            &Command::Click {
                key: "compatibility-lab-record-fail".into(),
            },
            &mut state,
            true,
        );
        let run = ui.active_run.as_ref().unwrap();
        assert_eq!(
            run.stage(CompatibilityLabStageId::FirstFrame)
                .unwrap()
                .status,
            CompatibilityLabStageStatus::Failed
        );
        assert_eq!(run.manual_observations().len(), 1);
        ui.handle_command(
            &Command::Click {
                key: "compatibility-lab-export".into(),
            },
            &mut state,
            true,
        );
        assert!(
            ui.message
                .as_deref()
                .is_some_and(|message| message.starts_with("证据已导出："))
        );
        let stored = ui.service.restore_runs().unwrap();
        assert_eq!(
            stored[0]
                .stage(CompatibilityLabStageId::EvidenceExport)
                .unwrap()
                .status,
            CompatibilityLabStageStatus::Satisfied
        );
        assert_eq!(stored[0].outcome(), RunOutcome::Failed);
        let export_path = stored[0].evidence_path.as_ref().unwrap();
        assert!(Path::new(export_path).is_file());
        std::fs::remove_dir_all(store_path.parent().unwrap()).unwrap();
    }
}
