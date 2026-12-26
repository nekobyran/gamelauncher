//! Runtime overlay command-line session parsing and detached process launch.

use std::process::{Command, Stdio};

use crate::runtime_overlay::{OVERLAY_MODE_FLAG, RuntimeOverlayInfo};

pub fn parse_overlay_info<I, S>(args: I) -> Option<RuntimeOverlayInfo>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let args: Vec<String> = args.into_iter().map(Into::into).collect();
    if !args.iter().any(|argument| argument == OVERLAY_MODE_FLAG) {
        return None;
    }
    let value = |key: &str| {
        args.iter()
            .position(|argument| argument == key)
            .and_then(|index| args.get(index + 1))
            .cloned()
    };
    let any_value = |keys: &[&str]| keys.iter().find_map(|key| value(key));
    let string_value = |key: &str, fallback: &str| {
        value(key)
            .filter(|text| !text.trim().is_empty())
            .unwrap_or_else(|| fallback.to_owned())
    };
    let legacy_string = |keys: &[&str], fallback: &str| {
        any_value(keys)
            .filter(|text| !text.trim().is_empty())
            .unwrap_or_else(|| fallback.to_owned())
    };
    let bool_value = |key: &str, fallback: bool| {
        value(key)
            .map(|text| {
                matches!(
                    text.trim().to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes" | "on"
                )
            })
            .unwrap_or(fallback)
    };
    let double_value = |key: &str, fallback: f64, minimum: f64, maximum: f64| {
        value(key)
            .and_then(|text| text.trim().parse::<f64>().ok())
            .filter(|number| number.is_finite())
            .unwrap_or(fallback)
            .clamp(minimum, maximum)
    };
    let normalized_choice = |key: &str, allowed: &[&str], fallback: &str| {
        value(key)
            .map(|text| text.trim().to_ascii_lowercase())
            .filter(|text| allowed.contains(&text.as_str()))
            .unwrap_or_else(|| fallback.to_owned())
    };
    let mut info = RuntimeOverlayInfo {
        runtime_arguments_present: args.iter().any(|argument| {
            matches!(
                argument.as_str(),
                "--overlay-process-id"
                    | "--overlay-runtime-sidebar-enabled"
                    | "--overlay-virtual-controls-enabled"
                    | "--overlay-title"
            )
        }),
        ..RuntimeOverlayInfo::default()
    };
    info.title = legacy_string(&["--overlay-title", "--overlay-game-title"], &info.title);
    info.engine_id = string_value("--overlay-engine-id", &info.engine_id);
    info.engine_label = string_value("--overlay-engine-label", &info.engine_label);
    info.game_path = string_value("--overlay-game-path", &info.game_path);
    info.executable = string_value("--overlay-executable", &info.executable);
    info.working_directory = string_value("--overlay-working-directory", &info.working_directory);
    info.process_id = any_value(&["--overlay-process-id", "--overlay-game-pid"])
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or_default();
    info.game_window = value("--overlay-game-window")
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or_default();
    info.launcher_process_id =
        any_value(&["--overlay-launcher-process-id", "--overlay-launcher-pid"])
            .and_then(|text| text.trim().parse().ok())
            .unwrap_or_default();
    info.icon_path = value("--overlay-icon-path")
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty());
    info.hud_enabled = bool_value("--overlay-hud-enabled", info.hud_enabled);
    info.hud_style = normalized_choice(
        "--overlay-hud-style",
        &["compact", "detailed"],
        &info.hud_style,
    );
    info.hud_opacity = double_value("--overlay-hud-opacity", info.hud_opacity, 0.45, 1.0);
    info.performance_label = string_value("--overlay-performance-label", &info.performance_label);
    info.display_label = string_value("--overlay-display-label", &info.display_label);
    info.screen_adaptive_enabled = bool_value(
        "--overlay-screen-adaptive-enabled",
        info.screen_adaptive_enabled,
    );
    info.auto_landscape_enabled = bool_value(
        "--overlay-auto-landscape-enabled",
        info.auto_landscape_enabled,
    );
    info.auto_fullscreen_enabled = bool_value(
        "--overlay-auto-fullscreen-enabled",
        info.auto_fullscreen_enabled,
    );
    info.floating_ball_label =
        string_value("--overlay-floating-ball-label", &info.floating_ball_label);
    info.floating_ball_opacity = double_value(
        "--overlay-floating-ball-opacity",
        info.floating_ball_opacity,
        0.45,
        1.0,
    );
    info.floating_ball_scale = double_value(
        "--overlay-floating-ball-scale",
        info.floating_ball_scale,
        0.75,
        1.35,
    );
    info.runtime_menu_dock_side = normalized_choice(
        "--overlay-runtime-menu-dock-side",
        &["right", "left"],
        &info.runtime_menu_dock_side,
    );
    info.runtime_sidebar_enabled = bool_value(
        "--overlay-runtime-sidebar-enabled",
        info.runtime_sidebar_enabled,
    );
    info.runtime_sidebar_width = double_value(
        "--overlay-runtime-sidebar-width",
        info.runtime_sidebar_width,
        260.0,
        420.0,
    );
    info.runtime_sidebar_opacity = double_value(
        "--overlay-runtime-sidebar-opacity",
        info.runtime_sidebar_opacity,
        0.72,
        1.0,
    );
    info.floating_ball_icon_mode = normalized_choice(
        "--overlay-floating-ball-icon-mode",
        &["app-icon", "gamepad"],
        &info.floating_ball_icon_mode,
    );
    info.virtual_controls_label = string_value(
        "--overlay-virtual-controls-label",
        &info.virtual_controls_label,
    );
    info.virtual_controls_enabled = bool_value(
        "--overlay-virtual-controls-enabled",
        info.virtual_controls_enabled,
    );
    info.virtual_controls_layout = string_value(
        "--overlay-virtual-controls-layout",
        &info.virtual_controls_layout,
    );
    info.virtual_controls_opacity = double_value(
        "--overlay-virtual-controls-opacity",
        info.virtual_controls_opacity,
        0.35,
        1.0,
    );
    info.virtual_controls_scale = double_value(
        "--overlay-virtual-controls-scale",
        info.virtual_controls_scale,
        0.75,
        1.35,
    );
    info.virtual_controls_safe_margin = double_value(
        "--overlay-virtual-controls-safe-margin",
        info.virtual_controls_safe_margin,
        8.0,
        48.0,
    );
    info.virtual_controls_handedness = normalized_choice(
        "--overlay-virtual-controls-handedness",
        &["right", "left"],
        &info.virtual_controls_handedness,
    );
    info.virtual_controls_haptic_feedback_enabled = bool_value(
        "--overlay-virtual-controls-haptic-feedback-enabled",
        info.virtual_controls_haptic_feedback_enabled,
    );
    info.virtual_controls_interaction_label = string_value(
        "--overlay-virtual-controls-interaction-label",
        &info.virtual_controls_interaction_label,
    );
    info.virtual_controls_edit_mode_enabled = bool_value(
        "--overlay-virtual-controls-edit-mode-enabled",
        info.virtual_controls_edit_mode_enabled,
    );
    info.virtual_controls_combo_keys_enabled = bool_value(
        "--overlay-virtual-controls-combo-keys-enabled",
        info.virtual_controls_combo_keys_enabled,
    );
    info.virtual_controls_long_press_enabled = bool_value(
        "--overlay-virtual-controls-long-press-enabled",
        info.virtual_controls_long_press_enabled,
    );
    info.virtual_controls_rapid_fire_enabled = bool_value(
        "--overlay-virtual-controls-rapid-fire-enabled",
        info.virtual_controls_rapid_fire_enabled,
    );
    info.virtual_controls_dpad_anchor = string_value(
        "--overlay-virtual-controls-dpad-anchor",
        &info.virtual_controls_dpad_anchor,
    );
    info.virtual_controls_face_anchor = string_value(
        "--overlay-virtual-controls-face-anchor",
        &info.virtual_controls_face_anchor,
    );
    info.virtual_controls_system_anchor = string_value(
        "--overlay-virtual-controls-system-anchor",
        &info.virtual_controls_system_anchor,
    );
    info.virtual_controls_layout_position_label = string_value(
        "--overlay-virtual-controls-layout-position-label",
        &info.virtual_controls_layout_position_label,
    );
    info.virtual_controls_joystick_mode = string_value(
        "--overlay-virtual-controls-joystick-mode",
        &info.virtual_controls_joystick_mode,
    );
    info.virtual_controls_key_mouse_mapping = string_value(
        "--overlay-virtual-controls-key-mouse-mapping",
        &info.virtual_controls_key_mouse_mapping,
    );
    info.touch_label = string_value("--overlay-touch-label", &info.touch_label);
    info.touch_mode = string_value("--overlay-touch-mode", &info.touch_mode);
    info.touch_pointer_model =
        string_value("--overlay-touch-pointer-model", &info.touch_pointer_model);
    info.touch_sensitivity = double_value(
        "--overlay-touch-sensitivity",
        info.touch_sensitivity,
        0.5,
        2.0,
    );
    info.touch_dead_zone =
        double_value("--overlay-touch-dead-zone", info.touch_dead_zone, 0.0, 24.0);
    info.touch_gesture_menu_enabled = bool_value(
        "--overlay-touch-gesture-menu-enabled",
        info.touch_gesture_menu_enabled,
    );
    info.touch_haptic_feedback_enabled = bool_value(
        "--overlay-touch-haptic-feedback-enabled",
        info.touch_haptic_feedback_enabled,
    );
    info.upscale_mode = normalized_choice(
        "--overlay-upscale-mode",
        &[
            "off",
            "nearest",
            "bilinear",
            "sharp3x3",
            "edge-adaptive",
            "lanczos2",
        ],
        &info.upscale_mode,
    );
    info.upscale_sharpness = double_value(
        "--overlay-upscale-sharpness",
        info.upscale_sharpness,
        0.0,
        1.0,
    );
    info.frame_interpolation_mode = normalized_choice(
        "--overlay-frame-interpolation-mode",
        &["off", "frame-blend", "motion-adaptive", "block-motion"],
        &info.frame_interpolation_mode,
    );
    info.graphics_evidence_sampling = bool_value(
        "--overlay-graphics-evidence-sampling",
        info.graphics_evidence_sampling,
    );
    info.enhancement_label = string_value("--overlay-enhancement-label", &info.enhancement_label);
    info.frame_interpolation_label = string_value(
        "--overlay-frame-interpolation-label",
        &info.frame_interpolation_label,
    );
    info.frame_interpolation_tuning_label = string_value(
        "--overlay-frame-interpolation-tuning-label",
        &info.frame_interpolation_tuning_label,
    );
    info.wine_profile_label =
        string_value("--overlay-wine-profile-label", &info.wine_profile_label);
    info.wine_detail_label = string_value("--overlay-wine-detail-label", &info.wine_detail_label);
    Some(info)
}

pub fn spawn_runtime_overlay(info: &RuntimeOverlayInfo) -> Result<(), String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let flag = |value: bool| if value { "1" } else { "0" };
    let mut arguments: Vec<String> = vec![
        OVERLAY_MODE_FLAG.into(),
        "--overlay-title".into(),
        info.title.clone(),
        "--overlay-engine-id".into(),
        info.engine_id.clone(),
        "--overlay-engine-label".into(),
        info.engine_label.clone(),
        "--overlay-game-path".into(),
        info.game_path.clone(),
        "--overlay-executable".into(),
        info.executable.clone(),
        "--overlay-working-directory".into(),
        info.working_directory.clone(),
        "--overlay-process-id".into(),
        info.process_id.to_string(),
        "--overlay-launcher-process-id".into(),
        std::process::id().to_string(),
    ];
    if let Some(icon_path) = info
        .icon_path
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
    {
        arguments.extend(["--overlay-icon-path".into(), icon_path.to_owned()]);
    }
    arguments.extend([
        "--overlay-hud-enabled".into(),
        flag(info.hud_enabled).into(),
        "--overlay-hud-style".into(),
        info.hud_style.clone(),
        "--overlay-hud-opacity".into(),
        format!("{:.2}", info.hud_opacity),
        "--overlay-performance-label".into(),
        info.performance_label.clone(),
        "--overlay-display-label".into(),
        info.display_label.clone(),
        "--overlay-screen-adaptive-enabled".into(),
        flag(info.screen_adaptive_enabled).into(),
        "--overlay-auto-landscape-enabled".into(),
        flag(info.auto_landscape_enabled).into(),
        "--overlay-auto-fullscreen-enabled".into(),
        flag(info.auto_fullscreen_enabled).into(),
        "--overlay-floating-ball-label".into(),
        info.floating_ball_label.clone(),
        "--overlay-floating-ball-opacity".into(),
        format!("{:.2}", info.floating_ball_opacity),
        "--overlay-floating-ball-scale".into(),
        format!("{:.2}", info.floating_ball_scale),
        "--overlay-runtime-menu-dock-side".into(),
        info.runtime_menu_dock_side.clone(),
        "--overlay-runtime-sidebar-enabled".into(),
        flag(info.runtime_sidebar_enabled).into(),
        "--overlay-runtime-sidebar-width".into(),
        format!("{:.0}", info.runtime_sidebar_width.clamp(260.0, 420.0)),
        "--overlay-runtime-sidebar-opacity".into(),
        format!("{:.2}", info.runtime_sidebar_opacity.clamp(0.72, 1.0)),
        "--overlay-floating-ball-icon-mode".into(),
        info.floating_ball_icon_mode.clone(),
        "--overlay-virtual-controls-label".into(),
        info.virtual_controls_label.clone(),
        "--overlay-virtual-controls-enabled".into(),
        flag(info.virtual_controls_enabled).into(),
        "--overlay-virtual-controls-layout".into(),
        info.virtual_controls_layout.clone(),
        "--overlay-virtual-controls-opacity".into(),
        format!("{:.2}", info.virtual_controls_opacity),
        "--overlay-virtual-controls-scale".into(),
        format!("{:.2}", info.virtual_controls_scale),
        "--overlay-virtual-controls-safe-margin".into(),
        format!("{:.0}", info.virtual_controls_safe_margin),
        "--overlay-virtual-controls-handedness".into(),
        info.virtual_controls_handedness.clone(),
        "--overlay-virtual-controls-haptic-feedback-enabled".into(),
        flag(info.virtual_controls_haptic_feedback_enabled).into(),
        "--overlay-virtual-controls-interaction-label".into(),
        info.virtual_controls_interaction_label.clone(),
        "--overlay-virtual-controls-edit-mode-enabled".into(),
        flag(info.virtual_controls_edit_mode_enabled).into(),
        "--overlay-virtual-controls-combo-keys-enabled".into(),
        flag(info.virtual_controls_combo_keys_enabled).into(),
        "--overlay-virtual-controls-long-press-enabled".into(),
        flag(info.virtual_controls_long_press_enabled).into(),
        "--overlay-virtual-controls-rapid-fire-enabled".into(),
        flag(info.virtual_controls_rapid_fire_enabled).into(),
        "--overlay-virtual-controls-dpad-anchor".into(),
        info.virtual_controls_dpad_anchor.clone(),
        "--overlay-virtual-controls-face-anchor".into(),
        info.virtual_controls_face_anchor.clone(),
        "--overlay-virtual-controls-system-anchor".into(),
        info.virtual_controls_system_anchor.clone(),
        "--overlay-virtual-controls-layout-position-label".into(),
        info.virtual_controls_layout_position_label.clone(),
        "--overlay-virtual-controls-joystick-mode".into(),
        info.virtual_controls_joystick_mode.clone(),
        "--overlay-virtual-controls-key-mouse-mapping".into(),
        info.virtual_controls_key_mouse_mapping.clone(),
        "--overlay-touch-label".into(),
        info.touch_label.clone(),
        "--overlay-touch-mode".into(),
        info.touch_mode.clone(),
        "--overlay-touch-pointer-model".into(),
        info.touch_pointer_model.clone(),
        "--overlay-touch-sensitivity".into(),
        format!("{:.2}", info.touch_sensitivity),
        "--overlay-touch-dead-zone".into(),
        format!("{:.1}", info.touch_dead_zone),
        "--overlay-touch-gesture-menu-enabled".into(),
        flag(info.touch_gesture_menu_enabled).into(),
        "--overlay-touch-haptic-feedback-enabled".into(),
        flag(info.touch_haptic_feedback_enabled).into(),
        "--overlay-upscale-mode".into(),
        info.upscale_mode.clone(),
        "--overlay-upscale-sharpness".into(),
        format!("{:.2}", info.upscale_sharpness),
        "--overlay-frame-interpolation-mode".into(),
        info.frame_interpolation_mode.clone(),
        "--overlay-graphics-evidence-sampling".into(),
        flag(info.graphics_evidence_sampling).into(),
        "--overlay-enhancement-label".into(),
        info.enhancement_label.clone(),
        "--overlay-frame-interpolation-label".into(),
        info.frame_interpolation_label.clone(),
        "--overlay-frame-interpolation-tuning-label".into(),
        info.frame_interpolation_tuning_label.clone(),
        "--overlay-wine-profile-label".into(),
        info.wine_profile_label.clone(),
        "--overlay-wine-detail-label".into(),
        info.wine_detail_label.clone(),
    ]);
    let mut command = Command::new(executable);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法启动运行悬浮层：{error}"))
}
