#![windows_subsystem = "windows"]

mod catalog;
mod app;
mod ai_workbench;
mod ai_workbench_ui;
mod browser_ui;
mod clipboard;
mod cover_loader;
mod compatibility_lab;
mod compatibility_lab_ui;
mod download_manager_ui;
mod engine_status;
mod engine_status_ui;
mod game_scanner;
mod game_launch;
mod game_launch_ui;
mod game_source_picker_ui;
mod graphics_pipeline;
mod home_ui;
mod krkr_engine;
mod krkr_runtime;
mod local_cover;
mod metadata_scraper;
mod official_game_catalog;
mod official_game_download;
mod official_games_ui;
mod package_history_ui;
mod package_executor;
mod package_editor;
mod package_editor_ui;
mod pc_engine_settings;
mod pc_engine_file_manager_ui;
mod pc_engine_file_service;
mod resource_guides;
mod resource_guides_ui;
mod resource_detail;
mod resource_detail_search;
mod resource_detail_ui;
mod resource_settings;
mod resource_settings_ui;
mod resource_catalog_service;
mod resources_controller;
mod resources_ui;
mod runtime_overlay;
mod runtime_overlay_widgets;
mod runtime_overlay_launch;
mod runtime_overlay_window;
mod runtime_media_control;
mod runtime_components;
mod runtime_component_manager;
mod runtime_components_ui;
mod scrape_select_ui;
mod settings_model;
mod settings_ui;
mod screen_translation_settings;
mod screen_translation;
mod state;
mod translation_secret_store;
mod translation_connection_controller;
mod ui;
mod virtual_control_macro_editor_ui;
mod virtual_control_macro_runtime;
mod virtual_controls;
mod virtual_controls_ui;
#[cfg(windows)]
mod windows_runtime_targets;
mod windows_engine_launcher;

use rustui::{native::WindowApp, platform::RunOptions};

use crate::state::{AppSettings, AppState};
use crate::app::LauncherApp;
use crate::runtime_overlay_window::{parse_overlay_info, run_runtime_overlay};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if let Some(info) = parse_overlay_info(std::env::args()) {
        run_runtime_overlay(info).map_err(|error| -> Box<dyn std::error::Error> {
            error.into()
        })?;
        return Ok(());
    }
    let settings = AppSettings::load();
    let state = AppState::new(settings);
    LauncherApp::new(state).run(RunOptions::new("Game Launcher", 1280.0, 820.0))?;
    Ok(())
}
