//! Direct package settings parsing and virtual control mapping.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SnapshotInputStyle {
    Snapshot,
    RuntimeSettings,
    AppSettings,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RuntimeSettingsData {
    pub(crate) screen_adaptive_enabled: bool,
    pub(crate) auto_landscape_enabled: bool,
    pub(crate) graphics_vsync_mode: String,
    pub(crate) graphics_evidence_export_enabled: bool,
    pub(crate) client_renderer: String,
    pub(crate) client_angle_backend: String,
    pub(crate) fps_limit_enabled: bool,
    pub(crate) target_fps: i64,
    pub(crate) upscale_mode: String,
    pub(crate) upscale_sharpness_percent: i64,
    pub(crate) frame_interpolation_mode: String,
    pub(crate) frame_interpolation_target_fps: i64,
    pub(crate) frame_interpolation_synthetic_budget: i64,
    pub(crate) frame_interpolation_max_source_gap: i64,
    pub(crate) frame_interpolation_drop_late_mode: String,
    pub(crate) floating_ball_opacity: f64,
    pub(crate) floating_ball_scale: f64,
    pub(crate) runtime_menu_dock_side: String,
    pub(crate) runtime_side_bar_enabled: bool,
    pub(crate) runtime_side_bar_width: f64,
    pub(crate) runtime_side_bar_opacity: f64,
    pub(crate) floating_ball_icon_mode: String,
    pub(crate) virtual_controls_enabled: bool,
    pub(crate) virtual_controls_layout: String,
    pub(crate) virtual_controls_opacity: f64,
    pub(crate) virtual_controls_scale: f64,
    pub(crate) virtual_controls_safe_margin: f64,
    pub(crate) virtual_controls_handedness: String,
    pub(crate) virtual_controls_haptic_feedback_enabled: bool,
    pub(crate) virtual_controls_edit_mode_enabled: bool,
    pub(crate) virtual_controls_combo_keys_enabled: bool,
    pub(crate) virtual_controls_long_press_enabled: bool,
    pub(crate) virtual_controls_rapid_fire_enabled: bool,
    pub(crate) virtual_controls_dpad_anchor_x: f64,
    pub(crate) virtual_controls_dpad_anchor_y: f64,
    pub(crate) virtual_controls_face_anchor_x: f64,
    pub(crate) virtual_controls_face_anchor_y: f64,
    pub(crate) virtual_controls_system_anchor_x: f64,
    pub(crate) virtual_controls_system_anchor_y: f64,
    pub(crate) virtual_controls_joystick_mode: String,
    pub(crate) virtual_controls_key_mouse_mapping: String,
    pub(crate) touch_mode: String,
    pub(crate) touch_gesture_menu_enabled: bool,
    pub(crate) touch_haptic_feedback_enabled: bool,
    pub(crate) touch_sensitivity: f64,
    pub(crate) touch_dead_zone: f64,
    pub(crate) low_latency_mode: bool,
    pub(crate) battery_saver_mode: bool,
    pub(crate) render_queue_mode: String,
    pub(crate) thread_policy: String,
    pub(crate) cpu_affinity_mode: String,
    pub(crate) texture_cache_mode: String,
    pub(crate) low_memory_mode: bool,
    pub(crate) package_size_optimization_enabled: bool,
    pub(crate) wine_compatibility_layer: String,
    pub(crate) wine_screen_size: String,
    pub(crate) wine_display_renderer: String,
    pub(crate) wine_present_mode: String,
    pub(crate) wine_graphics_driver: String,
    pub(crate) wine_direct_x_mode: String,
    pub(crate) wine_cpu_translator: String,
    pub(crate) wine_audio_driver: String,
    pub(crate) wine_input_mode: String,
    pub(crate) wine_cpu_core_limit: String,
    pub(crate) wine_skip_intro_video_decode: bool,
    pub(crate) wine_language: String,
    pub(crate) wine_extra_env: String,
    pub(crate) wine_launch_args: String,
    pub(crate) wine_dinput_dll_mode: String,
    pub(crate) wine_dxvk_version: String,
    pub(crate) wine_vkd3d_version: String,
}

impl Default for RuntimeSettingsData {
    fn default() -> Self {
        Self {
            screen_adaptive_enabled: true,
            auto_landscape_enabled: true,
            graphics_vsync_mode: "auto".into(),
            graphics_evidence_export_enabled: false,
            client_renderer: "opengl".into(),
            client_angle_backend: "gles".into(),
            fps_limit_enabled: false,
            target_fps: 60,
            upscale_mode: "off".into(),
            upscale_sharpness_percent: 45,
            frame_interpolation_mode: "off".into(),
            frame_interpolation_target_fps: 0,
            frame_interpolation_synthetic_budget: -1,
            frame_interpolation_max_source_gap: 0,
            frame_interpolation_drop_late_mode: "auto".into(),
            floating_ball_opacity: 0.72,
            floating_ball_scale: 1.0,
            runtime_menu_dock_side: "right".into(),
            runtime_side_bar_enabled: true,
            runtime_side_bar_width: 320.0,
            runtime_side_bar_opacity: 0.96,
            floating_ball_icon_mode: "app-icon".into(),
            virtual_controls_enabled: false,
            virtual_controls_layout: "moonlight".into(),
            virtual_controls_opacity: 0.88,
            virtual_controls_scale: 1.0,
            virtual_controls_safe_margin: 18.0,
            virtual_controls_handedness: "right".into(),
            virtual_controls_haptic_feedback_enabled: true,
            virtual_controls_edit_mode_enabled: false,
            virtual_controls_combo_keys_enabled: true,
            virtual_controls_long_press_enabled: true,
            virtual_controls_rapid_fire_enabled: false,
            virtual_controls_dpad_anchor_x: -1.0,
            virtual_controls_dpad_anchor_y: -1.0,
            virtual_controls_face_anchor_x: -1.0,
            virtual_controls_face_anchor_y: -1.0,
            virtual_controls_system_anchor_x: -1.0,
            virtual_controls_system_anchor_y: -1.0,
            virtual_controls_joystick_mode: "dpad".into(),
            virtual_controls_key_mouse_mapping: "keyboard-mouse".into(),
            touch_mode: "direct".into(),
            touch_gesture_menu_enabled: true,
            touch_haptic_feedback_enabled: true,
            touch_sensitivity: 1.0,
            touch_dead_zone: 0.0,
            low_latency_mode: true,
            battery_saver_mode: false,
            render_queue_mode: "auto".into(),
            thread_policy: "auto".into(),
            cpu_affinity_mode: "auto".into(),
            texture_cache_mode: "balanced".into(),
            low_memory_mode: false,
            package_size_optimization_enabled: true,
            wine_compatibility_layer: "wine11".into(),
            wine_screen_size: "1280x720".into(),
            wine_display_renderer: "vulkan".into(),
            wine_present_mode: "mailbox".into(),
            wine_graphics_driver: "system".into(),
            wine_direct_x_mode: "wined3d".into(),
            wine_cpu_translator: "native-wow64".into(),
            wine_audio_driver: "pulse".into(),
            wine_input_mode: "auto".into(),
            wine_cpu_core_limit: "auto".into(),
            wine_skip_intro_video_decode: false,
            wine_language: String::new(),
            wine_extra_env: String::new(),
            wine_launch_args: String::new(),
            wine_dinput_dll_mode: "native".into(),
            wine_dxvk_version: "default".into(),
            wine_vkd3d_version: "default".into(),
        }
    }
}

macro_rules! bool_assign {
    ($object:expr, $style:expr, $data:expr, $field:ident, $snapshot:expr, $camel:expr, $snake:expr) => {
        $data.$field = bool_field($object, $style, $snapshot, $camel, $snake, $data.$field)?;
    };
}
macro_rules! int_assign {
    ($object:expr, $style:expr, $data:expr, $field:ident, $snapshot:expr, $camel:expr, $snake:expr) => {
        $data.$field = int_field($object, $style, $snapshot, $camel, $snake, $data.$field)?;
    };
}
macro_rules! double_assign {
    ($object:expr, $style:expr, $data:expr, $field:ident, $snapshot:expr, $camel:expr, $snake:expr, $min:expr, $max:expr) => {
        $data.$field = bounded_double_field(
            $object,
            $style,
            $snapshot,
            $camel,
            $snake,
            $data.$field,
            $min,
            $max,
            $camel,
        )?;
    };
}
macro_rules! anchor_assign {
    ($object:expr, $style:expr, $data:expr, $field:ident, $snapshot:expr, $camel:expr, $snake:expr) => {
        $data.$field = anchor_field($object, $style, $snapshot, $camel, $snake, $data.$field)?;
    };
}
macro_rules! enum_assign {
    ($object:expr, $style:expr, $data:expr, $field:ident, $snapshot:expr, $camel:expr, $snake:expr, $allowed:expr) => {{
        let fallback = $data.$field.clone();
        $data.$field = enum_field(
            $object, $style, $snapshot, $camel, $snake, $allowed, &fallback,
        )?;
    }};
}
macro_rules! string_assign {
    ($object:expr, $style:expr, $data:expr, $field:ident, $snapshot:expr, $camel:expr, $snake:expr, $allow_empty:expr) => {{
        let fallback = $data.$field.clone();
        $data.$field = string_field(
            $object,
            $style,
            $snapshot,
            $camel,
            $snake,
            &fallback,
            $allow_empty,
        )?;
    }};
}

pub(super) fn parse_runtime_settings<S: Serialize + ?Sized>(
    input: &S,
) -> PackageEditorResult<(RuntimeSettingsData, bool)> {
    let value = serde_json::to_value(input).map_err(|error| {
        PackageEditorError::invalid(
            "invalid_runtime_settings",
            format!("运行参数无法序列化：{error}"),
        )
    })?;
    let object = value.as_object().ok_or_else(|| {
        PackageEditorError::invalid(
            "invalid_runtime_settings",
            "运行参数必须是 JSON 对象或可序列化的 AppSettings",
        )
    })?;
    let has_input = !object.is_empty();
    let style = detect_runtime_input_style(object);
    let mut data = RuntimeSettingsData::default();

    bool_assign!(
        object,
        style,
        data,
        screen_adaptive_enabled,
        "runtimeScreenAdaptiveEnabled",
        "screenAdaptiveEnabled",
        "screen_adaptive_enabled"
    );
    bool_assign!(
        object,
        style,
        data,
        auto_landscape_enabled,
        "runtimeAutoLandscapeEnabled",
        "autoLandscapeEnabled",
        "auto_landscape_enabled"
    );
    enum_assign!(
        object,
        style,
        data,
        graphics_vsync_mode,
        "runtimeGraphicsVsyncMode",
        "graphicsVsyncMode",
        "graphics_vsync_mode",
        &["auto", "on", "off"]
    );
    bool_assign!(
        object,
        style,
        data,
        graphics_evidence_export_enabled,
        "runtimeGraphicsEvidenceExportEnabled",
        "graphicsEvidenceExportEnabled",
        "graphics_evidence_export_enabled"
    );
    enum_assign!(
        object,
        style,
        data,
        client_renderer,
        "runtimeClientRenderer",
        "clientRenderer",
        "client_renderer",
        &["opengl", "vulkan", "angle", "skia", "impeller", "software"]
    );
    enum_assign!(
        object,
        style,
        data,
        client_angle_backend,
        "runtimeClientAngleBackend",
        "clientAngleBackend",
        "client_angle_backend",
        &["gles", "vulkan", "metal", "d3d"]
    );
    bool_assign!(
        object,
        style,
        data,
        fps_limit_enabled,
        "runtimeFpsLimitEnabled",
        "fpsLimitEnabled",
        "fps_limit_enabled"
    );
    int_assign!(
        object,
        style,
        data,
        target_fps,
        "runtimeTargetFps",
        "targetFps",
        "target_fps"
    );
    enum_assign!(
        object,
        style,
        data,
        upscale_mode,
        "runtimeUpscaleMode",
        "upscaleMode",
        "upscale_mode",
        &[
            "off",
            "bilinear",
            "edge-adaptive",
            "lanczos2",
            "sharp3x3",
            "nearest",
            "fsr",
            "fsr1",
            "nis",
            "cas",
            "fsrcnn",
            "fsrcnnx",
            "real-esrgan-lite",
            "anime4k",
            "integer",
            "xbrz",
            "scalehq",
        ]
    );
    int_assign!(
        object,
        style,
        data,
        upscale_sharpness_percent,
        "runtimeUpscaleSharpnessLevel",
        "upscaleSharpnessPercent",
        "upscale_sharpness_percent"
    );
    enum_assign!(
        object,
        style,
        data,
        frame_interpolation_mode,
        "runtimeFrameInterpolationMode",
        "frameInterpolationMode",
        "frame_interpolation_mode",
        &[
            "off",
            "frame-blend",
            "motion-adaptive",
            "block-motion",
            "motion",
            "rife",
            "gmfss",
            "afmf",
            "motion-2x",
        ]
    );
    int_assign!(
        object,
        style,
        data,
        frame_interpolation_target_fps,
        "runtimeFrameInterpolationTargetFps",
        "frameInterpolationTargetFps",
        "frame_interpolation_target_fps"
    );
    int_assign!(
        object,
        style,
        data,
        frame_interpolation_synthetic_budget,
        "runtimeFrameInterpolationSyntheticBudget",
        "frameInterpolationSyntheticBudget",
        "frame_interpolation_synthetic_budget"
    );
    int_assign!(
        object,
        style,
        data,
        frame_interpolation_max_source_gap,
        "runtimeFrameInterpolationMaxSourceGap",
        "frameInterpolationMaxSourceGap",
        "frame_interpolation_max_source_gap"
    );
    enum_assign!(
        object,
        style,
        data,
        frame_interpolation_drop_late_mode,
        "runtimeFrameInterpolationDropLateMode",
        "frameInterpolationDropLateMode",
        "frame_interpolation_drop_late_mode",
        &["auto", "keep", "drop"]
    );
    double_assign!(
        object,
        style,
        data,
        floating_ball_opacity,
        "runtimeFloatingBallOpacity",
        "floatingBallOpacity",
        "floating_ball_opacity",
        0.45,
        1.0
    );
    double_assign!(
        object,
        style,
        data,
        floating_ball_scale,
        "runtimeFloatingBallScale",
        "floatingBallScale",
        "floating_ball_scale",
        0.75,
        1.35
    );
    enum_assign!(
        object,
        style,
        data,
        runtime_menu_dock_side,
        "runtimeMenuDockSide",
        "runtimeMenuDockSide",
        "runtime_menu_dock_side",
        &["right", "left"]
    );
    bool_assign!(
        object,
        style,
        data,
        runtime_side_bar_enabled,
        "runtimeSideBarEnabled",
        "runtimeSideBarEnabled",
        "runtime_side_bar_enabled"
    );
    double_assign!(
        object,
        style,
        data,
        runtime_side_bar_width,
        "runtimeSideBarWidth",
        "runtimeSideBarWidth",
        "runtime_side_bar_width",
        260.0,
        420.0
    );
    double_assign!(
        object,
        style,
        data,
        runtime_side_bar_opacity,
        "runtimeSideBarOpacity",
        "runtimeSideBarOpacity",
        "runtime_side_bar_opacity",
        0.72,
        1.0
    );
    enum_assign!(
        object,
        style,
        data,
        floating_ball_icon_mode,
        "runtimeFloatingBallIconMode",
        "floatingBallIconMode",
        "floating_ball_icon_mode",
        &["app-icon", "gamepad"]
    );
    bool_assign!(
        object,
        style,
        data,
        virtual_controls_enabled,
        "runtimeVirtualControlsEnabled",
        "virtualControlsEnabled",
        "virtual_controls_enabled"
    );
    enum_assign!(
        object,
        style,
        data,
        virtual_controls_layout,
        "runtimeVirtualControlsLayout",
        "virtualControlsLayout",
        "virtual_controls_layout",
        &["moonlight", "galgame", "compact"]
    );
    double_assign!(
        object,
        style,
        data,
        virtual_controls_opacity,
        "runtimeVirtualControlsOpacity",
        "virtualControlsOpacity",
        "virtual_controls_opacity",
        0.35,
        1.0
    );
    double_assign!(
        object,
        style,
        data,
        virtual_controls_scale,
        "runtimeVirtualControlsScale",
        "virtualControlsScale",
        "virtual_controls_scale",
        0.75,
        1.35
    );
    double_assign!(
        object,
        style,
        data,
        virtual_controls_safe_margin,
        "runtimeVirtualControlsSafeMargin",
        "virtualControlsSafeMargin",
        "virtual_controls_safe_margin",
        8.0,
        48.0
    );
    enum_assign!(
        object,
        style,
        data,
        virtual_controls_handedness,
        "runtimeVirtualControlsHandedness",
        "virtualControlsHandedness",
        "virtual_controls_handedness",
        &["right", "left"]
    );
    bool_assign!(
        object,
        style,
        data,
        virtual_controls_haptic_feedback_enabled,
        "runtimeVirtualControlsHapticFeedbackEnabled",
        "virtualControlsHapticFeedbackEnabled",
        "virtual_controls_haptic_feedback_enabled"
    );
    bool_assign!(
        object,
        style,
        data,
        virtual_controls_edit_mode_enabled,
        "runtimeVirtualControlsEditModeEnabled",
        "virtualControlsEditModeEnabled",
        "virtual_controls_edit_mode_enabled"
    );
    bool_assign!(
        object,
        style,
        data,
        virtual_controls_combo_keys_enabled,
        "runtimeVirtualControlsComboKeysEnabled",
        "virtualControlsComboKeysEnabled",
        "virtual_controls_combo_keys_enabled"
    );
    bool_assign!(
        object,
        style,
        data,
        virtual_controls_long_press_enabled,
        "runtimeVirtualControlsLongPressEnabled",
        "virtualControlsLongPressEnabled",
        "virtual_controls_long_press_enabled"
    );
    bool_assign!(
        object,
        style,
        data,
        virtual_controls_rapid_fire_enabled,
        "runtimeVirtualControlsRapidFireEnabled",
        "virtualControlsRapidFireEnabled",
        "virtual_controls_rapid_fire_enabled"
    );
    anchor_assign!(
        object,
        style,
        data,
        virtual_controls_dpad_anchor_x,
        "runtimeVirtualControlsDpadAnchorX",
        "virtualControlsDpadAnchorX",
        "virtual_controls_dpad_anchor_x"
    );
    anchor_assign!(
        object,
        style,
        data,
        virtual_controls_dpad_anchor_y,
        "runtimeVirtualControlsDpadAnchorY",
        "virtualControlsDpadAnchorY",
        "virtual_controls_dpad_anchor_y"
    );
    anchor_assign!(
        object,
        style,
        data,
        virtual_controls_face_anchor_x,
        "runtimeVirtualControlsFaceAnchorX",
        "virtualControlsFaceAnchorX",
        "virtual_controls_face_anchor_x"
    );
    anchor_assign!(
        object,
        style,
        data,
        virtual_controls_face_anchor_y,
        "runtimeVirtualControlsFaceAnchorY",
        "virtualControlsFaceAnchorY",
        "virtual_controls_face_anchor_y"
    );
    anchor_assign!(
        object,
        style,
        data,
        virtual_controls_system_anchor_x,
        "runtimeVirtualControlsSystemAnchorX",
        "virtualControlsSystemAnchorX",
        "virtual_controls_system_anchor_x"
    );
    anchor_assign!(
        object,
        style,
        data,
        virtual_controls_system_anchor_y,
        "runtimeVirtualControlsSystemAnchorY",
        "virtualControlsSystemAnchorY",
        "virtual_controls_system_anchor_y"
    );
    enum_assign!(
        object,
        style,
        data,
        virtual_controls_joystick_mode,
        "runtimeVirtualControlsJoystickMode",
        "virtualControlsJoystickMode",
        "virtual_controls_joystick_mode",
        &["dpad", "left-stick", "hidden"]
    );
    enum_assign!(
        object,
        style,
        data,
        virtual_controls_key_mouse_mapping,
        "runtimeVirtualControlsKeyMouseMapping",
        "virtualControlsKeyMouseMapping",
        "virtual_controls_key_mouse_mapping",
        &["keyboard-mouse", "gamepad", "hybrid"]
    );
    enum_assign!(
        object,
        style,
        data,
        touch_mode,
        "runtimeTouchMode",
        "touchMode",
        "touch_mode",
        &[
            "direct",
            "trackpad",
            "trackpad-no-click",
            "relative",
            "gesture"
        ]
    );
    bool_assign!(
        object,
        style,
        data,
        touch_gesture_menu_enabled,
        "runtimeTouchGestureMenuEnabled",
        "touchGestureMenuEnabled",
        "touch_gesture_menu_enabled"
    );
    bool_assign!(
        object,
        style,
        data,
        touch_haptic_feedback_enabled,
        "runtimeTouchHapticFeedbackEnabled",
        "touchHapticFeedbackEnabled",
        "touch_haptic_feedback_enabled"
    );
    double_assign!(
        object,
        style,
        data,
        touch_sensitivity,
        "runtimeTouchSensitivity",
        "touchSensitivity",
        "touch_sensitivity",
        0.5,
        2.0
    );
    double_assign!(
        object,
        style,
        data,
        touch_dead_zone,
        "runtimeTouchDeadZone",
        "touchDeadZone",
        "touch_dead_zone",
        0.0,
        24.0
    );
    bool_assign!(
        object,
        style,
        data,
        low_latency_mode,
        "runtimeLowLatencyMode",
        "lowLatencyMode",
        "low_latency_mode"
    );
    bool_assign!(
        object,
        style,
        data,
        battery_saver_mode,
        "runtimeBatterySaverMode",
        "batterySaverMode",
        "battery_saver_mode"
    );
    enum_assign!(
        object,
        style,
        data,
        render_queue_mode,
        "runtimeRenderQueueMode",
        "renderQueueMode",
        "render_queue_mode",
        &["auto", "low-latency", "throughput"]
    );
    enum_assign!(
        object,
        style,
        data,
        thread_policy,
        "runtimeThreadPolicy",
        "threadPolicy",
        "thread_policy",
        &["auto", "performance", "balanced", "efficiency"]
    );
    enum_assign!(
        object,
        style,
        data,
        cpu_affinity_mode,
        "runtimeCpuAffinityMode",
        "cpuAffinityMode",
        "cpu_affinity_mode",
        &["auto", "big-cores", "all-cores", "little-cores"]
    );
    enum_assign!(
        object,
        style,
        data,
        texture_cache_mode,
        "runtimeTextureCacheMode",
        "textureCacheMode",
        "texture_cache_mode",
        &["balanced", "aggressive", "conservative"]
    );
    bool_assign!(
        object,
        style,
        data,
        low_memory_mode,
        "runtimeLowMemoryMode",
        "lowMemoryMode",
        "low_memory_mode"
    );
    bool_assign!(
        object,
        style,
        data,
        package_size_optimization_enabled,
        "runtimePackageSizeOptimizationEnabled",
        "packageSizeOptimizationEnabled",
        "package_size_optimization_enabled"
    );
    string_assign!(
        object,
        style,
        data,
        wine_compatibility_layer,
        "runtimeWineCompatibilityLayer",
        "wineCompatibilityLayer",
        "wine_compatibility_layer",
        false
    );
    string_assign!(
        object,
        style,
        data,
        wine_screen_size,
        "runtimeWineScreenSize",
        "wineScreenSize",
        "wine_screen_size",
        false
    );
    enum_assign!(
        object,
        style,
        data,
        wine_display_renderer,
        "runtimeWineDisplayRenderer",
        "wineDisplayRenderer",
        "wine_display_renderer",
        &["vulkan", "surfaceflinger", "gl"]
    );
    enum_assign!(
        object,
        style,
        data,
        wine_present_mode,
        "runtimeWinePresentMode",
        "winePresentMode",
        "wine_present_mode",
        &["fifo", "mailbox", "immediate", "relaxed"]
    );
    enum_assign!(
        object,
        style,
        data,
        wine_graphics_driver,
        "runtimeWineGraphicsDriver",
        "wineGraphicsDriver",
        "wine_graphics_driver",
        &[
            "system",
            "virgl",
            "system-vulkan",
            "wrapper-v2",
            "wrapper-leegao"
        ]
    );
    enum_assign!(
        object,
        style,
        data,
        wine_direct_x_mode,
        "runtimeWineDirectXMode",
        "wineDirectXMode",
        "wine_direct_x_mode",
        &["dxvk", "vkd3d", "wined3d"]
    );
    enum_assign!(
        object,
        style,
        data,
        wine_cpu_translator,
        "runtimeWineCpuTranslator",
        "wineCpuTranslator",
        "wine_cpu_translator",
        &[
            "box64-box86",
            "box64",
            "box86",
            "fex",
            "native-wow64",
            "native"
        ]
    );
    enum_assign!(
        object,
        style,
        data,
        wine_audio_driver,
        "runtimeWineAudioDriver",
        "wineAudioDriver",
        "wine_audio_driver",
        &["pulse", "alsa", "disabled", "aaudio", "wineandroid-managed"]
    );
    enum_assign!(
        object,
        style,
        data,
        wine_input_mode,
        "runtimeWineInputMode",
        "wineInputMode",
        "wine_input_mode",
        &["auto", "xinput"]
    );
    string_assign!(
        object,
        style,
        data,
        wine_cpu_core_limit,
        "runtimeWineCpuCoreLimit",
        "wineCpuCoreLimit",
        "wine_cpu_core_limit",
        false
    );
    bool_assign!(
        object,
        style,
        data,
        wine_skip_intro_video_decode,
        "runtimeWineSkipIntroVideoDecode",
        "wineSkipIntroVideoDecode",
        "wine_skip_intro_video_decode"
    );
    if let Some(value) = lookup_field(
        object,
        style,
        "runtimeWineLanguage",
        "wineLanguage",
        "wine_language",
    )
    .and_then(Value::as_str)
    {
        data.wine_language = match value.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "english" | "en" | "en_us" | "en_gb" => "english",
            "japanese" | "ja" | "ja_jp" => "japanese",
            "schinese" | "simplified_chinese" | "zh" | "zh_cn" | "zh_hans" => "schinese",
            "" | "auto" | "system" => "",
            _ => return Err(invalid_runtime("Wine 语言仅支持自动、简体中文、日语和英语")),
        }
        .to_owned();
    }
    string_assign!(
        object,
        style,
        data,
        wine_extra_env,
        "runtimeWineExtraEnv",
        "wineExtraEnv",
        "wine_extra_env",
        true
    );
    string_assign!(
        object,
        style,
        data,
        wine_launch_args,
        "runtimeWineLaunchArgs",
        "wineLaunchArgs",
        "wine_launch_args",
        true
    );
    enum_assign!(
        object,
        style,
        data,
        wine_dinput_dll_mode,
        "runtimeWineDinputDllMode",
        "wineDinputDllMode",
        "wine_dinput_dll_mode",
        &["native", "builtin", "disabled", "wine-default"]
    );
    string_assign!(
        object,
        style,
        data,
        wine_dxvk_version,
        "runtimeWineDxvkVersion",
        "wineDxvkVersion",
        "wine_dxvk_version",
        false
    );
    string_assign!(
        object,
        style,
        data,
        wine_vkd3d_version,
        "runtimeWineVkd3dVersion",
        "wineVkd3dVersion",
        "wine_vkd3d_version",
        false
    );

    if !matches!(data.target_fps, 30 | 60 | 90 | 120 | 144 | 165 | 240) {
        return Err(invalid_runtime("targetFps 仅支持 30/60/90/120/144/165/240"));
    }
    if !(0..=100).contains(&data.upscale_sharpness_percent) {
        return Err(invalid_runtime("upscaleSharpnessPercent 需在 0–100 之间"));
    }
    if !matches!(
        data.frame_interpolation_target_fps,
        0 | 60 | 90 | 120 | 144 | 165 | 240
    ) {
        return Err(invalid_runtime(
            "frameInterpolationTargetFps 仅支持 0/60/90/120/144/165/240",
        ));
    }
    if !(-1..=4).contains(&data.frame_interpolation_synthetic_budget) {
        return Err(invalid_runtime(
            "frameInterpolationSyntheticBudget 需在 -1–4 之间",
        ));
    }
    if !(0..=4).contains(&data.frame_interpolation_max_source_gap) {
        return Err(invalid_runtime(
            "frameInterpolationMaxSourceGap 需在 0–4 之间",
        ));
    }
    if !matches!(
        data.wine_compatibility_layer.as_str(),
        "wine11" | "proton10-gamelauncher-modern" | "wine9.2-legacy" | "wine9.2-glibc"
    ) {
        return Err(invalid_runtime(
            "wineCompatibilityLayer 仅支持当前打包模板已声明的兼容层",
        ));
    }
    if !valid_wine_screen_size(&data.wine_screen_size) {
        return Err(invalid_runtime(
            "wineScreenSize 必须为宽 320–7680、高 240–4320 的 WxH 值",
        ));
    }
    if data.wine_cpu_core_limit != "auto"
        && !(1..=64).contains(&data.wine_cpu_core_limit.parse::<i32>().unwrap_or(-1))
    {
        return Err(invalid_runtime(
            "wineCpuCoreLimit 仅支持 auto 或 1–64 的整数",
        ));
    }
    if style == SnapshotInputStyle::AppSettings {
        apply_app_settings_wine_fields(object, &mut data);
    }
    Ok((data, has_input))
}

fn detect_runtime_input_style(object: &Map<String, Value>) -> SnapshotInputStyle {
    // RuntimeSettings also contains runtimeMenuDockSide and runtimeSideBar*.
    // These shared keys must not cause every other camelCase field to be lost.
    if !object.contains_key("schema") && object.keys().any(|key| matches!(
        key.as_str(), "screenAdaptiveEnabled" | "autoLandscapeEnabled" | "wineDirectXMode" | "fpsLimitEnabled"
    )) {
        return SnapshotInputStyle::RuntimeSettings;
    }
    if object.keys().any(|key| {
        matches!(
            key.as_str(),
            "schema" | "runtimeMenuRequired" | "runtimeLowLatencyMode" | "runtimeWineDirectXMode"
        ) || (key.starts_with("runtime") && key.chars().nth(7).is_some_and(char::is_uppercase))
    }) {
        return SnapshotInputStyle::Snapshot;
    }
    if object.contains_key("pc_engine")
        || object.contains_key("dark")
        || object.contains_key("wine_direct_x_mode")
        || object.contains_key("screen_adaptive_enabled")
    {
        return SnapshotInputStyle::AppSettings;
    }
    SnapshotInputStyle::RuntimeSettings
}

fn lookup_field<'a>(
    object: &'a Map<String, Value>,
    style: SnapshotInputStyle,
    snapshot_key: &str,
    camel_key: &str,
    snake_key: &str,
) -> Option<&'a Value> {
    match style {
        SnapshotInputStyle::Snapshot => object.get(snapshot_key),
        SnapshotInputStyle::RuntimeSettings => {
            object.get(camel_key).or_else(|| object.get(snapshot_key))
        }
        SnapshotInputStyle::AppSettings => object.get(snake_key),
    }
}

fn bool_field(
    object: &Map<String, Value>,
    style: SnapshotInputStyle,
    snapshot_key: &str,
    camel_key: &str,
    snake_key: &str,
    default: bool,
) -> PackageEditorResult<bool> {
    let Some(value) = lookup_field(object, style, snapshot_key, camel_key, snake_key) else {
        return Ok(default);
    };
    match value {
        Value::Bool(value) => Ok(*value),
        Value::Number(number) => match number.as_i64() {
            Some(0) => Ok(false),
            Some(1) => Ok(true),
            _ => Err(invalid_runtime(&format!("{camel_key} 必须是布尔值"))),
        },
        Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
            "1" | "true" => Ok(true),
            "0" | "false" => Ok(false),
            _ => Err(invalid_runtime(&format!("{camel_key} 必须是布尔值"))),
        },
        _ => Err(invalid_runtime(&format!("{camel_key} 必须是布尔值"))),
    }
}

fn int_field(
    object: &Map<String, Value>,
    style: SnapshotInputStyle,
    snapshot_key: &str,
    camel_key: &str,
    snake_key: &str,
    default: i64,
) -> PackageEditorResult<i64> {
    let Some(value) = lookup_field(object, style, snapshot_key, camel_key, snake_key) else {
        return Ok(default);
    };
    match value {
        Value::Number(number) => number
            .as_i64()
            .ok_or_else(|| invalid_runtime(&format!("{camel_key} 必须是整数"))),
        Value::String(text) => text
            .trim()
            .parse::<i64>()
            .map_err(|_| invalid_runtime(&format!("{camel_key} 必须是整数"))),
        _ => Err(invalid_runtime(&format!("{camel_key} 必须是整数"))),
    }
}

fn double_field(
    object: &Map<String, Value>,
    style: SnapshotInputStyle,
    snapshot_key: &str,
    camel_key: &str,
    snake_key: &str,
    default: f64,
) -> PackageEditorResult<f64> {
    let Some(value) = lookup_field(object, style, snapshot_key, camel_key, snake_key) else {
        return Ok(default);
    };
    let parsed = match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse::<f64>().ok(),
        _ => None,
    };
    match parsed {
        Some(number) if number.is_finite() => Ok(number),
        _ => Err(invalid_runtime(&format!("{camel_key} 必须是有限数值"))),
    }
}

fn bounded_double_field(
    object: &Map<String, Value>,
    style: SnapshotInputStyle,
    snapshot_key: &str,
    camel_key: &str,
    snake_key: &str,
    default: f64,
    minimum: f64,
    maximum: f64,
    label: &str,
) -> PackageEditorResult<f64> {
    let value = double_field(object, style, snapshot_key, camel_key, snake_key, default)?;
    if !(minimum..=maximum).contains(&value) {
        return Err(invalid_runtime(&format!(
            "{label} 需在 {minimum}–{maximum} 之间"
        )));
    }
    Ok(value)
}

fn anchor_field(
    object: &Map<String, Value>,
    style: SnapshotInputStyle,
    snapshot_key: &str,
    camel_key: &str,
    snake_key: &str,
    default: f64,
) -> PackageEditorResult<f64> {
    let value = double_field(object, style, snapshot_key, camel_key, snake_key, default)?;
    if value < 0.0 {
        if value == -1.0 {
            return Ok(-1.0);
        }
        return Err(invalid_runtime(&format!(
            "{camel_key} 必须为 -1 或 0–1 之间的数值"
        )));
    }
    if value > 1.0 {
        return Err(invalid_runtime(&format!(
            "{camel_key} 必须为 -1 或 0–1 之间的数值"
        )));
    }
    Ok(value)
}

fn enum_field(
    object: &Map<String, Value>,
    style: SnapshotInputStyle,
    snapshot_key: &str,
    camel_key: &str,
    snake_key: &str,
    allowed: &[&str],
    default: &str,
) -> PackageEditorResult<String> {
    let Some(value) = lookup_field(object, style, snapshot_key, camel_key, snake_key) else {
        return Ok(default.to_owned());
    };
    let text = value
        .as_str()
        .ok_or_else(|| invalid_runtime(&format!("{camel_key} 必须是字符串")))?;
    if allowed.contains(&text) {
        Ok(text.to_owned())
    } else {
        Err(invalid_runtime(&format!("{camel_key} 不支持取值 {text:?}")))
    }
}

fn string_field(
    object: &Map<String, Value>,
    style: SnapshotInputStyle,
    snapshot_key: &str,
    camel_key: &str,
    snake_key: &str,
    default: &str,
    allow_empty: bool,
) -> PackageEditorResult<String> {
    let Some(value) = lookup_field(object, style, snapshot_key, camel_key, snake_key) else {
        return Ok(default.to_owned());
    };
    let text = value
        .as_str()
        .ok_or_else(|| invalid_runtime(&format!("{camel_key} 必须是字符串")))?;
    if !allow_empty && text.trim().is_empty() {
        return Err(invalid_runtime(&format!("{camel_key} 不能为空")));
    }
    Ok(if allow_empty {
        text.to_owned()
    } else {
        text.trim().to_owned()
    })
}

pub(super) fn invalid_runtime(message: &str) -> PackageEditorError {
    PackageEditorError::invalid("invalid_runtime_settings", message)
}

fn valid_wine_screen_size(value: &str) -> bool {
    let Some((width, height)) = value.split_once('x') else {
        return false;
    };
    let (Ok(width), Ok(height)) = (width.parse::<i32>(), height.parse::<i32>()) else {
        return false;
    };
    (320..=7680).contains(&width) && (240..=4320).contains(&height)
}

fn apply_app_settings_wine_fields(object: &Map<String, Value>, data: &mut RuntimeSettingsData) {
    if let Some(mode) = object
        .get("wine_direct_x_mode")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| matches!(*value, "dxvk" | "vkd3d" | "wined3d"))
    {
        data.wine_direct_x_mode = mode.to_owned();
    }
    let Some(pc_engine) = object.get("pc_engine").and_then(Value::as_object) else {
        return;
    };
    if let Some(mode) = pc_engine
        .get("direct_x_mode")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| matches!(*value, "dxvk" | "vkd3d" | "wined3d"))
    {
        data.wine_direct_x_mode = mode.to_owned();
    }
    let width = pc_engine.get("desktop_width").and_then(Value::as_i64);
    let height = pc_engine.get("desktop_height").and_then(Value::as_i64);
    if let (Some(width), Some(height)) = (width, height) {
        let candidate = format!("{width}x{height}");
        if valid_wine_screen_size(&candidate) {
            data.wine_screen_size = candidate;
        }
    }
    if let Some(value) = pc_engine
        .get("dxvk_version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        data.wine_dxvk_version = value.to_owned();
    }
    if let Some(value) = pc_engine
        .get("vkd3d_version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        data.wine_vkd3d_version = value.to_owned();
    }
    if let Some(value) = pc_engine.get("environment").and_then(Value::as_str) {
        data.wine_extra_env = value.to_owned();
    }
    if let Some(value) = pc_engine.get("launch_arguments").and_then(Value::as_str) {
        data.wine_launch_args = value.to_owned();
    }
}

pub(super) fn apply_virtual_profile_to_runtime(data: &mut RuntimeSettingsData, profile: &Value) {
    data.virtual_controls_enabled = true;
    data.virtual_controls_edit_mode_enabled = false;
    let Some(elements) = profile.get("elements").and_then(Value::as_array) else {
        return;
    };
    let find_center = |types: &[&str]| -> Option<(f64, f64)> {
        for element in elements.iter().rev() {
            let Some(object) = element.as_object() else {
                continue;
            };
            let kind = object.get("type").and_then(Value::as_str).unwrap_or("");
            if !types.contains(&kind) {
                continue;
            }
            let x = object.get("x")?.as_f64()?;
            let y = object.get("y")?.as_f64()?;
            let width = object.get("width")?.as_f64()?;
            let height = object.get("height")?.as_f64()?;
            return Some((
                (x + width / 2.0).clamp(0.0, 1.0),
                (y + height / 2.0).clamp(0.0, 1.0),
            ));
        }
        None
    };
    if let Some((x, y)) = find_center(&["dpad", "joystick"]) {
        data.virtual_controls_dpad_anchor_x = x;
        data.virtual_controls_dpad_anchor_y = y;
    }
    if let Some((x, y)) = find_center(&["button"]) {
        data.virtual_controls_face_anchor_x = x;
        data.virtual_controls_face_anchor_y = y;
    }
    if let Some((x, y)) = find_center(&["group", "touchpad"]) {
        data.virtual_controls_system_anchor_x = x;
        data.virtual_controls_system_anchor_y = y;
    }
}
