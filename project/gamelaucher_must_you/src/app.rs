use std::sync::mpsc::Receiver;

use rustui::{
    core::{ColorRole, Command, MaterialIcon, Size, View, Widget},
    flutterdesign::{
        appearance::AppDialogMotionPreference,
        layouts::{
            AppAdaptiveNavigationBar, AppAdaptiveNavigationView, AppNavigationContent,
            AppNavigationDestination, AppNavigationEvent, AppNavigationViewport,
        },
    },
    material::{Density, Theme, ThemeConfig, measure_styled},
    native::{FrameOverlay, FrameStep, FrameTiming, InputHook, WindowApp},
    platform::{AppContext, AppEvent, ButtonState, FrameRequest, WindowId},
    render::CpuRenderer,
};

use crate::{
    ai_workbench_ui::{AiWorkbenchOutcome, AiWorkbenchUi},
    browser_ui::{BrowserOutcome, BrowserUi},
    compatibility_lab_ui::{CompatibilityLabOutcome, CompatibilityLabUi},
    download_manager_ui::{DownloadManagerUi, DownloadsOutcome},
    engine_status_ui::{EngineStatusOutcome, EngineStatusUi},
    game_launch_ui::{GameLaunchOutcome, GameLaunchUi},
    game_source_picker_ui::{GameSourcePickerOutcome, GameSourcePickerUi},
    home_ui::{HomeOutcome, HomeUi},
    official_games_ui::{OfficialGamesOutcome, OfficialGamesUi},
    package_editor_ui::{PackageEditorOutcome, PackageEditorUi},
    package_executor::{PackageJobSpec, failed_spawn_task, spawn_package_job},
    package_history_ui::{PackageHistoryOutcome, PackageHistoryUi, PackageTask},
    pc_engine_file_manager_ui::{PcEngineFileManagerUi, PcEngineFilesOutcome},
    pc_engine_file_service::PcEngineFileService,
    resource_detail_ui::{ResourceDetailOutcome, ResourceDetailUi},
    resource_settings_ui::{ResourceSettingsUi, ResourceUiOutcome},
    resources_controller::ResourcesController,
    resources_ui::ResourcesUi,
    runtime_components_ui::{RuntimeComponentsOutcome, RuntimeComponentsUi},
    scrape_select_ui::{ScrapePoll, ScrapeSelectOutcome, ScrapeSelectUi},
    settings_ui::{SettingsCategoryInput, SettingsUi, SettingsUiOutcome},
    state::{AppState, GameEntry, Section},
    ui,
    virtual_controls_ui::{VirtualControlsOutcome, VirtualControlsUi},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SettingsRoute {
    #[default]
    Root,
    ResourceSearch,
    Full,
    PcEngine,
    VirtualControls,
}

const DESTINATIONS: [(&str, &str); 4] = [
    ("主页", "destination.home"),
    ("工程", "destination.projects"),
    ("资源", "destination.resources"),
    ("设置", "destination.settings"),
];

pub struct LauncherApp {
    state: AppState,
    navigation: AppNavigationView,
    viewport: Size,
    scale: f64,
    fullscreen: bool,
    font: CpuRenderer,
    settings_route: SettingsRoute,
    resource_ui: ResourceSettingsUi,
    settings_ui: SettingsUi,
    virtual_controls: Option<VirtualControlsUi>,
    resources: ResourcesController,
    resources_ui: ResourcesUi,
    resource_detail: Option<ResourceDetailUi>,
    browser: Option<BrowserUi>,
    downloads: Option<DownloadManagerUi>,
    official_games: Option<OfficialGamesUi>,
    game_source_picker: Option<GameSourcePickerUi>,
    game_launch: Option<GameLaunchUi>,
    home: HomeUi,
    package_history: Option<PackageHistoryUi>,
    package_editor: Option<PackageEditorUi>,
    package_tasks: Vec<PackageTask>,
    package_job_receiver: Option<Receiver<PackageTask>>,
    package_job_task_id: Option<u64>,
    pc_files: Option<PcEngineFileManagerUi>,
    scrape_select: Option<ScrapeSelectUi>,
    compatibility_lab: Option<CompatibilityLabUi>,
    ai_workbench: Option<AiWorkbenchUi>,
    engine_status: Option<EngineStatusUi>,
    runtime_ui: RuntimeComponentsUi,
    runtime_refresh_pending: bool,
    dialog_motion: AppDialogMotionPreference,
}

struct AppNavigationView {
    view: AppAdaptiveNavigationView,
}

impl LauncherApp {
    pub fn new(state: AppState) -> Self {
        let selected = section_index(state.section);
        let navigation = AppAdaptiveNavigationView::new(
            "gamelauncher.navigation",
            AppAdaptiveNavigationBar {
                sidebar_resizable: true,
                ..AppAdaptiveNavigationBar::default()
            },
            selected,
        );
        Self {
            state,
            navigation: AppNavigationView { view: navigation },
            viewport: Size::new(1280.0, 820.0),
            scale: 1.0,
            fullscreen: false,
            font: CpuRenderer::new().with_windows_ui_fonts(),
            settings_route: SettingsRoute::Root,
            resource_ui: ResourceSettingsUi::new(),
            settings_ui: SettingsUi::new(),
            virtual_controls: None,
            resources: ResourcesController::new(),
            resources_ui: ResourcesUi::new(),
            resource_detail: None,
            browser: None,
            downloads: None,
            official_games: None,
            game_source_picker: None,
            game_launch: None,
            home: HomeUi::new(),
            package_history: None,
            package_editor: None,
            package_tasks: Vec::new(),
            package_job_receiver: None,
            package_job_task_id: None,
            pc_files: None,
            scrape_select: None,
            compatibility_lab: None,
            ai_workbench: None,
            engine_status: None,
            runtime_ui: RuntimeComponentsUi::new(),
            runtime_refresh_pending: true,
            // Must You currently persists one appearance motion preference
            // (reduce_motion). Keep the dialog tier in one app-level value so
            // the shared Spatial/MaterialReference choice can be wired to a
            // future persisted setting without changing the dialog call site.
            dialog_motion: AppDialogMotionPreference::default(),
        }
    }

    fn theme_config(&self) -> ThemeConfig {
        let mut config = self.state.settings.theme_config();
        #[cfg(target_os = "android")]
        {
            config.density = Density::Comfortable;
        }
        config
    }

    fn poll_package_job(&mut self) -> bool {
        let mut updates = Vec::new();
        let mut disconnected = false;
        if let Some(receiver) = self.package_job_receiver.as_ref() {
            loop {
                match receiver.try_recv() {
                    Ok(task) => updates.push(task),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        let mut changed = false;
        let mut terminal_received = false;
        for task in updates {
            terminal_received |= matches!(
                task.status,
                crate::package_history_ui::PackageTaskStatus::Succeeded
                    | crate::package_history_ui::PackageTaskStatus::Failed
            );
            if let Some(index) = self
                .package_tasks
                .iter()
                .position(|existing| existing.id == task.id)
            {
                self.package_tasks[index] = task;
                changed = true;
            }
        }
        if disconnected {
            if !terminal_received {
                if let Some(task_id) = self.package_job_task_id {
                    if let Some(task) = self
                        .package_tasks
                        .iter_mut()
                        .find(|task| task.id == task_id)
                    {
                        if matches!(
                            task.status,
                            crate::package_history_ui::PackageTaskStatus::Queued
                                | crate::package_history_ui::PackageTaskStatus::Running
                        ) {
                            task.status = crate::package_history_ui::PackageTaskStatus::Failed;
                            task.progress = Some(1.0);
                            task.detail = "打包线程已结束，但没有返回成功或失败结果".into();
                            changed = true;
                        }
                    }
                }
            }
            self.package_job_receiver = None;
            self.package_job_task_id = None;
        }
        if changed && self.package_history.is_some() {
            self.package_history = Some(PackageHistoryUi::with_tasks(self.package_tasks.clone()));
        }
        changed
    }

    fn start_package_job(&mut self, job: PackageJobSpec) {
        let task = job.initial_task.clone();
        self.package_tasks.insert(0, task.clone());
        self.package_tasks.truncate(6);
        match spawn_package_job(job) {
            Ok(receiver) => {
                self.package_job_receiver = Some(receiver);
                self.package_job_task_id = Some(task.id);
            }
            Err(error) => {
                let failed = failed_spawn_task(task.clone(), &error);
                if let Some(existing) = self
                    .package_tasks
                    .iter_mut()
                    .find(|existing| existing.id == task.id)
                {
                    *existing = failed;
                }
                self.package_job_receiver = None;
                self.package_job_task_id = None;
            }
        }
    }

    fn launch_requested_by(&self, command: &Command) -> Option<GameEntry> {
        let Command::Click { key } = command else {
            return None;
        };
        if key == "top-launch-game" {
            return self.state.selected_game().cloned();
        }
        let index = key.strip_prefix("home.launch.")?.parse::<usize>().ok()?;
        self.state.games.get(index).cloned()
    }

    fn start_game_launch(&mut self, game: GameEntry) -> Option<String> {
        self.state.selected_game_path = Some(game.path.clone());
        self.state.status = format!("正在启动 {}", game.display_title());
        self.state.launch_notice = None;
        if let Some(previous) = self.game_launch.take() {
            previous.finish();
        }
        if let Some(target) = game.external_launch_target() {
            let game_path = game.resolved_runtime_path();
            return match crate::platform_launcher::launch(target, &game_path) {
                Ok(result) => {
                    self.state.launch_notice = Some(result.message.clone());
                    self.state.status = result.message;
                    None
                }
                Err(error) => {
                    let message = format!("启动失败：{error}");
                    self.state.launch_notice = Some(message.clone());
                    self.state.status = message.clone();
                    Some(message)
                }
            };
        }
        let launch = GameLaunchUi::new(&game, &self.state.settings.pc_engine);
        let initial_error = launch.initial_error();
        self.game_launch = Some(launch);
        initial_error
    }

    fn render(&mut self) -> View {
        let theme_config = self.theme_config();
        let theme = Theme::new(theme_config);
        let reduce_motion = self.state.settings.reduce_motion;
        let width = f64::from(self.viewport.width).max(1.0);
        let height = f64::from(self.viewport.height).max(1.0);
        if self.game_launch.is_some() {
            let scale = self.scale.max(0.01) as f32;
            let launch = self
                .game_launch
                .as_mut()
                .expect("game launch presence checked");
            return launch.view(
                (width as f32 / scale).max(1.0),
                (height as f32 / scale).max(1.0),
                &theme,
                &mut self.font,
                reduce_motion,
            );
        }
        if let Some(browser) = self.browser.as_mut() {
            return browser.view(self.viewport.width, self.viewport.height);
        }
        if self.pc_files.is_some() {
            let (width, height) = (self.viewport.width, self.viewport.height);
            if let Some(ui) = self.pc_files.as_mut() {
                let view = ui.view(width, height, &theme, &mut self.font, reduce_motion);
                return ui.mount_overlays(view, width, height, &theme, &mut self.font);
            }
        }
        if self.state.section == Section::Settings
            && matches!(self.settings_route, SettingsRoute::Full | SettingsRoute::PcEngine)
        {
            let (width, height) = (self.viewport.width, self.viewport.height);
            let view = if self.settings_route == SettingsRoute::PcEngine {
                self.settings_ui.view_pc_page(
                    width,
                    height,
                    &theme,
                    &mut self.font,
                    &self.state.settings,
                    reduce_motion,
                )
            } else {
                self.settings_ui.view_page(
                    width,
                    height,
                    &theme,
                    &mut self.font,
                    &self.state.settings,
                    reduce_motion,
                )
            };
            let view = self.settings_ui.mount_overlay(
                view,
                width,
                height,
                &theme,
                &mut self.font,
                reduce_motion,
            );
            return self
                .settings_ui
                .mount_dialog(view, width, height, &theme, &mut self.font);
        }
        if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::ResourceSearch
        {
            let (width, height) = (self.viewport.width, self.viewport.height);
            let view = self.resource_ui.view_page(
                width,
                height,
                &theme,
                &mut self.font,
                &self.state.resource_settings,
                reduce_motion,
            );
            return self
                .resource_ui
                .mount_dialog(view, width, height, &theme, &mut self.font);
        }
        if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::VirtualControls
        {
            let (width, height) = (self.viewport.width, self.viewport.height);
            if let Some(ui) = self.virtual_controls.as_mut() {
                let view = ui.view(width, height, &theme, &mut self.font, reduce_motion);
                return ui.mount_overlays(
                    view,
                    width,
                    height,
                    &theme,
                    &mut self.font,
                    reduce_motion,
                );
            }
            return View::group("virtual-controls.missing", []);
        }
        if self.compatibility_lab.is_some() {
            let (width, height) = (self.viewport.width, self.viewport.height);
            let base = if let Some(lab) = self.compatibility_lab.as_mut() {
                let view = lab.view(
                    &self.state,
                    width,
                    height,
                    &theme,
                    &mut self.font,
                    reduce_motion,
                );
                lab.mount_overlay(
                    view,
                    width,
                    height,
                    &theme,
                    &mut self.font,
                    reduce_motion,
                )
            } else {
                unreachable!("compatibility lab presence checked")
            };
            if let Some(picker) = self.game_source_picker.as_ref() {
                return picker.view(base, width, height, &theme, &mut self.font);
            }
            if self.home.has_dialog() {
                return self.home.mount_overlays(
                    base,
                    width,
                    height,
                    &theme,
                    &mut self.font,
                    &self.state,
                );
            }
            return base;
        }
        if self.package_editor.is_some() {
            let (width, height) = (self.viewport.width, self.viewport.height);
            if let Some(editor) = self.package_editor.as_mut() {
                let view = editor.view(
                    &self.state,
                    width,
                    height,
                    &theme,
                    &mut self.font,
                    reduce_motion,
                );
                return editor.mount_overlay(
                    view,
                    width,
                    height,
                    &theme,
                    &mut self.font,
                    reduce_motion,
                );
            }
        }
        if let Some(ai) = self.ai_workbench.as_ref() {
            return ai.view(
                self.viewport.width,
                self.viewport.height,
                &theme,
                &mut self.font,
                reduce_motion,
            );
        }
        if let Some(scrape) = self.scrape_select.as_mut() {
            return scrape.view(
                self.viewport.width,
                self.viewport.height,
                &theme,
                &mut self.font,
                self.scale,
            );
        }
        if let Some(history) = self.package_history.as_ref() {
            return history.view(
                self.viewport.width,
                self.viewport.height,
                &theme,
                &mut self.font,
            );
        }
        if let Some(downloads) = self.downloads.as_mut() {
            return downloads.view(self.viewport.width, self.viewport.height);
        }
        if let Some(official_games) = self.official_games.as_mut() {
            let view = official_games.view(
                self.viewport.width,
                self.viewport.height,
                &theme,
                &mut self.font,
                reduce_motion,
            );
            return official_games.mount_overlay(
                view,
                self.viewport.width,
                self.viewport.height,
                &theme,
                &mut self.font,
                reduce_motion,
            );
        }
        if self.resource_detail.is_some() {
            let view = self
                .resource_detail
                .as_mut()
                .expect("detail presence checked")
                .view_page(
                    self.viewport.width,
                    self.viewport.height,
                    &theme,
                    &mut self.font,
                    self.scale,
                );
            return view;
        }
        let navigation = &mut self.navigation;
        let selected = section_index(self.state.section);
        let icons = [
            (MaterialIcon::HomeOutlined, MaterialIcon::HomeRounded),
            (
                MaterialIcon::Inventory2Outlined,
                MaterialIcon::Inventory2Rounded,
            ),
            (
                MaterialIcon::CloudDownloadOutlined,
                MaterialIcon::CloudDownloadRounded,
            ),
            (MaterialIcon::TuneOutlined, MaterialIcon::TuneRounded),
        ];
        let mut label_height = 0.0_f64;
        let destinations: [AppNavigationDestination; 4] = std::array::from_fn(|index| {
            let format = AppAdaptiveNavigationView::desktop_label_format(false, index == selected);
            let size = measure_styled(
                &mut self.font,
                &theme,
                DESTINATIONS[index].0,
                13.0,
                None,
                Some(format),
            );
            label_height = label_height.max(f64::from(size.height));
            AppNavigationDestination {
                key: DESTINATIONS[index].1.into(),
                label: DESTINATIONS[index].0.into(),
                icon: icon(&format!("nav.icon.{index}.normal"), icons[index].0),
                selected_icon: icon(&format!("nav.icon.{index}.selected"), icons[index].1),
                label_width: f64::from(size.width),
            }
        });
        navigation.view.title = "Game Launcher".into();
        navigation.view.show_title = true;
        navigation.view.app_icon = Some(
            icon("nav.app-icon", MaterialIcon::SportsEsportsOutlined).with_semantics_excluded(),
        );
        let quick_format = AppAdaptiveNavigationView::desktop_label_format(false, false);
        let quick_label_width = |font: &mut CpuRenderer, label: &str| {
            let size = measure_styled(font, &theme, label, 13.0, None, Some(quick_format));
            f64::from(size.width)
        };
        let add_width = quick_label_width(&mut self.font, "添加游戏");
        let official_width = quick_label_width(&mut self.font, "开源游戏库");
        navigation.view.quick_actions = vec![
            rustui::flutterdesign::layouts::AppNavigationQuickAction {
                key: "nav.quick.add-game".into(),
                label: "添加游戏".into(),
                label_width: add_width,
                icon: icon("nav.quick.add-game.icon", MaterialIcon::Add),
            },
            rustui::flutterdesign::layouts::AppNavigationQuickAction {
                key: "nav.quick.official-games".into(),
                label: "开源游戏库".into(),
                label_width: official_width,
                icon: icon(
                    "nav.quick.official-games.icon",
                    MaterialIcon::CollectionsBookmarkOutlined,
                ),
            },
        ];
        let viewport = AppNavigationViewport {
            width,
            height,
            window_width: width,
            desktop: crate::game_launcher_layout::DESKTOP_LAYOUT,
            landscape: width > height,
            reduce_motion: theme_config.reduce_motion,
            dark: theme_config.dark,
            text_scale: f64::from(theme_config.text_scale),
            measured_label_height: label_height,
            ..AppNavigationViewport::default()
        };
        let placeholder = View::group("nav.content.placeholder", []);
        navigation
            .view
            .update(
                viewport,
                selected,
                &destinations,
                AppNavigationContent::Child(&placeholder),
            )
            .expect("valid navigation destinations");
        let content_width =
            (width - f64::from(navigation.view.frame().sidebar_width)).max(1.0) as f32;
        let content_height =
            (height - f64::from(navigation.view.frame().bottom_height)).max(1.0) as f32;
        self.home.set_packaging(self.package_job_receiver.is_some());
        self.home.set_scale_factor(self.scale);
        self.home
            .set_content_origin(navigation.view.frame().sidebar_width as f32, 0.0);
        let content = if self.state.section == Section::Home {
            self.home.view(
                &self.state,
                content_width,
                content_height,
                &theme,
                &mut self.font,
            )
        } else if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::ResourceSearch
        {
            self.resource_ui.view_page(
                content_width,
                content_height,
                &theme,
                &mut self.font,
                &self.state.resource_settings,
                theme_config.reduce_motion,
            )
        } else if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::Full
        {
            self.settings_ui.view_page(
                content_width,
                content_height,
                &theme,
                &mut self.font,
                &self.state.settings,
                theme_config.reduce_motion,
            )
        } else if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::PcEngine
        {
            self.settings_ui.view_pc_page(
                content_width,
                content_height,
                &theme,
                &mut self.font,
                &self.state.settings,
                theme_config.reduce_motion,
            )
        } else if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::VirtualControls
        {
            if let Some(ui) = self.virtual_controls.as_mut() {
                ui.view(
                    content_width,
                    content_height,
                    &theme,
                    &mut self.font,
                    theme_config.reduce_motion,
                )
            } else {
                View::group("virtual-controls.missing", [])
            }
        } else if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::Root
        {
            if self.runtime_refresh_pending {
                self.runtime_ui.refresh_installs();
                self.runtime_refresh_pending = false;
            }
            self.runtime_ui.view_page(
                content_width,
                content_height,
                &theme,
                &mut self.font,
                theme_config.reduce_motion,
            )
        } else if self.state.section == Section::Resources {
            self.resources_ui.view_page(
                &self.resources,
                content_width,
                content_height,
                &theme,
                &mut self.font,
                theme_config.reduce_motion,
                self.scale,
            )
        } else {
            ui::content(
                &self.state,
                content_width,
                content_height,
                &self.package_tasks,
            )
        };
        let base = navigation
            .view
            .view(&destinations, AppNavigationContent::Child(&content))
            .expect("navigation was updated with the current destinations");
        if self.state.section == Section::Settings
            && matches!(
                self.settings_route,
                SettingsRoute::Full | SettingsRoute::PcEngine
            )
        {
            let mounted = self.settings_ui.mount_overlay(
                base,
                width as f32,
                height as f32,
                &theme,
                &mut self.font,
                theme_config.reduce_motion,
            );
            return self.settings_ui.mount_dialog(
                mounted,
                width as f32,
                height as f32,
                &theme,
                &mut self.font,
            );
        }
        if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::VirtualControls
        {
            if let Some(ui) = self.virtual_controls.as_mut() {
                return ui.mount_overlays(
                    base,
                    width as f32,
                    height as f32,
                    &theme,
                    &mut self.font,
                    theme_config.reduce_motion,
                );
            }
            return base;
        }
        if self.state.section == Section::Home
            && let Some(picker) = self.game_source_picker.as_ref()
        {
            picker.view(base, width as f32, height as f32, &theme, &mut self.font)
        } else if self.state.section == Section::Home && self.home.has_overlay() {
            self.home.mount_overlays(
                base,
                width as f32,
                height as f32,
                &theme,
                &mut self.font,
                &self.state,
            )
        } else if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::Root
            && self.engine_status.is_some()
        {
            self.engine_status
                .as_ref()
                .expect("engine status presence checked")
                .mount(base, width as f32, height as f32, &theme, &mut self.font)
        } else if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::Root
            && self.runtime_ui.has_dialog()
        {
            self.runtime_ui
                .mount_dialog(base, width as f32, height as f32, &theme, &mut self.font)
        } else if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::ResourceSearch
            && self.resource_ui.has_dialog()
        {
            self.resource_ui
                .mount_dialog(base, width as f32, height as f32, &theme, &mut self.font)
        } else {
            base
        }
    }

    fn resource_page_visible(&self) -> bool {
        self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::ResourceSearch
    }
}

impl WindowApp for LauncherApp {
    fn view(&mut self, _window: WindowId, _ctx: &mut AppContext) -> View {
        if self.state.section == Section::Resources {
            self.resources.activate();
        }
        self.render()
    }

    fn input(
        &mut self,
        _window: WindowId,
        input: &rustui::core::Input,
        _ctx: &mut AppContext,
    ) -> InputHook {
        if self.state.section != Section::Settings
            || !matches!(
                self.settings_route,
                SettingsRoute::Full | SettingsRoute::PcEngine
            )
            || self.settings_ui.has_dialog()
        {
            return InputHook::Pass;
        }
        match self.settings_ui.intercept_input(input) {
            SettingsCategoryInput::Pass => InputHook::Pass,
            SettingsCategoryInput::Consumed => InputHook::Consumed,
            SettingsCategoryInput::Rebuild => InputHook::Rebuild(self.render()),
            SettingsCategoryInput::CancelPointer => InputHook::CancelPointer,
            SettingsCategoryInput::CancelPointerAndRebuild => {
                InputHook::CancelPointerAndRebuild(self.render())
            }
        }
    }

    fn update(
        &mut self,
        window: WindowId,
        command: Command,
        ctx: &mut AppContext,
    ) -> Result<Option<View>, rustui::core::UiError> {
        if self.game_launch.is_some() {
            let outcome = self
                .game_launch
                .as_mut()
                .map_or(GameLaunchOutcome::Unchanged, |ui| ui.update(&command));
            return match outcome {
                GameLaunchOutcome::Unchanged => Ok(None),
                GameLaunchOutcome::Changed => Ok(Some(self.render())),
                GameLaunchOutcome::Fullscreen => {
                    self.fullscreen = !self.fullscreen;
                    if let Some(ui) = self.game_launch.as_mut() {
                        ui.set_fullscreen_state(self.fullscreen);
                    }
                    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
                    ctx.set_fullscreen(window, self.fullscreen);
                    Ok(Some(self.render()))
                }
                GameLaunchOutcome::Back => {
                    if self.fullscreen {
                        self.fullscreen = false;
                        #[cfg(any(
                            target_os = "windows",
                            target_os = "linux",
                            target_os = "macos"
                        ))]
                        ctx.set_fullscreen(window, false);
                    }
                    if let Some(ui) = self.game_launch.take() {
                        ui.finish();
                    }
                    Ok(Some(self.render()))
                }
            };
        }
        if let Some(game) = self.launch_requested_by(&command) {
            let _ = self.start_game_launch(game);
            return Ok(Some(self.render()));
        }
        if self.pc_files.is_some() {
            let reduce_motion = self.theme_config().reduce_motion;
            let dialog_motion = self.dialog_motion.into();
            let outcome = self
                .pc_files
                .as_mut()
                .map_or(PcEngineFilesOutcome::Back, |ui| {
                    ui.update(&command, reduce_motion, dialog_motion)
                });
            return match outcome {
                PcEngineFilesOutcome::Back => {
                    self.pc_files = None;
                    Ok(Some(self.render()))
                }
                PcEngineFilesOutcome::Changed => Ok(Some(self.render())),
                PcEngineFilesOutcome::Unchanged => Ok(None),
            };
        }
        if self.game_source_picker.is_some() {
            let outcome = self
                .game_source_picker
                .as_mut()
                .map(|picker| picker.handle_command(&command))
                .unwrap_or(GameSourcePickerOutcome::Cancelled);
            return match outcome {
                GameSourcePickerOutcome::Unchanged => Ok(None),
                GameSourcePickerOutcome::Changed => Ok(Some(self.render())),
                GameSourcePickerOutcome::Cancelled => {
                    self.game_source_picker = None;
                    Ok(Some(self.render()))
                }
                GameSourcePickerOutcome::Selected { path, engine } => {
                    self.game_source_picker = None;
                    let reduce_motion = self.theme_config().reduce_motion;
                    self.home.open_entry_editor(
                        &path,
                        engine,
                        &self.state,
                        reduce_motion,
                        self.dialog_motion.into(),
                    );
                    Ok(Some(self.render()))
                }
            };
        }
        if self.scrape_select.is_some() {
            let outcome = self
                .scrape_select
                .as_mut()
                .map(|ui| ui.handle_command(&command))
                .unwrap_or(ScrapeSelectOutcome::Close);
            return match outcome {
                ScrapeSelectOutcome::Unchanged => Ok(None),
                ScrapeSelectOutcome::Changed => Ok(Some(self.render())),
                ScrapeSelectOutcome::Close => {
                    self.scrape_select = None;
                    Ok(Some(self.render()))
                }
            };
        }
        if self.ai_workbench.is_some() {
            let reduce_motion = self.theme_config().reduce_motion;
            let outcome = if let Some(ai) = self.ai_workbench.as_mut() {
                ai.handle_command(&command, &self.state, reduce_motion)
            } else {
                AiWorkbenchOutcome::Close
            };
            return match outcome {
                AiWorkbenchOutcome::Close => {
                    self.ai_workbench = None;
                    Ok(Some(self.render()))
                }
                AiWorkbenchOutcome::Changed => Ok(Some(self.render())),
                AiWorkbenchOutcome::Unchanged => Ok(None),
            };
        }
        if self.package_editor.is_some() {
            let reduce_motion = self.theme_config().reduce_motion;
            let outcome = self
                .package_editor
                .as_mut()
                .map_or(PackageEditorOutcome::Cancelled, |editor| {
                    editor.handle_command(&command, &self.state, reduce_motion)
                });
            return match outcome {
                PackageEditorOutcome::Cancelled => {
                    self.package_editor = None;
                    Ok(Some(self.render()))
                }
                PackageEditorOutcome::Submitted => {
                    let job = self
                        .package_editor
                        .as_mut()
                        .and_then(PackageEditorUi::take_job);
                    if let Some(job) = job {
                        self.start_package_job(job);
                        self.package_editor = None;
                        self.package_history =
                            Some(PackageHistoryUi::with_tasks(self.package_tasks.clone()));
                    }
                    Ok(Some(self.render()))
                }
                PackageEditorOutcome::Changed => Ok(Some(self.render())),
                PackageEditorOutcome::Unchanged => Ok(None),
            };
        }
        if self.compatibility_lab.is_some() && self.home.has_dialog() {
            let reduce_motion = self.theme_config().reduce_motion;
            let dialog_motion = self.dialog_motion.into();
            if matches!(
                self.home.handle_command(
                    &command,
                    &mut self.state,
                    reduce_motion,
                    dialog_motion,
                ),
                HomeOutcome::Changed
            ) {
                return Ok(Some(self.render()));
            }
            return Ok(None);
        }
        if self.compatibility_lab.is_some() {
            let reduce_motion = self.theme_config().reduce_motion;
            let outcome = self
                .compatibility_lab
                .as_mut()
                .map_or(CompatibilityLabOutcome::Close, |lab| {
                    lab.handle_command(&command, &mut self.state, reduce_motion)
                });
            return match outcome {
                CompatibilityLabOutcome::Close => {
                    self.compatibility_lab = None;
                    Ok(Some(self.render()))
                }
                CompatibilityLabOutcome::LaunchGame { path } => {
                    let game = self
                        .state
                        .games
                        .iter()
                        .find(|game| game.path == path)
                        .cloned();
                    let start_error = if let Some(game) = game {
                        self.start_game_launch(game)
                    } else {
                        let error = format!("找不到要启动的游戏：{path}");
                        self.state.status = error.clone();
                        Some(error)
                    };
                    if let Some(lab) = self.compatibility_lab.as_mut() {
                        lab.record_launch_dispatch(&path, start_error);
                    }
                    Ok(Some(self.render()))
                }
                CompatibilityLabOutcome::Changed => Ok(Some(self.render())),
                CompatibilityLabOutcome::AddGame => {
                    let reduce_motion = self.theme_config().reduce_motion;
                    self.game_source_picker =
                        Some(GameSourcePickerUi::open(reduce_motion, self.dialog_motion.into()));
                    Ok(Some(self.render()))
                }
                CompatibilityLabOutcome::ScanGames => {
                    let scanned = crate::game_scanner::scan_common_game_directories();
                    let reduce_motion = self.theme_config().reduce_motion;
                    let dialog_motion = self.dialog_motion.into();
                    if !self.home.open_scan_dialog(
                        scanned,
                        &self.state,
                        reduce_motion,
                        dialog_motion,
                    ) {
                        self.state.status = "未发现尚未加入的游戏".into();
                    }
                    Ok(Some(self.render()))
                }
                CompatibilityLabOutcome::Unchanged => Ok(None),
            };
        }
        if self.official_games.is_some() {
            let reduce_motion = self.theme_config().reduce_motion;
            let outcome = self
                .official_games
                .as_mut()
                .expect("official games presence checked")
                .handle_command(&command, &mut self.state, reduce_motion);
            return match outcome {
                OfficialGamesOutcome::Close => {
                    self.official_games = None;
                    Ok(Some(self.render()))
                }
                OfficialGamesOutcome::Launch { path } => {
                    if let Some(game) = self
                        .state
                        .games
                        .iter()
                        .find(|game| game.path == path)
                        .cloned()
                    {
                        let _ = self.start_game_launch(game);
                    } else {
                        self.state.status = format!("找不到要启动的游戏：{path}");
                    }
                    Ok(Some(self.render()))
                }
                OfficialGamesOutcome::Changed => Ok(Some(self.render())),
                OfficialGamesOutcome::Unchanged => Ok(None),
            };
        }
        if self.package_history.is_some() {
            let outcome = self
                .package_history
                .as_ref()
                .expect("package history presence checked")
                .handle_command(&command);
            return match outcome {
                PackageHistoryOutcome::Close => {
                    self.package_history = None;
                    Ok(Some(self.render()))
                }
                PackageHistoryOutcome::Changed => Ok(Some(self.render())),
                PackageHistoryOutcome::Unchanged => Ok(None),
            };
        }
        if self.engine_status.is_some() {
            let outcome = self
                .engine_status
                .as_mut()
                .expect("engine status presence checked")
                .handle_command(&command);
            return match outcome {
                EngineStatusOutcome::Close => {
                    self.engine_status = None;
                    Ok(Some(self.render()))
                }
                EngineStatusOutcome::Changed => Ok(Some(self.render())),
                EngineStatusOutcome::Unchanged => Ok(None),
            };
        }
        if self.browser.is_some() {
            let outcome = self
                .browser
                .as_mut()
                .expect("browser presence checked")
                .handle_command(window, command, ctx);
            return match outcome {
                BrowserOutcome::Close => {
                    if let Some(mut browser) = self.browser.take() {
                        browser.dispose(window, ctx);
                    }
                    Ok(Some(self.render()))
                }
                BrowserOutcome::Changed => Ok(Some(self.render())),
                BrowserOutcome::Unchanged => Ok(None),
            };
        }
        if self.downloads.is_some() {
            let outcome = self
                .downloads
                .as_mut()
                .expect("downloads presence checked")
                .handle_command(&command);
            return match outcome {
                DownloadsOutcome::Close => {
                    self.downloads = None;
                    Ok(Some(self.render()))
                }
                DownloadsOutcome::Changed => Ok(Some(self.render())),
                DownloadsOutcome::Unchanged => Ok(None),
            };
        }
        if self.state.section == Section::Projects
            && matches!(
                &command,
                Command::Click { key }
                    if key == "open-package-history" || key == "projects-task-history"
            )
        {
            self.package_history = Some(PackageHistoryUi::with_tasks(self.package_tasks.clone()));
            return Ok(Some(self.render()));
        }
        if self.state.section == Section::Projects
            && matches!(
                &command,
                Command::Click { key } if key == "open-compatibility-lab"
            )
        {
            self.compatibility_lab = Some(CompatibilityLabUi::new(&self.state));
            return Ok(Some(self.render()));
        }
        if matches!(
            &command,
            Command::Click { key } if key == "projects-package-game"
        ) || (self.state.section == Section::Home
            && matches!(&command, Command::Click { key } if key == "top-package-game"))
        {
            if self.package_job_receiver.is_some() {
                self.package_history =
                    Some(PackageHistoryUi::with_tasks(self.package_tasks.clone()));
                return Ok(Some(self.render()));
            }
            self.package_editor = Some(PackageEditorUi::new(&self.state));
            return Ok(Some(self.render()));
        }
        if self.state.section == Section::Home
            && matches!(&command, Command::Click { key } if key == "top-ai-workbench")
        {
            self.ai_workbench = Some(AiWorkbenchUi::new(&self.state));
            return Ok(Some(self.render()));
        }
        if self.state.section == Section::Home
            && matches!(
                &command,
                Command::Click { key }
                    if key == "scan-local-games" || key == "home-empty-scan"
            )
        {
            let scanned = crate::game_scanner::scan_common_game_directories();
            let reduce_motion = self.theme_config().reduce_motion;
            let dialog_motion = self.dialog_motion.into();
            if !self
                .home
                .open_scan_dialog(scanned, &self.state, reduce_motion, dialog_motion)
            {
                self.state.status = "未发现尚未加入的游戏".into();
            }
            return Ok(Some(self.render()));
        }
        if self.state.section == Section::Home
            && matches!(
                &command,
                Command::Click { key }
                    if key == "top-add-game"
                        || key == "nav.quick.add-game"
                        || key == "home-empty-add"
            )
        {
            let reduce_motion = self.theme_config().reduce_motion;
            let dialog_motion = self.dialog_motion.into();
            self.game_source_picker = Some(GameSourcePickerUi::open(reduce_motion, dialog_motion));
            return Ok(Some(self.render()));
        }
        if self.game_launch.is_none() && self.state.section == Section::Home {
            let reduce_motion = self.theme_config().reduce_motion;
            let dialog_motion = self.dialog_motion.into();
            if matches!(
                self.home
                    .handle_command(&command, &mut self.state, reduce_motion, dialog_motion,),
                HomeOutcome::Changed
            ) {
                if let Some(game_path) = self.home.take_added_game_path()
                    && self.compatibility_lab.is_none()
                {
                    self.scrape_select = ScrapeSelectUi::open(&self.state, &game_path);
                }
                return Ok(Some(self.render()));
            }
            if self.home.has_overlay() {
                return Ok(None);
            }
        }
        if let Some(detail) = self.resource_detail.as_mut() {
            match detail.handle_command(&command) {
                ResourceDetailOutcome::Close => {
                    self.resource_detail = None;
                    return Ok(Some(self.render()));
                }
                ResourceDetailOutcome::ScrollTop => {
                    ctx.scroll_to_top(window, "resource-detail-scroll");
                    return Ok(None);
                }
                ResourceDetailOutcome::ScrollToSearch => {
                    ctx.reveal_in_scroll(
                        window,
                        "resource-detail-scroll",
                        "resource-detail-search",
                        16.0,
                    );
                    return Ok(None);
                }
                ResourceDetailOutcome::Changed => return Ok(Some(self.render())),
                ResourceDetailOutcome::SelectTag { label, id } => {
                    detail.shutdown();
                    self.resource_detail = None;
                    self.state.section = Section::Resources;
                    self.resources.select_tag(label, id);
                    return Ok(Some(self.render()));
                }
                ResourceDetailOutcome::OpenUrl(url) => {
                    self.browser = Some(BrowserUi::new(url, self.resources.service()));
                    return Ok(Some(self.render()));
                }
                ResourceDetailOutcome::Unchanged => return Ok(None),
            }
        }
        if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::VirtualControls
        {
            let reduce_motion = self.theme_config().reduce_motion;
            let dialog_motion = self.dialog_motion.into();
            let outcome = self
                .virtual_controls
                .as_mut()
                .map_or(VirtualControlsOutcome::Back, |ui| {
                    ui.update(&command, reduce_motion, dialog_motion)
                });
            match outcome {
                VirtualControlsOutcome::Back => {
                    self.virtual_controls = None;
                    self.settings_route = SettingsRoute::Full;
                    return Ok(Some(self.render()));
                }
                VirtualControlsOutcome::Changed => return Ok(Some(self.render())),
                VirtualControlsOutcome::Unchanged => return Ok(None),
            }
        }
        if self.state.section == Section::Settings && self.settings_route == SettingsRoute::Root {
            let reduce_motion = self.theme_config().reduce_motion;
            let dialog_motion = self.dialog_motion.into();
            if matches!(
                &command,
                Command::Click { key } if key == "settings.full.open"
            ) {
                self.settings_route = SettingsRoute::Full;
                return Ok(Some(self.render()));
            }
            if matches!(
                &command,
                Command::Click { key } if key == "settings.engine-status.open"
            ) {
                self.engine_status = Some(EngineStatusUi::new(reduce_motion, dialog_motion));
                return Ok(Some(self.render()));
            }
            match self
                .runtime_ui
                .handle_command(&command, reduce_motion, dialog_motion)
            {
                RuntimeComponentsOutcome::Changed => return Ok(Some(self.render())),
                RuntimeComponentsOutcome::Unchanged => {
                    if self.runtime_ui.has_dialog() {
                        return Ok(None);
                    }
                }
            }
        }
        if self.state.section == Section::Settings && self.settings_route == SettingsRoute::Full {
            let reduce_motion = self.theme_config().reduce_motion;
            let dialog_motion = self.dialog_motion.into();
            let outcome = self.settings_ui.update(
                &command,
                &mut self.state.settings,
                reduce_motion,
                dialog_motion,
            );
            if matches!(
                outcome,
                SettingsUiOutcome::Changed | SettingsUiOutcome::Save
            ) {
                self.state.settings.save();
            }
            match outcome {
                SettingsUiOutcome::Unchanged => {}
                SettingsUiOutcome::Back | SettingsUiOutcome::Save => {
                    self.settings_route = SettingsRoute::Root;
                    return Ok(Some(self.render()));
                }
                SettingsUiOutcome::Changed => return Ok(Some(self.render())),
                SettingsUiOutcome::OpenPcEngine => {
                    self.settings_route = SettingsRoute::PcEngine;
                    self.settings_ui.refresh_pc_engine();
                    return Ok(Some(self.render()));
                }
                SettingsUiOutcome::OpenPcFiles => return Ok(Some(self.render())),
                SettingsUiOutcome::OpenVirtualControls => {
                    self.virtual_controls = Some(VirtualControlsUi::new());
                    self.settings_route = SettingsRoute::VirtualControls;
                    return Ok(Some(self.render()));
                }
                SettingsUiOutcome::ExportVirtualControls
                | SettingsUiOutcome::ImportVirtualControls => {
                    return Ok(Some(self.render()));
                }
            }
            if self.settings_ui.has_dialog() {
                return Ok(None);
            }
        }
        if self.state.section == Section::Settings && self.settings_route == SettingsRoute::PcEngine
        {
            let reduce_motion = self.theme_config().reduce_motion;
            let dialog_motion = self.dialog_motion.into();
            let outcome = self.settings_ui.update_pc(
                &command,
                &mut self.state.settings,
                reduce_motion,
                dialog_motion,
            );
            if matches!(
                outcome,
                SettingsUiOutcome::Changed | SettingsUiOutcome::Save
            ) {
                self.state.settings.save();
            }
            match outcome {
                SettingsUiOutcome::Back | SettingsUiOutcome::Save => {
                    self.settings_route = SettingsRoute::Full;
                    return Ok(Some(self.render()));
                }
                SettingsUiOutcome::Changed => return Ok(Some(self.render())),
                SettingsUiOutcome::OpenPcFiles => {
                    self.pc_files = Some(PcEngineFileManagerUi::new(
                        PcEngineFileService::from_environment(),
                    ));
                    return Ok(Some(self.render()));
                }
                _ => {}
            }
            if self.settings_ui.has_dialog() {
                return Ok(None);
            }
        }
        if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::Root
            && matches!(&command, Command::Click { key } if key == "settings.resource-search.open")
        {
            self.settings_route = SettingsRoute::ResourceSearch;
            return Ok(Some(self.render()));
        }
        if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::ResourceSearch
        {
            let reduce_motion = self.theme_config().reduce_motion;
            let dialog_motion = self.dialog_motion.into();
            match self.resource_ui.update(
                &command,
                &mut self.state.resource_settings,
                reduce_motion,
                dialog_motion,
            ) {
                ResourceUiOutcome::Changed => return Ok(Some(self.render())),
                ResourceUiOutcome::Back => {
                    self.settings_route = SettingsRoute::Root;
                    return Ok(Some(self.render()));
                }
                ResourceUiOutcome::Unchanged => {
                    if self.resource_ui.has_dialog() {
                        // The modal owns the only interactive route while it is
                        // opening, open, or playing its exit transition.
                        return Ok(None);
                    }
                }
            }
        }
        if self.state.section == Section::Resources {
            if matches!(&command, Command::Click { key } if key == "resources-downloads") {
                let mut downloads = DownloadManagerUi::new(self.resources.service());
                downloads.activate();
                self.downloads = Some(downloads);
                return Ok(Some(self.render()));
            }
            let reduce_motion = self.theme_config().reduce_motion;
            if self
                .resources_ui
                .handle_command(&command, &mut self.resources, reduce_motion)
            {
                if let Some((record, query)) = self.resources_ui.take_open_request() {
                    let mut detail = ResourceDetailUi::new_with_context(
                        record,
                        self.resources.guide_mode(),
                        query,
                        self.resources.service(),
                        self.resources.source_catalog(),
                    );
                    detail.activate();
                    self.resource_detail = Some(detail);
                }
                return Ok(Some(self.render()));
            }
        }
        if self.state.section == Section::Projects
            && matches!(&command, Command::Click { key } if key == "projects-add-game")
        {
            self.state.section = Section::Home;
            self.settings_route = SettingsRoute::Root;
            let reduce_motion = self.theme_config().reduce_motion;
            self.game_source_picker =
                Some(GameSourcePickerUi::open(reduce_motion, self.dialog_motion.into()));
            return Ok(Some(self.render()));
        }
        let mut changed = false;
        for event in self.navigation.view.handle_command(&command) {
            match event {
                AppNavigationEvent::DestinationSelected(index) => {
                    let section = index_to_section(index);
                    if section != self.state.section {
                        self.state.section = section;
                        self.settings_route = SettingsRoute::Root;
                        if section == Section::Settings {
                            self.runtime_refresh_pending = true;
                        }
                        if section == Section::Resources {
                            self.resources.activate();
                        }
                        changed = true;
                    }
                }
                AppNavigationEvent::QuickAction(key) if key == "nav.quick.add-game" => {
                    self.state.section = Section::Home;
                    self.settings_route = SettingsRoute::Root;
                    let reduce_motion = self.theme_config().reduce_motion;
                    self.game_source_picker =
                        Some(GameSourcePickerUi::open(reduce_motion, self.dialog_motion.into()));
                    changed = true;
                }
                AppNavigationEvent::QuickAction(key) if key == "nav.quick.official-games" => {
                    let reduce_motion = self.theme_config().reduce_motion;
                    self.official_games = Some(OfficialGamesUi::new(reduce_motion));
                    changed = true;
                }
                AppNavigationEvent::QuickAction(_)
                | AppNavigationEvent::SidebarWidthChanged(_)
                | AppNavigationEvent::SidebarResizeEnd => {}
            }
        }
        let previous_section = self.state.section;
        changed |= self.state.apply(command);
        if self.state.section == Section::Settings && previous_section != Section::Settings {
            self.runtime_refresh_pending = true;
        }
        Ok(changed.then(|| self.render()))
    }

    fn event(&mut self, window: WindowId, event: AppEvent, _ctx: &mut AppContext) -> Option<View> {
        if self.game_launch.is_some() {
            let event_scale = match &event {
                AppEvent::Opened { scale_factor, .. } => *scale_factor,
                _ => self.scale,
            };
            if let Some(ui) = self.game_launch.as_mut() {
                ui.handle_event(&event, event_scale);
            }
        }
        if let AppEvent::WebView(web_event) = &event
            && let Some(browser) = self.browser.as_mut()
            && browser.handle_web_event(window, web_event)
        {
            return Some(self.render());
        }
        if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::VirtualControls
            && self
                .virtual_controls
                .as_mut()
                .is_some_and(|ui| ui.handle_pointer_event(&event))
        {
            return Some(self.render());
        }
        if self.game_launch.is_none() && self.state.section == Section::Home {
            let reduce_motion = self.theme_config().reduce_motion;
            if self
                .home
                .handle_pointer_event(&event, &mut self.state, reduce_motion)
            {
                return Some(self.render());
            }
            if let AppEvent::KeyboardInput {
                key,
                state: ButtonState::Pressed,
                is_synthetic: false,
                repeat: false,
                modifiers,
                ..
            } = &event
                && self
                    .home
                    .handle_key_event(key, modifiers, &mut self.state, reduce_motion)
            {
                return Some(self.render());
            }
        }
        match event {
            AppEvent::Opened {
                width,
                height,
                scale_factor,
            } => {
                self.viewport = Size::new(width as f32, height as f32);
                self.scale = scale_factor;
                Some(self.render())
            }
            AppEvent::Resized { width, height } => {
                self.viewport = Size::new(width as f32, height as f32);
                Some(self.render())
            }
            AppEvent::ScaleFactorChanged { scale_factor } => {
                self.scale = scale_factor;
                None
            }
            AppEvent::Resumed => {
                self.runtime_refresh_pending = true;
                #[cfg(target_os = "android")]
                {
                    self.runtime_ui.refresh_installs();
                    if let Some(picker) = self.game_source_picker.as_mut() {
                        picker.refresh();
                    }
                }
                Some(self.render())
            }
            AppEvent::SystemThemeChanged { .. } if self.state.settings.follow_system_theme => {
                Some(self.render())
            }
            AppEvent::KeyboardInput { key, .. }
                if self
                    .browser
                    .as_mut()
                    .is_some_and(|browser| browser.handle_key(&key)) =>
            {
                Some(self.render())
            }
            _ => None,
        }
    }

    fn advance_frame(
        &mut self,
        _window: WindowId,
        timing: FrameTiming,
        _ctx: &mut AppContext,
    ) -> FrameStep {
        let reduce_motion = timing.reduce_motion;
        let elapsed = timing.motion_elapsed();
        let package_changed = self.poll_package_job();
        let package_busy = self.package_job_receiver.is_some();
        if package_changed && self.package_history.is_some() {
            return FrameStep {
                view: Some(self.render()),
                next_frame: if package_busy {
                    FrameRequest::After(timing.interval)
                } else {
                    FrameRequest::Wait
                },
            };
        }

        if self.game_launch.is_some() {
            let (changed, busy) = {
                let ui = self
                    .game_launch
                    .as_mut()
                    .expect("game launch presence checked");
                (ui.poll(), ui.is_busy())
            };
            return FrameStep {
                view: changed.then(|| self.render()),
                next_frame: if busy {
                    FrameRequest::After(timing.interval)
                } else {
                    FrameRequest::Wait
                },
            };
        }

        if self.browser.is_some() {
            let (changed, busy) = {
                let browser = self.browser.as_mut().expect("browser presence checked");
                (browser.poll(), browser.is_busy())
            };
            if let Some(detail) = self.resource_detail.as_mut() {
                detail.poll(timing.wall_elapsed);
            }
            return FrameStep {
                view: changed.then(|| self.render()),
                next_frame: if busy {
                    FrameRequest::After(timing.interval)
                } else {
                    FrameRequest::Wait
                },
            };
        }

        if self.pc_files.is_some() {
            let (changed, busy) = {
                let ui = self
                    .pc_files
                    .as_mut()
                    .expect("pc file manager presence checked");
                let polled = ui.poll();
                let animated = ui.advance(elapsed, timing.wall_elapsed, reduce_motion);
                (polled || animated, ui.is_busy())
            };
            return FrameStep {
                view: changed.then(|| self.render()),
                next_frame: if busy {
                    FrameRequest::After(timing.interval)
                } else {
                    FrameRequest::Wait
                },
            };
        }

        if self.scrape_select.is_some() {
            let poll = self
                .scrape_select
                .as_mut()
                .map(|ui| ui.poll(&mut self.state))
                .unwrap_or(ScrapePoll::None);
            let closed = matches!(poll, ScrapePoll::Closed);
            if closed {
                self.scrape_select = None;
            }
            let busy = self
                .scrape_select
                .as_ref()
                .is_some_and(ScrapeSelectUi::is_busy);
            let changed = !matches!(poll, ScrapePoll::None);
            return FrameStep {
                view: changed.then(|| self.render()),
                next_frame: if busy {
                    FrameRequest::After(timing.interval)
                } else {
                    FrameRequest::Wait
                },
            };
        }

        if self.compatibility_lab.is_some() {
            let (changed, busy) = {
                let lab = self
                    .compatibility_lab
                    .as_mut()
                    .expect("compatibility lab presence checked");
                let animated = lab.advance(elapsed, reduce_motion);
                (animated, lab.is_animating())
            };
            return FrameStep {
                view: changed.then(|| self.render()),
                next_frame: if busy {
                    FrameRequest::After(timing.interval)
                } else {
                    FrameRequest::Wait
                },
            };
        }

        if self.package_editor.is_some() {
            let (changed, busy) = {
                let editor = self
                    .package_editor
                    .as_mut()
                    .expect("package editor presence checked");
                let polled = editor.poll();
                let animated = editor.advance(elapsed, reduce_motion);
                (polled || animated, editor.has_overlay())
            };
            return FrameStep {
                view: changed.then(|| self.render()),
                next_frame: if busy {
                    FrameRequest::After(timing.interval)
                } else {
                    FrameRequest::Wait
                },
            };
        }

        if self.downloads.is_some() {
            let (changed, busy) = {
                let downloads = self.downloads.as_mut().expect("downloads presence checked");
                (downloads.poll(timing.wall_elapsed), downloads.is_busy())
            };
            return FrameStep {
                view: changed.then(|| self.render()),
                next_frame: if busy {
                    FrameRequest::After(timing.interval)
                } else {
                    FrameRequest::Wait
                },
            };
        }

        if self.official_games.is_some() {
            let (changed, busy) = {
                let official = self
                    .official_games
                    .as_mut()
                    .expect("official games presence checked");
                let polled = official.poll(&mut self.state);
                let animated = official.advance(elapsed, reduce_motion);
                (polled || animated, official.is_busy())
            };
            return FrameStep {
                view: changed.then(|| self.render()),
                next_frame: if busy {
                    FrameRequest::After(timing.interval)
                } else {
                    FrameRequest::Wait
                },
            };
        }

        if self.resource_detail.is_some() {
            let detail = self
                .resource_detail
                .as_mut()
                .expect("detail presence checked");
            let changed = detail.poll(timing.wall_elapsed);
            let view = changed.then(|| self.render());
            let busy = self
                .resource_detail
                .as_ref()
                .is_some_and(ResourceDetailUi::is_busy);
            return FrameStep {
                view,
                next_frame: if busy {
                    FrameRequest::After(timing.interval)
                } else {
                    FrameRequest::Wait
                },
            };
        }

        let navigation_was_animating = self.navigation.view.is_animating();
        self.navigation.view.advance(elapsed);
        let navigation_animating = self.navigation.view.is_animating();

        let home_visible = self.state.section == Section::Home;
        let home_changed = home_visible && self.home.poll(&mut self.state);
        let home_was_animating = home_visible && self.home.is_animating();
        let home_animating = home_visible && self.home.advance(elapsed, reduce_motion);
        let home_busy = home_visible && self.home.is_busy();
        let picker_was_animating = self
            .game_source_picker
            .as_ref()
            .is_some_and(GameSourcePickerUi::is_animating);
        let picker_animating = self
            .game_source_picker
            .as_mut()
            .is_some_and(|picker| picker.advance(elapsed, reduce_motion));

        let engine_status_was_animating = self
            .engine_status
            .as_ref()
            .is_some_and(EngineStatusUi::is_animating);
        let engine_status_changed = self
            .engine_status
            .as_mut()
            .is_some_and(EngineStatusUi::poll);
        let engine_status_animating = self
            .engine_status
            .as_mut()
            .is_some_and(|status| status.advance(elapsed, reduce_motion));
        let engine_status_busy = self
            .engine_status
            .as_ref()
            .is_some_and(EngineStatusUi::is_busy);

        let resource_visible = self.resource_page_visible();
        let resource_was_animating = resource_visible && self.resource_ui.is_animating();
        let resource_animating =
            resource_visible && self.resource_ui.advance(elapsed, reduce_motion);
        let runtime_visible =
            self.state.section == Section::Settings && self.settings_route == SettingsRoute::Root;
        let runtime_was_animating = runtime_visible && self.runtime_ui.is_animating();
        let runtime_changed = runtime_visible && self.runtime_ui.poll();
        let runtime_animating = runtime_visible && self.runtime_ui.advance(elapsed, reduce_motion);
        let runtime_busy = runtime_visible && self.runtime_ui.is_busy();
        let settings_visible = self.state.section == Section::Settings
            && matches!(
                self.settings_route,
                SettingsRoute::Full | SettingsRoute::PcEngine
            );
        let settings_was_animating = settings_visible && self.settings_ui.is_animating();
        let settings_polled =
            settings_visible && self.settings_ui.poll(&mut self.state.settings);
        if settings_polled {
            self.state.settings.save();
        }
        let settings_animating =
            settings_visible && self.settings_ui.advance(elapsed, reduce_motion);
        let settings_busy = settings_visible && self.settings_ui.is_busy();
        let virtual_controls_visible = self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::VirtualControls;
        let virtual_controls_was_animating = virtual_controls_visible
            && self
                .virtual_controls
                .as_ref()
                .is_some_and(VirtualControlsUi::is_animating);
        let virtual_controls_animating = virtual_controls_visible
            && self
                .virtual_controls
                .as_mut()
                .is_some_and(|ui| ui.advance(elapsed, reduce_motion));
        let virtual_controls_busy = virtual_controls_visible
            && self
                .virtual_controls
                .as_ref()
                .is_some_and(VirtualControlsUi::is_animating);

        let resources_visible = self.state.section == Section::Resources;
        let resources_changed = resources_visible && self.resources.poll(timing.wall_elapsed);
        let covers_changed = resources_visible && self.resources_ui.poll_covers();
        let resources_was_animating = resources_visible && self.resources_ui.is_animating();
        let resources_animating =
            resources_visible && self.resources_ui.advance(elapsed, reduce_motion);
        let resources_busy = resources_visible && self.resources.is_busy();

        // Repaint the controller output on frames that made progress or
        // settled. Rendering itself never advances animation time.
        let active = navigation_was_animating
            || navigation_animating
            || package_changed
            || home_was_animating
            || home_animating
            || home_changed
            || picker_was_animating
            || picker_animating
            || engine_status_was_animating
            || engine_status_animating
            || engine_status_changed
            || resource_was_animating
            || resource_animating
            || runtime_was_animating
            || runtime_animating
            || runtime_changed;
        let active = active
            || settings_was_animating
            || settings_animating
            || settings_polled
            || (settings_visible && reduce_motion && self.settings_ui.has_dialog());
        let active = active || virtual_controls_was_animating || virtual_controls_animating;
        let active = active
            || resources_changed
            || covers_changed
            || resources_was_animating
            || resources_animating;
        let view = active.then(|| self.render());
        let covers_busy = resources_visible && self.resources_ui.covers_busy();
        let animation_frames = (navigation_animating
            || home_animating
            || picker_animating
            || engine_status_animating
            || resource_animating
            || resources_animating
            || runtime_animating
            || settings_animating
            || virtual_controls_animating)
            && !reduce_motion;
        let next_frame = if animation_frames
            || package_busy
            || resources_busy
            || covers_busy
            || runtime_busy
            || runtime_changed
            || settings_busy
            || virtual_controls_busy
            || home_busy
            || home_changed
            || engine_status_busy
            || engine_status_changed
        {
            FrameRequest::After(timing.interval)
        } else {
            FrameRequest::Wait
        };
        FrameStep { view, next_frame }
    }

    fn paint_overlay(&mut self, window: WindowId, overlay: FrameOverlay<'_>) {
        if let Some(ui) = self.game_launch.as_mut() {
            if ui.sync_paint(overlay.snapshot) {
                overlay.ctx.request_redraw(window);
            }
            return;
        }
        if let Some(ui) = self.pc_files.as_mut()
            && ui.sync_overlay_snapshot(overlay.snapshot)
        {
            overlay.ctx.request_redraw(window);
        }
        if self.state.section == Section::Settings
            && self.settings_route == SettingsRoute::VirtualControls
            && let Some(ui) = self.virtual_controls.as_mut()
        {
            if ui.sync_geometry(overlay.snapshot) {
                overlay.ctx.request_redraw(window);
            }
        }
        if let Some(editor) = self.package_editor.as_mut()
            && editor.sync_overlay_snapshot(overlay.snapshot)
        {
            overlay.ctx.request_redraw(window);
        }
        if let Some(lab) = self.compatibility_lab.as_mut()
            && lab.sync_overlay_snapshot(overlay.snapshot)
        {
            overlay.ctx.request_redraw(window);
        }
        if self.state.section == Section::Settings
            && matches!(
                self.settings_route,
                SettingsRoute::Full | SettingsRoute::PcEngine
            )
            && self.settings_ui.sync_overlay_snapshot(overlay.snapshot)
        {
            overlay.ctx.request_redraw(window);
        }
        if self.state.section == Section::Home
            && self.home.sync_overlay_snapshot(overlay.snapshot)
        {
            overlay.ctx.request_redraw(window);
        }
        if let Some(official_games) = self.official_games.as_mut()
            && official_games.sync_overlay_snapshot(overlay.snapshot)
        {
            overlay.ctx.request_redraw(window);
        }
        let close = if let Some(browser) = self.browser.as_mut() {
            browser.sync_host(window, overlay.snapshot, overlay.ctx)
        } else {
            false
        };
        if close {
            if let Some(mut browser) = self.browser.take() {
                browser.dispose(window, overlay.ctx);
            }
            overlay.ctx.request_redraw(window);
        }
    }

    fn theme(&self, _window: WindowId) -> ThemeConfig {
        self.theme_config()
    }
}

fn icon(key: &str, icon: MaterialIcon) -> View {
    View::new(
        key,
        Widget::Icon {
            icon,
            size: 18.0,
            color: ColorRole::OnSurfaceVariant,
        },
    )
}

fn section_index(section: Section) -> usize {
    match section {
        Section::Home => 0,
        Section::Projects => 1,
        Section::Resources => 2,
        Section::Settings => 3,
    }
}

fn index_to_section(index: usize) -> Section {
    match index {
        0 => Section::Home,
        1 => Section::Projects,
        2 => Section::Resources,
        _ => Section::Settings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        resource_catalog_service::CatalogService,
        resource_settings::ResourceSettingsController,
        state::{AppSettings, AppState},
        virtual_controls::VirtualControlStore,
        virtual_controls_ui::VirtualControlsUi,
    };
    use serde_json::{Value, json};
    use std::{
        path::{Path, PathBuf},
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };

    fn launcher(reduce_motion: bool) -> (LauncherApp, PathBuf) {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("test clock after epoch")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "gamelauncher-frame-nav-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).expect("create isolated settings root");
        let state = AppState {
            section: Section::Home,
            search: String::new(),
            game_path: String::new(),
            games: Vec::new(),
            selected_game_path: None,
            resource_query: String::new(),
            resource_category: 0,
            settings: AppSettings {
                dark: false,
                reduce_motion,
                text_scale: 1.0,
                ..AppSettings::default()
            },
            resource_settings: ResourceSettingsController::new(root.clone()),
            status: String::new(),
            launch_notice: None,
            library_path: root.join("library.json"),
        };
        (LauncherApp::new(state), root)
    }

    fn cleanup(root: &Path) {
        let _ = std::fs::remove_dir_all(root);
    }

    fn timing(elapsed_ms: u64, reduce_motion: bool) -> FrameTiming {
        let elapsed = Duration::from_millis(elapsed_ms);
        FrameTiming {
            elapsed,
            wall_elapsed: elapsed,
            interval: Duration::from_millis(16),
            reduce_motion,
        }
    }

    fn settle_frames(
        app: &mut LauncherApp,
        window: WindowId,
        ctx: &mut AppContext,
        reduce_motion: bool,
        busy: impl Fn(&LauncherApp) -> bool,
        what: &str,
    ) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let step = app.advance_frame(window, timing(16, reduce_motion), ctx);
            if !busy(app) && step.next_frame == FrameRequest::Wait {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{what} did not settle within 10s"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn find_view<'a>(root: &'a View, key: &str) -> Option<&'a View> {
        if root.key == key {
            return Some(root);
        }
        root.children.iter().find_map(|child| find_view(child, key))
    }

    fn contains_text_containing(root: &View, needle: &str) -> bool {
        matches!(&root.widget, Widget::Text { text, .. } if text.contains(needle))
            || root
                .children
                .iter()
                .any(|child| contains_text_containing(child, needle))
    }

    fn destination_label<'a>(root: &'a View, destination: &str) -> &'a View {
        let key = format!("gamelauncher.navigation:rail-label:destination.{destination}");
        find_view(root, &key).unwrap_or_else(|| panic!("missing destination label {key}"))
    }

    fn destination_blend(root: &View, destination: &str) -> Option<f32> {
        destination_label(root, destination)
            .text_format
            .as_ref()
            .and_then(|format| format.color_blend.map(|(_, weight)| weight))
    }

    fn select_projects(app: &mut LauncherApp, ctx: &mut AppContext, window: WindowId) -> View {
        let key = app
            .navigation
            .view
            .destination_key("destination.projects", false);
        app.update(window, Command::Click { key }, ctx)
            .expect("destination update succeeds")
            .expect("destination selection re-renders")
    }

    #[test]
    fn full_settings_entry_opens_shared_settings_pc_engine_and_back_restores_parent() {
        let (mut app, root) = launcher(true);
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        let _ = app.view(window, &mut ctx);
        app.state.section = Section::Settings;
        let full = app
            .update(
                window,
                Command::Click {
                    key: "settings.full.open".into(),
                },
                &mut ctx,
            )
            .expect("open full settings succeeds")
            .expect("full settings renders");
        assert!(find_view(&full, "settings.field.display.vsync/trigger").is_some());
        assert!(find_view(&full, "display.screen_adaptive.switch").is_some());

        let pc = app
            .update(
                window,
                Command::Click {
                    key: "settings.pc-engine.open.open".into(),
                },
                &mut ctx,
            )
            .expect("open PC engine succeeds")
            .expect("PC engine renders");
        assert!(find_view(&pc, "pc.field.launch_path").is_some());
        assert!(find_view(&pc, "pc.general.soft-keyboard").is_some());

        let parent = app
            .update(window, Command::Back, &mut ctx)
            .expect("PC engine back succeeds")
            .expect("full settings restored");
        assert!(find_view(&parent, "settings.field.display.vsync/trigger").is_some());

        let root_view = app
            .update(window, Command::Back, &mut ctx)
            .expect("full settings back succeeds")
            .expect("runtime settings root restored");
        assert!(find_view(&root_view, "settings.full.open").is_some());
        cleanup(&root);
    }

    #[test]
    fn pc_file_manager_route_renders_real_listing_and_back_restores_settings() {
        let (mut app, root) = launcher(true);
        let prefix = root.join("prefix");
        std::fs::create_dir_all(prefix.join("Folder")).unwrap();
        std::fs::write(prefix.join("note.txt"), b"hello").unwrap();
        app.state.section = Section::Settings;
        app.settings_route = SettingsRoute::PcEngine;
        app.pc_files = Some(PcEngineFileManagerUi::new(PcEngineFileService::new(
            &prefix,
        )));
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        let page = app.view(window, &mut ctx);
        assert!(find_view(&page, "pc-files-header").is_some());
        assert!(find_view(&page, "pc-files-create-dir").is_some());
        assert!(find_view(&page, "pc-files-row-0").is_some());
        assert!(find_view(&page, "pc-files-row-1").is_some());

        let restored = app
            .update(window, Command::Back, &mut ctx)
            .expect("file manager back succeeds")
            .expect("PC settings restored");
        assert!(app.pc_files.is_none());
        assert_eq!(app.settings_route, SettingsRoute::PcEngine);
        assert!(find_view(&restored, "pc-engine-settings.surface").is_some());
        cleanup(&root);
    }

    #[test]
    fn virtual_controls_route_renders_shared_page_and_back_restores_full_settings() {
        let (mut app, root) = launcher(true);
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        app.state.section = Section::Settings;
        app.settings_route = SettingsRoute::Full;
        app.virtual_controls = Some(VirtualControlsUi::with_store(VirtualControlStore::at(
            root.join("virtual-controls"),
        )));
        app.settings_route = SettingsRoute::VirtualControls;
        let view = app.view(window, &mut ctx);
        assert!(find_view(&view, "virtual-controls.header").is_some());
        assert!(find_view(&view, "virtual-controls.profile.default.summary").is_some());
        assert!(find_view(&view, "virtual-controls.create").is_some());
        assert!(find_view(&view, "virtual-controls.import").is_some());

        let restored = app
            .update(window, Command::Back, &mut ctx)
            .expect("virtual controls back succeeds")
            .expect("full settings restored");
        assert_eq!(app.settings_route, SettingsRoute::Full);
        assert!(app.virtual_controls.is_none());
        assert!(find_view(&restored, "settings.field.display.vsync/trigger").is_some());
        cleanup(&root);
    }

    #[test]
    fn projects_opens_compatibility_lab_page_and_back_restores_projects() {
        let (mut app, root) = launcher(true);
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        let _ = app.view(window, &mut ctx);
        let _ = select_projects(&mut app, &mut ctx, window);
        let opened = app
            .update(
                window,
                Command::Click {
                    key: "open-compatibility-lab".into(),
                },
                &mut ctx,
            )
            .expect("open compatibility lab succeeds")
            .expect("compatibility lab renders");
        assert!(find_view(&opened, "compatibility-lab-header").is_some());
        assert!(find_view(&opened, "compatibility-lab-engine-dropdown/trigger").is_some());
        assert!(find_view(&opened, "compatibility-lab-check-runtime").is_some());
        assert!(find_view(&opened, "compatibility-lab-empty").is_some());
        let restored = app
            .update(window, Command::Back, &mut ctx)
            .expect("compatibility lab back succeeds")
            .expect("projects page restored");
        assert_eq!(app.state.section, Section::Projects);
        assert!(app.compatibility_lab.is_none());
        assert!(find_view(&restored, "gamelauncher.navigation").is_some());
        cleanup(&root);
    }

    #[test]
    fn projects_and_home_open_package_editor_and_back_restores_section() {
        let (mut app, root) = launcher(true);
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        let _ = app.view(window, &mut ctx);
        let _ = select_projects(&mut app, &mut ctx, window);
        let project_editor = app
            .update(
                window,
                Command::Click {
                    key: "projects-package-game".into(),
                },
                &mut ctx,
            )
            .expect("open package editor from projects succeeds")
            .expect("package editor renders");
        assert!(find_view(&project_editor, "package-editor-header").is_some());
        assert!(find_view(&project_editor, "package-editor-submit").is_some());
        let _ = app
            .update(window, Command::Back, &mut ctx)
            .expect("close package editor succeeds")
            .expect("projects restored");
        assert!(app.package_editor.is_none());
        assert_eq!(app.state.section, Section::Projects);

        app.state.section = Section::Home;
        let _ = app.render();
        let home_editor = app
            .update(
                window,
                Command::Click {
                    key: "top-package-game".into(),
                },
                &mut ctx,
            )
            .expect("open package editor from home succeeds")
            .expect("package editor renders from home");
        assert!(find_view(&home_editor, "package-editor-header").is_some());
        let _ = app.update(window, Command::Back, &mut ctx);
        assert!(app.package_editor.is_none());
        cleanup(&root);
    }

    #[test]
    fn home_opens_ai_workbench_and_back_restores_home() {
        let (mut app, root) = launcher(true);
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        let _ = app.view(window, &mut ctx);
        let opened = app
            .update(
                window,
                Command::Click {
                    key: "top-ai-workbench".into(),
                },
                &mut ctx,
            )
            .expect("open AI workbench succeeds")
            .expect("AI workbench renders");
        assert!(find_view(&opened, "ai-workbench-header").is_some());
        assert!(find_view(&opened, "ai-config-open").is_some());
        assert!(find_view(&opened, "ai-workbench-message").is_some());
        let restored = app
            .update(window, Command::Back, &mut ctx)
            .expect("AI workbench back succeeds")
            .expect("home restored");
        assert!(app.ai_workbench.is_none());
        assert!(find_view(&restored, "home.top-bar").is_some());
        cleanup(&root);
    }

    #[test]
    fn advance_frame_uses_platform_timing_and_stops_requesting_frames() {
        let (mut app, root) = launcher(false);
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        let _ = app.view(window, &mut ctx);

        let updated = select_projects(&mut app, &mut ctx, window);
        assert!(
            app.navigation.view.is_animating(),
            "selection update must start the shared navigation transition"
        );
        assert_eq!(
            destination_blend(&updated, "projects"),
            None,
            "rendering the update result must not advance animation time"
        );
        let redrawn = app.view(window, &mut ctx);
        assert_eq!(
            destination_blend(&redrawn, "projects"),
            None,
            "an idle render must not inject a fixed 16 ms step"
        );
        assert!(app.navigation.view.is_animating());

        let mut weights = Vec::new();
        let mut requests = Vec::new();
        let mut latest = redrawn;
        for _ in 0..120 {
            let step = app.advance_frame(window, timing(16, false), &mut ctx);
            requests.push(step.next_frame);
            if let Some(view) = step.view {
                weights.push(destination_blend(&view, "projects"));
                latest = view;
            }
            if step.next_frame == FrameRequest::Wait && !app.navigation.view.is_animating() {
                break;
            }
        }

        assert!(
            !app.navigation.view.is_animating(),
            "navigation must settle from real frame timing"
        );
        let first = weights
            .first()
            .and_then(|weight| *weight)
            .expect("the first presented frame must show an intermediate selection blend");
        assert!(
            first > 0.0 && first < 1.0,
            "first frame selection blend should be between the endpoints, got {first}"
        );
        assert_eq!(
            weights.last().copied(),
            Some(None),
            "the settled destination uses its final color without a blend"
        );
        let wait_index = requests
            .iter()
            .position(|request| *request == FrameRequest::Wait)
            .expect("animation must stop requesting frames");
        assert!(
            requests[..wait_index]
                .iter()
                .all(|request| *request == FrameRequest::After(Duration::from_millis(16)))
        );
        assert!(
            requests[wait_index..]
                .iter()
                .all(|request| *request == FrameRequest::Wait)
        );
        assert_eq!(destination_blend(&latest, "projects"), None);
        assert!(matches!(
            &destination_label(&latest, "projects").widget,
            Widget::Text {
                color: ColorRole::Primary,
                ..
            }
        ));

        let idle = app.advance_frame(window, timing(16, false), &mut ctx);
        assert!(idle.view.is_none(), "idle hook must not rebuild the root");
        assert_eq!(idle.next_frame, FrameRequest::Wait);
        cleanup(&root);
    }

    #[test]
    fn reduced_motion_settles_update_output_and_mid_animation_switch() {
        let (mut reduced, root) = launcher(true);
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        let _ = reduced.view(window, &mut ctx);
        let updated = select_projects(&mut reduced, &mut ctx, window);
        assert!(
            !reduced.navigation.view.is_animating(),
            "reduced motion snaps the destination change during update rendering"
        );
        assert_eq!(destination_blend(&updated, "projects"), None);
        assert!(matches!(
            &destination_label(&updated, "projects").widget,
            Widget::Text {
                color: ColorRole::Primary,
                ..
            }
        ));
        let step = reduced.advance_frame(window, timing(16, true), &mut ctx);
        assert!(step.view.is_none());
        assert_eq!(step.next_frame, FrameRequest::Wait);
        cleanup(&root);

        let (mut app, root) = launcher(false);
        let _ = app.view(window, &mut ctx);
        let _ = select_projects(&mut app, &mut ctx, window);
        let first = app.advance_frame(window, timing(16, false), &mut ctx);
        let first_view = first.view.expect("standard motion advances on a frame");
        let first_blend =
            destination_blend(&first_view, "projects").expect("standard motion was mid-transition");
        assert!(first_blend > 0.0 && first_blend < 1.0);
        assert_eq!(
            first.next_frame,
            FrameRequest::After(Duration::from_millis(16))
        );

        app.state.settings.reduce_motion = true;
        let snapped = app.advance_frame(window, timing(16, true), &mut ctx);
        assert_eq!(snapped.next_frame, FrameRequest::Wait);
        assert!(
            !app.navigation.view.is_animating(),
            "reduced motion arriving mid-animation must settle immediately"
        );
        let snapped_view = snapped.view.expect("settling frame repaints final state");
        assert_eq!(destination_blend(&snapped_view, "projects"), None);
        let idle = app.advance_frame(window, timing(16, true), &mut ctx);
        assert!(idle.view.is_none());
        assert_eq!(idle.next_frame, FrameRequest::Wait);
        cleanup(&root);
    }

    #[test]
    fn resource_settings_page_transition_is_driven_by_frame_hook() {
        let (mut app, root) = launcher(false);
        app.state.section = Section::Settings;
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        let _ = app.view(window, &mut ctx);

        let opened = app
            .update(
                window,
                Command::Click {
                    key: "settings.resource-search.open".into(),
                },
                &mut ctx,
            )
            .expect("opening resource settings succeeds")
            .expect("route change re-renders");
        assert!(find_view(&opened, "resource-search.surface").is_some());

        let tab = app
            .update(
                window,
                Command::Click {
                    key: "gamelauncher.resource-search-categories:category:authorization".into(),
                },
                &mut ctx,
            )
            .expect("category click succeeds")
            .expect("category change re-renders");
        assert!(find_view(&tab, "resource-search.surface").is_some());
        assert!(
            app.resource_ui.is_animating(),
            "standard motion keeps the settings category transition active"
        );
        let first = app.advance_frame(window, timing(16, false), &mut ctx);
        assert!(first.view.is_some());
        assert_eq!(
            first.next_frame,
            FrameRequest::After(Duration::from_millis(16))
        );
        let mut frames = 1;
        loop {
            let step = app.advance_frame(window, timing(16, false), &mut ctx);
            if step.next_frame == FrameRequest::Wait {
                assert!(!app.resource_ui.is_animating());
                assert!(step.view.is_some());
                break;
            }
            assert_eq!(
                step.next_frame,
                FrameRequest::After(Duration::from_millis(16))
            );
            assert!(step.view.is_some());
            frames += 1;
            assert!(frames < 200, "settings transition must finish");
        }
        let idle = app.advance_frame(window, timing(16, false), &mut ctx);
        assert!(idle.view.is_none());
        assert_eq!(idle.next_frame, FrameRequest::Wait);
        cleanup(&root);
    }

    #[test]
    fn settings_engine_status_dialog_opens_over_runtime_page_and_close_restores_it() {
        let (mut app, root) = launcher(true);
        app.state.section = Section::Settings;
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        let _ = app.view(window, &mut ctx);

        let opened = app
            .update(
                window,
                Command::Click {
                    key: "settings.engine-status.open".into(),
                },
                &mut ctx,
            )
            .expect("opening engine status succeeds")
            .expect("dialog opening re-renders");
        assert!(app.engine_status.is_some());
        assert!(find_view(&opened, "engine-status-dialog/dialog").is_some());
        assert!(find_view(&opened, "engine-status-scroll").is_some());

        let closed = app
            .update(
                window,
                Command::Click {
                    key: "engine-status-close".into(),
                },
                &mut ctx,
            )
            .expect("closing engine status succeeds")
            .expect("dialog close re-renders");
        assert!(app.engine_status.is_none());
        assert!(find_view(&closed, "engine-status-dialog/dialog").is_none());
        assert!(find_view(&closed, "runtime-page-header").is_some());
        cleanup(&root);
    }

    #[test]
    fn resources_destination_collects_native_results_through_frame_hook() {
        let (mut app, root) = launcher(false);
        app.resources = ResourcesController::with_service(CatalogService::from_fn(|raw| {
            let request: Value = serde_json::from_str(raw).expect("request JSON");
            match request["method"].as_str().unwrap_or_default() {
                "catalog.providers" => json!({"ok": true, "error": null, "result": {"providers": [
                    {"id": "nextmoe", "label": "NextMoe", "home": "https://www.kungal.com/"}
                ]}})
                .to_string(),
                "search.sources" => {
                    json!({"ok": true, "error": null, "result": {"sources": []}}).to_string()
                }
                "catalog.list" => json!({"ok": true, "error": null, "result": {
                    "provider": "nextmoe", "query": "", "page": 1, "limit": 30, "hasMore": false,
                    "items": [{"id": "86", "provider": "nextmoe", "title": "Frame Work",
                               "coverUrl": "", "sourceUrl": ""}]
                }})
                .to_string(),
                other => panic!("unexpected method {other}"),
            }
        }));
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        let _ = app.view(window, &mut ctx);
        let key = app
            .navigation
            .view
            .destination_key("destination.resources", false);
        let view = app
            .update(window, Command::Click { key }, &mut ctx)
            .expect("resource destination succeeds")
            .expect("resource destination renders");
        assert!(find_view(&view, "resources.surface").is_some());
        assert!(app.resources.is_busy());
        let mut saw_render = false;
        let mut finished = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let step = app.advance_frame(window, timing(16, false), &mut ctx);
            saw_render |= step.view.is_some();
            if !app.resources.is_busy() && step.next_frame == FrameRequest::Wait {
                finished = true;
                break;
            }
            assert_eq!(
                step.next_frame,
                FrameRequest::After(Duration::from_millis(16))
            );
            assert!(
                Instant::now() < deadline,
                "resource catalogue frames did not settle"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(saw_render && finished);
        assert_eq!(app.resources.records()[0].title, "Frame Work");
        let view = app.render();
        assert!(find_view(&view, "resource-card-nextmoe-86").is_some());
        cleanup(&root);
    }

    #[test]
    fn resource_card_opens_full_route_and_back_restores_the_catalogue() {
        let (mut app, root) = launcher(false);
        app.resources = ResourcesController::with_service(CatalogService::from_fn(|raw| {
            let request: Value = serde_json::from_str(raw).expect("request JSON");
            match request["method"].as_str().unwrap_or_default() {
                "catalog.providers" => json!({"ok": true, "error": null, "result": {"providers": [
                    {"id": "nextmoe", "label": "NextMoe", "home": "https://www.kungal.com/"}
                ]}}).to_string(),
                "search.sources" => json!({"ok": true, "error": null, "result": {"sources": []}}).to_string(),
                "catalog.list" => json!({"ok": true, "error": null, "result": {
                    "provider": "nextmoe", "query": "", "page": 1, "limit": 30, "hasMore": false,
                    "items": [{"id": "86", "provider": "nextmoe", "title": "Route Work",
                               "coverUrl": "", "sourceUrl": ""}]
                }}).to_string(),
                "catalog.detail" => json!({"ok": true, "error": null, "result": {
                    "id": "86", "provider": "nextmoe", "title": "Route Work",
                    "coverUrl": "", "sourceUrl": "", "description": "来源详情简介"
                }}).to_string(),
                "search.start" => json!({"ok": true, "error": null, "result": {"jobId": 12, "queries": ["Route Work"]}}).to_string(),
                "search.poll" => json!({"ok": true, "error": null, "result": {
                    "job_id": 12, "queries": ["Route Work"], "status": "completed",
                    "total": 0, "completed": 0, "results": [], "source_revisions": {}
                }}).to_string(),
                "search.release" => json!({"ok": true, "error": null, "result": {"jobId": 12}}).to_string(),
                other => panic!("unexpected method {other}"),
            }
        }));
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        let _ = app.view(window, &mut ctx);
        let key = app
            .navigation
            .view
            .destination_key("destination.resources", false);
        let _ = app
            .update(window, Command::Click { key }, &mut ctx)
            .expect("resource destination succeeds");
        settle_frames(
            &mut app,
            window,
            &mut ctx,
            false,
            |app| app.resources.is_busy(),
            "resource catalogue",
        );
        let view = app
            .update(
                window,
                Command::Click {
                    key: "resource-card-nextmoe-86".into(),
                },
                &mut ctx,
            )
            .expect("card click succeeds")
            .expect("detail route renders");
        assert!(find_view(&view, "resource-detail-page").is_some());
        assert!(find_view(&view, "gamelauncher.navigation").is_none());
        assert!(app.resource_detail.is_some());
        settle_frames(
            &mut app,
            window,
            &mut ctx,
            false,
            |app| {
                app.resource_detail
                    .as_ref()
                    .is_some_and(ResourceDetailUi::is_busy)
            },
            "resource detail",
        );
        let view = app.render();
        assert!(find_view(&view, "resource-detail-title").is_some());
        assert!(find_view(&view, "resource-detail-description-preview").is_some());
        let view = app
            .update(window, Command::Back, &mut ctx)
            .expect("back succeeds")
            .expect("catalogue restored");
        assert!(find_view(&view, "resources.surface").is_some());
        assert!(find_view(&view, "resource-card-nextmoe-86").is_some());
        assert!(app.resource_detail.is_none());
        cleanup(&root);
    }

    #[test]
    fn downloads_action_opens_the_native_queue_and_back_restores_resources() {
        let (mut app, root) = launcher(false);
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        let _ = app.view(window, &mut ctx);
        app.state.section = Section::Resources;
        app.resources = ResourcesController::with_service(CatalogService::from_fn(|raw| {
            let request: Value = serde_json::from_str(raw).expect("request JSON");
            match request["method"].as_str().unwrap_or_default() {
                "browser.download.list" => json!({
                    "ok": true,
                    "error": null,
                    "result": { "total": 0, "tasks": [] }
                })
                .to_string(),
                other => panic!("unexpected method {other}"),
            }
        }));
        let resources = app.render();
        let action = find_view(&resources, "resources-downloads").expect("downloads action");
        assert!(!action.disabled);

        let opened = app
            .update(
                window,
                Command::Click {
                    key: "resources-downloads".into(),
                },
                &mut ctx,
            )
            .expect("downloads action succeeds")
            .expect("downloads page renders");
        assert!(find_view(&opened, "downloads-page").is_some());
        assert!(find_view(&opened, "gamelauncher.navigation").is_none());

        let mut finished = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let step = app.advance_frame(window, timing(16, false), &mut ctx);
            if !app
                .downloads
                .as_ref()
                .is_some_and(DownloadManagerUi::is_busy)
                && step.next_frame == FrameRequest::Wait
            {
                finished = true;
                break;
            }
            assert!(Instant::now() < deadline, "download queue did not settle");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(finished);
        let view = app.render();
        assert!(find_view(&view, "downloads-empty").is_some());

        let view = app
            .update(window, Command::Back, &mut ctx)
            .expect("back succeeds")
            .expect("resources restore");
        assert!(find_view(&view, "resources.surface").is_some());
        assert!(app.downloads.is_none());
        cleanup(&root);
    }

    #[test]
    fn projects_package_history_action_opens_empty_route_and_back_restores_projects() {
        let (mut app, root) = launcher(true);
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        app.state.section = Section::Projects;
        let projects = app.view(window, &mut ctx);
        let action = find_view(&projects, "open-package-history").expect("history action");
        assert!(!action.disabled);

        let opened = app
            .update(
                window,
                Command::Click {
                    key: "open-package-history".into(),
                },
                &mut ctx,
            )
            .expect("open history succeeds")
            .expect("history page renders");
        assert!(find_view(&opened, "package-history-empty").is_some());
        assert!(find_view(&opened, "gamelauncher.navigation").is_none());

        let restored = app
            .update(window, Command::Back, &mut ctx)
            .expect("back succeeds")
            .expect("projects restore");
        assert!(find_view(&restored, "projects.page").is_some());
        assert!(app.package_history.is_none());
        cleanup(&root);
    }

    struct AppOfficialTransport;

    impl crate::official_game_catalog::OfficialGameReleaseTransport for AppOfficialTransport {
        fn fetch_repository_info(
            &self,
            _source: &crate::official_game_catalog::OfficialGameSource,
        ) -> Result<
            crate::official_game_catalog::OfficialGameSourceInfo,
            crate::official_game_catalog::OfficialGameCatalogError,
        > {
            Ok(crate::official_game_catalog::OfficialGameSourceInfo::default())
        }

        fn fetch_latest_release(
            &self,
            source: &crate::official_game_catalog::OfficialGameSource,
        ) -> Result<
            Option<crate::official_game_catalog::OfficialGameRelease>,
            crate::official_game_catalog::OfficialGameCatalogError,
        > {
            crate::official_game_catalog::OfficialGameReleaseParser::parse_release(
                source,
                &json!({
                    "tag_name": "v1.0",
                    "html_url": "https://github.com/SuperTux/supertux/releases/tag/v1.0",
                    "assets": [{
                        "name": "supertux-Windows-x64.zip",
                        "size": 2048,
                        "browser_download_url": "https://github.com/SuperTux/supertux/releases/download/v1.0/supertux-Windows-x64.zip"
                    }]
                }),
            )
            .map(Some)
        }
    }

    #[test]
    fn official_games_route_renders_shared_catalogue_and_back_restores_home() {
        let (mut app, root) = launcher(true);
        let mut sources =
            crate::official_game_catalog::OfficialGameCatalogService::default_sources();
        sources.truncate(1);
        let catalog = std::sync::Arc::new(
            crate::official_game_catalog::OfficialGameCatalogService::with_transport(
                std::sync::Arc::new(AppOfficialTransport),
                sources,
            ),
        );
        let downloads = std::sync::Arc::new(
            crate::official_game_download::OfficialGameDownloadService::with_root(
                root.join("official"),
            ),
        );
        app.official_games = Some(crate::official_games_ui::OfficialGamesUi::with_services(
            catalog, downloads, true,
        ));
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        let first = app.view(window, &mut ctx);
        assert!(find_view(&first, "official-games.page").is_some());
        assert!(find_view(&first, "official-games.master-detail").is_some());
        settle_frames(
            &mut app,
            window,
            &mut ctx,
            true,
            |app| {
                app.official_games
                    .as_ref()
                    .is_some_and(crate::official_games_ui::OfficialGamesUi::is_busy)
            },
            "official games catalogue",
        );
        let loaded = app.render();
        assert!(find_view(&loaded, "official-games-source-supertux").is_some());

        let selected = app
            .update(
                window,
                Command::Click {
                    key: "official-games-source-supertux".into(),
                },
                &mut ctx,
            )
            .expect("source selection succeeds")
            .expect("source selection re-renders");
        assert!(find_view(&selected, "official-games.detail.surface").is_some());
        settle_frames(
            &mut app,
            window,
            &mut ctx,
            true,
            |app| {
                app.official_games
                    .as_ref()
                    .is_some_and(crate::official_games_ui::OfficialGamesUi::is_busy)
            },
            "official games catalogue",
        );
        let detail = app.render();
        assert!(find_view(&detail, "official-games.detail").is_some());
        assert!(find_view(&detail, "official-games-asset-supertux-Windows-x64.zip").is_some());
        assert!(find_view(&detail, "official-games-download-supertux-Windows-x64.zip").is_some());

        let restored = app
            .update(window, Command::Back, &mut ctx)
            .expect("back succeeds")
            .expect("home restores");
        assert!(find_view(&restored, "home.top-bar").is_some());
        assert!(app.official_games.is_none());
        cleanup(&root);
    }

    #[test]
    fn game_launch_intercepts_top_and_legacy_commands_and_returns_to_library() {
        let (mut app, root) = launcher(true);
        let missing = root.join("missing-game.exe");
        let path = missing.to_string_lossy().into_owned();
        app.state.games.push(GameEntry {
            title: "Missing".into(),
            path: path.clone(),
            ..GameEntry::default()
        });
        app.state.selected_game_path = Some(path);
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        let home = app.view(window, &mut ctx);
        assert!(find_view(&home, "top-launch-game").is_some());

        let launched = app
            .update(
                window,
                Command::Click {
                    key: "top-launch-game".into(),
                },
                &mut ctx,
            )
            .expect("launch command succeeds")
            .expect("launch surface renders");
        assert!(find_view(&launched, "game-launch-surface").is_some());
        assert!(find_view(&launched, "gamelauncher.navigation").is_none());
        assert!(app.game_launch.is_some());
        assert!(find_view(&launched, "game-launch-error").is_some());
        assert!(
            contains_text_containing(&launched, "找不到游戏启动文件"),
            "real OS error is shown"
        );

        let duplicate = app
            .update(
                window,
                Command::Click {
                    key: "top-launch-game".into(),
                },
                &mut ctx,
            )
            .expect("duplicate command is accepted");
        assert!(duplicate.is_none(), "active launch surface owns commands");
        assert!(app.game_launch.is_some());

        let returned = app
            .update(
                window,
                Command::Click {
                    key: "game-launch-back".into(),
                },
                &mut ctx,
            )
            .expect("back succeeds")
            .expect("library restores");
        assert!(app.game_launch.is_none());
        assert!(find_view(&returned, "home.top-bar").is_some());

        let legacy = app
            .update(
                window,
                Command::Click {
                    key: "home.launch.0".into(),
                },
                &mut ctx,
            )
            .expect("legacy launch command succeeds")
            .expect("legacy launch uses the same surface");
        assert!(find_view(&legacy, "game-launch-surface").is_some());
        let _ = app
            .update(window, Command::Back, &mut ctx)
            .expect("system back closes launch surface")
            .expect("library restores after system back");
        assert!(app.game_launch.is_none());
        cleanup(&root);
    }
}
