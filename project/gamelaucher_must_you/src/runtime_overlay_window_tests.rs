use super::*;

#[test]
fn overlay_arguments_require_flag_and_parse_session_fields() {
    assert!(parse_overlay_info(["gamelaucher_must_you.exe".to_owned()]).is_none());
    let info = parse_overlay_info([
        "gamelaucher_must_you.exe",
        OVERLAY_MODE_FLAG,
        "--overlay-game-pid",
        "42",
        "--overlay-game-window",
        "12345",
        "--overlay-game-title",
        "Fixture",
        "--overlay-launcher-pid",
        "7",
    ])
    .expect("overlay flag");
    assert_eq!(info.process_id, 42);
    assert_eq!(info.game_window, 12345);
    assert_eq!(info.title, "Fixture");
    assert_eq!(info.launcher_process_id, 7);
}

#[test]
fn flutter_session_arguments_parse_and_apply_to_overlay_settings() {
    let info = parse_overlay_info([
        "gamelaucher_must_you.exe",
        OVERLAY_MODE_FLAG,
        "--overlay-title",
        "Runtime Contract",
        "--overlay-engine-id",
        "krkr",
        "--overlay-engine-label",
        "Kirikiri",
        "--overlay-process-id",
        "42",
        "--overlay-launcher-process-id",
        "7",
        "--overlay-icon-path",
        "C:/fixture/icon.png",
        "--overlay-hud-enabled",
        "1",
        "--overlay-hud-style",
        "detailed",
        "--overlay-hud-opacity",
        "0.61",
        "--overlay-auto-fullscreen-enabled",
        "1",
        "--overlay-runtime-menu-dock-side",
        "left",
        "--overlay-runtime-sidebar-enabled",
        "0",
        "--overlay-runtime-sidebar-width",
        "388",
        "--overlay-runtime-sidebar-opacity",
        "0.81",
        "--overlay-floating-ball-icon-mode",
        "gamepad",
        "--overlay-virtual-controls-enabled",
        "1",
        "--overlay-virtual-controls-layout",
        "galgame",
        "--overlay-virtual-controls-opacity",
        "0.71",
        "--overlay-virtual-controls-scale",
        "1.2",
        "--overlay-virtual-controls-safe-margin",
        "24",
        "--overlay-virtual-controls-handedness",
        "left",
        "--overlay-virtual-controls-haptic-feedback-enabled",
        "0",
        "--overlay-virtual-controls-dpad-anchor",
        "0.125,0.750",
        "--overlay-touch-mode",
        "gesture",
        "--overlay-touch-sensitivity",
        "1.4",
        "--overlay-touch-dead-zone",
        "6.5",
        "--overlay-touch-haptic-feedback-enabled",
        "0",
        "--overlay-upscale-mode",
        "lanczos2",
        "--overlay-upscale-sharpness",
        "0.7",
        "--overlay-frame-interpolation-mode",
        "motion-adaptive",
    ])
    .expect("overlay arguments");
    assert_eq!(info.title, "Runtime Contract");
    assert_eq!(info.engine_id, "krkr");
    assert_eq!(info.process_id, 42);
    assert_eq!(info.launcher_process_id, 7);
    assert_eq!(info.icon_path.as_deref(), Some("C:/fixture/icon.png"));
    assert!(info.runtime_arguments_present);
    assert_eq!(info.hud_style, "detailed");
    assert!((info.hud_opacity - 0.61).abs() < 1e-9);
    assert!(info.auto_fullscreen_enabled);
    let state = RuntimeOverlayState::with_settings(
        info,
        crate::state::AppSettings::default(),
    );
    assert_eq!(state.hud_style, "detailed");
    assert!(state.hud_enabled);
    assert_eq!(state.settings.runtime_menu_dock_side, "left");
    assert!(!state.settings.runtime_side_bar_enabled);
    assert_eq!(state.settings.runtime_side_bar_width, 388.0);
    assert_eq!(state.settings.floating_ball_icon_mode, "gamepad");
    assert!(state.settings.virtual_controls_enabled);
    assert_eq!(state.settings.virtual_controls_layout, "galgame");
    assert_eq!(state.settings.virtual_controls_handedness, "left");
    assert!(!state.settings.virtual_controls_haptic_feedback_enabled);
    assert_eq!(state.settings.virtual_controls_dpad_anchor_x, 0.125);
    assert_eq!(state.settings.virtual_controls_dpad_anchor_y, 0.750);
    assert_eq!(state.settings.touch_mode, "gesture");
    assert_eq!(state.settings.touch_sensitivity, 1.4);
    assert_eq!(state.settings.touch_dead_zone, 6.5);
    assert!(!state.settings.touch_haptic_feedback_enabled);
    assert_eq!(state.settings.upscale_mode, "lanczos2");
    assert_eq!(state.settings.upscale_sharpness_percent, 70);
    assert_eq!(state.settings.frame_interpolation_mode, "motion-adaptive");
}
