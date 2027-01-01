mod ai_workbench;
mod ai_workbench_ui;
#[cfg(target_os = "android")]
mod android_host;
mod android_package;
mod apk_binary;
mod app;
mod browser_ui;
mod catalog;
mod clipboard;
mod compatibility_lab;
mod compatibility_lab_ui;
mod cover_loader;
mod download_manager_ui;
mod engine_status;
mod engine_status_ui;
mod game_launch;
mod game_launch_ui;
mod game_launcher_layout;
mod game_scanner;
mod game_source_picker_ui;
mod graphics_pipeline;
mod home_ui;
mod krkr_engine;
mod krkr_runtime;
mod local_vision;
#[cfg(all(test, windows))]
#[path = "../../../test/longterm/MustYouModelAcceptance.rs"]
mod model_acceptance;
mod local_cover;
mod metadata_scraper;
mod official_game_catalog;
mod official_game_download;
mod official_games_ui;
mod package_editor;
mod package_editor_ui;
mod package_executor;
mod package_history_ui;
mod pc_engine_asset_catalog;
mod pc_engine_file_manager_ui;
mod pc_engine_file_service;
mod pc_engine_maintenance;
mod pc_engine_settings;
mod platform_launcher;
mod resource_catalog_service;
mod resource_detail;
mod resource_detail_search;
mod resource_detail_ui;
mod resource_guides;
mod resource_guides_ui;
mod resource_settings;
mod resource_settings_ui;
mod resources_controller;
mod resources_ui;
mod runtime_component_manager;
mod runtime_components;
mod runtime_components_ui;
#[cfg(windows)]
mod runtime_media_control;
#[cfg(not(windows))]
#[path = "runtime_media_control_unsupported.rs"]
mod runtime_media_control;
mod runtime_overlay;
mod runtime_overlay_launch;
mod runtime_overlay_widgets;
mod runtime_overlay_window;
mod runtime_packaging_shell;
mod scrape_select_ui;
mod screen_translation;
mod screen_translation_settings;
mod settings_model;
mod settings_ui;
mod state;
mod translation_connection_controller;
mod translation_secret_store;
mod ui;
mod virtual_control_icons;
mod virtual_control_macro_editor_ui;
mod virtual_control_macro_runtime;
mod virtual_controls;
mod virtual_controls_ui;
mod windows_engine_launcher;
#[cfg(windows)]
mod windows_runtime_targets;

use rustui::{native::WindowApp, platform::RunOptions};

use crate::app::LauncherApp;
use crate::state::{AppSettings, AppState};

fn launcher_options() -> RunOptions {
    let options = RunOptions::new("Game Launcher", 1280.0, 820.0);
    #[cfg(windows)]
    let options = options.with_window_chrome();
    #[cfg(feature = "flutter-skia")]
    let options = RunOptions {
        renderer: rustui::platform::RendererKind::Skia,
        ..options
    };
    options
}

pub fn run_desktop() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() == Some(std::ffi::OsStr::new("--package-game")) {
        let path = args.next().ok_or("--package-game 需要编辑器 JSON 文件")?;
        package_executor::run_package_file(std::path::Path::new(&path))?;
        return Ok(());
    }
    #[cfg(windows)]
    if let Some(info) = crate::runtime_overlay_window::parse_overlay_info(std::env::args()) {
        crate::runtime_overlay_window::run_runtime_overlay(info)
            .map_err(|error| -> Box<dyn std::error::Error> { error.into() })?;
        return Ok(());
    }
    let state = AppState::new(AppSettings::load());
    LauncherApp::startup(state).run(launcher_options())?;
    Ok(())
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub fn android_main(android_app: rustui::platform::AndroidApp) {
    if let Err(error) = crate::android_host::install(&android_app) {
        eprintln!("Must You Android platform bridge unavailable: {error}");
        return;
    }
    let state = AppState::new(AppSettings::load());
    if let Err(error) = LauncherApp::startup(state).run_android(android_app, launcher_options()) {
        eprintln!("Must You Android host: {error}");
    }
}
