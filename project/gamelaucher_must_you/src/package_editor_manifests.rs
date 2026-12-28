use super::*;

pub fn android_abi_availability_manifest_for(engine: GameEngineType) -> Value {
    let statuses = android_abi_statuses(engine);
    json!({
        "format": 1,
        "allAndroidAbis": AndroidAbi::ALL.iter().map(|abi| abi.native_abi()).collect::<Vec<_>>(),
        "availableAndroidAbis": abi_list(&statuses, "available"),
        "buildSlotAndroidAbis": abi_list(&statuses, "build_slot"),
        "unsupportedAndroidAbis": abi_list(&statuses, "unsupported"),
        "statuses": statuses.into_iter().map(AndroidAbiStatus::to_json).collect::<Vec<_>>(),
    })
}

pub fn android_runtime_readiness_manifest_for(engine: GameEngineType) -> Value {
    let statuses = android_abi_statuses(engine);
    let runtime_mode = if engine == GameEngineType::Rpg {
        "inapp.easyrpg.native"
    } else if engine.uses_wine_compatibility_runtime() {
        "native.wine.source"
    } else if engine == GameEngineType::Kr2 {
        "native.krkr"
    } else if engine == GameEngineType::Ons {
        "native.onscripter"
    } else {
        "android.webview"
    };
    let launch_verified: Vec<&str> = if matches!(
        engine,
        GameEngineType::Kr2
            | GameEngineType::Ons
            | GameEngineType::Artemis
            | GameEngineType::Tyrano
            | GameEngineType::Rmmz
            | GameEngineType::Vn
            | GameEngineType::WebOther
    ) {
        vec!["arm64-v8a"]
    } else {
        Vec::new()
    };
    let current_runtime_unbuilt =
        engine == GameEngineType::Rpg || engine.uses_wine_compatibility_runtime();
    let fail_fast_code = if engine == GameEngineType::Rpg {
        Some("engine_inapp_easyrpg_android_unbuilt")
    } else if engine.uses_wine_compatibility_runtime() {
        Some("engine_native_wine_android_unbuilt")
    } else {
        None
    };
    json!({
        "format": 1,
        "runtimeMode": runtime_mode,
        "runtimeState": if current_runtime_unbuilt { "current-runtime-unbuilt" } else { "runtime-status-by-abi" },
        "requiresCurrentLaunchProof": current_runtime_unbuilt,
        "currentLaunchProofSatisfied": !current_runtime_unbuilt || !launch_verified.is_empty(),
        "stableRunnableAndroid": !launch_verified.is_empty(),
        "noFakeRuntime": true,
        "availableAndroidAbis": abi_list(&statuses, "available"),
        "buildSlotAndroidAbis": abi_list(&statuses, "build_slot"),
        "unsupportedAndroidAbis": abi_list(&statuses, "unsupported"),
        "runnableAndroidAbis": launch_verified,
        "launchVerifiedAndroidAbis": launch_verified,
        "failFastCode": fail_fast_code,
        "note": if current_runtime_unbuilt {
            "One-click packaging may create a direct-game APK shell, but this engine is not a stable runnable Android runtime until native in-app artifacts and launch evidence exist."
        } else {
            "Runtime support is reported per ABI; missing ABI evidence must not be promoted to stable runnable support."
        },
    })
}

pub(super) const REQUIRED_SNAPSHOT_KEYS_TEXT: &str = "\
schema source runtimePerformanceLabel runtimeLowLatencyMode runtimeBatterySaverMode \
runtimePerformancePolicyLabel runtimeFpsLimitEnabled runtimeTargetFps runtimeFpsLimitValue \
runtimeFpsLimitLabel runtimeRenderQueueMode runtimeRenderQueueLabel runtimeThreadPolicy \
runtimeThreadPolicyLabel runtimeCpuAffinityMode runtimeCpuAffinityLabel runtimeTextureCacheMode \
runtimeTextureCacheLabel runtimeLowMemoryMode runtimePackageSizeOptimizationEnabled \
runtimePackageSizeOptimizationLabel runtimePerformanceTuningLabel runtimeDisplayLabel \
runtimeScreenAdaptiveEnabled runtimeAutoLandscapeEnabled runtimeGraphicsVsyncMode \
runtimeGraphicsVsyncLabel runtimeGraphicsEvidenceExportEnabled runtimeGraphicsEvidenceLabel \
runtimeGraphicsPolicyLabel runtimeRendererBackendCapabilityMatrix runtimeRendererBackendPackagePolicy \
runtimeRendererBackendRequiredAssetMatrix runtimeGraphicsFrameSyncPolicy runtimeGraphicsCachePackagePolicy \
runtimeGraphicsShaderPrewarmPolicy runtimeGraphicsTextureUploadPolicy runtimeGraphicsResolutionScalePolicy \
runtimeGraphicsPackageFootprintPolicy runtimeGraphicsPackageSizeBudgetPolicy \
runtimeGraphicsPackageSizeEvidenceSource runtimeGraphicsPackageSizeMissingEvidence \
runtimeGraphicsPackageSizeTrimReason runtimeGraphicsPackageSizeEvidenceSummary runtimeClientRenderer \
runtimeClientRendererLabel runtimeClientRendererApi runtimeClientRendererFallbackRole \
runtimeClientRendererSupport runtimeClientRendererProofState runtimeClientRendererBlocker \
runtimeClientRendererPlatformBackendId runtimeClientRendererDisplayName runtimeClientRendererPlatformScope \
runtimeClientRendererPlatformProofState runtimeClientRendererPlatformBlocker runtimeClientAngleBackend \
runtimeClientAngleBackendLabel runtimeClientAngleBackendApi runtimeClientAngleBackendFallbackRole \
runtimeClientAngleBackendSupport runtimeClientAngleBackendProofState runtimeClientAngleBackendBlocker \
runtimeClientAngleBackendPlatformBackendId runtimeClientAngleBackendDisplayName \
runtimeClientAngleBackendPlatformScope runtimeClientAngleBackendPlatformProofState \
runtimeClientAngleBackendPlatformBlocker runtimeClientGraphicsPolicyLabel runtimeFloatingBallLabel \
runtimeFloatingBallOpacity runtimeFloatingBallScale runtimeMenuDockSide runtimeMenuDockRight \
runtimeSideBarEnabled runtimeSideBarWidth runtimeSideBarOpacity runtimeFloatingBallIconMode \
runtimeFloatingBallUsesAppIcon runtimeVirtualControlsLabel runtimeVirtualControlsEnabled \
runtimeVirtualControlsLayout runtimeVirtualControlsOpacity runtimeVirtualControlsScale \
runtimeVirtualControlsSafeMargin runtimeVirtualControlsHandedness \
runtimeVirtualControlsHapticFeedbackEnabled runtimeVirtualControlsEditModeEnabled \
runtimeVirtualControlsComboKeysEnabled runtimeVirtualControlsLongPressEnabled \
runtimeVirtualControlsRapidFireEnabled runtimeVirtualControlsDpadAnchor \
runtimeVirtualControlsFaceAnchor runtimeVirtualControlsSystemAnchor \
runtimeVirtualControlsLayoutPositionLabel runtimeVirtualControlsJoystickMode \
runtimeVirtualControlsJoystickLabel runtimeVirtualControlsKeyMouseMapping \
runtimeVirtualControlsKeyMouseMappingLabel runtimeVirtualControlsInteractionLabel \
runtimeVirtualControlsProfileCodec runtimeVirtualControlsProfileSummary runtimeTouchLabel \
runtimeTouchMode runtimeTouchPointerModel runtimeTouchGestureMenuEnabled \
runtimeTouchHapticFeedbackEnabled runtimeTouchSensitivity runtimeTouchDeadZone runtimeTouchTuningLabel \
runtimeEnhancementLabel runtimeEnhancementDisplayLabel runtimeUpscaleMode runtimeUpscaleLabel \
runtimeUpscaleAlgorithm runtimeUpscaleAvailabilityState runtimeUpscaleAvailabilityReason \
runtimeUpscaleFallbackRole runtimeUpscaleProofState runtimeUpscaleBlocker runtimeUpscaleAvailabilityMatrix \
runtimeUpscalePackageSizePolicy runtimeUpscaleModelAssetPolicy runtimeUpscaleRequiredAssetMatrix \
runtimeUpscalePlatformSupportMatrix runtimeUpscaleQualityPreset runtimeUpscaleSharpnessLevel \
runtimeUpscaleResolutionScale runtimeUpscalePerformanceProfile runtimeFrameInterpolationMode \
runtimeFrameInterpolationLabel runtimeFrameInterpolationAlgorithm \
runtimeFrameInterpolationAvailabilityState runtimeFrameInterpolationAvailabilityReason \
runtimeFrameInterpolationProofScope runtimeFrameInterpolationLaunchProof \
runtimeFrameInterpolationFramePacingGate runtimeFrameInterpolationFrameMetricsGate \
runtimeFrameInterpolationBlocker runtimeFrameInterpolationFallback \
runtimeFrameInterpolationAvailabilityMatrix runtimeFrameInterpolationPackagePolicy \
runtimeFrameInterpolationTuningLabel runtimeFrameInterpolationTargetFps \
runtimeFrameInterpolationSyntheticBudget runtimeFrameInterpolationMaxSourceGap \
runtimeFrameInterpolationDropLateMode runtimeWineProfileLabel runtimeWineDetailLabel \
runtimeWineCompatibilityLayer runtimeWineScreenSize runtimeWineDisplayRenderer runtimeWinePresentMode \
runtimeWineGraphicsDriver runtimeWineGraphicsDriverLabel runtimeWineGraphicsDriverApi \
runtimeWineGraphicsDriverFallbackRole runtimeWineGraphicsDriverSupport \
runtimeWineGraphicsDriverProofState runtimeWineGraphicsDriverPlatformBackendId \
runtimeWineGraphicsDriverDisplayName runtimeWineGraphicsDriverPlatformScope \
runtimeWineGraphicsDriverPlatformProofState runtimeWineGraphicsDriverBlocker \
runtimeWineGraphicsDriverPerAbiWineBlocker runtimeWineDirectXMode runtimeWineDirectXModeLabel \
runtimeWineDirectXApi runtimeWineDirectXFallbackRole runtimeWineDirectXSupport \
runtimeWineDirectXProofState runtimeWineDirectXModePlatformBackendId \
runtimeWineDirectXModeDisplayName runtimeWineDirectXModePlatformScope \
runtimeWineDirectXModePlatformProofState runtimeWineDirectXModeBlocker \
runtimeWineDirectXModePerAbiWineBlocker runtimeWineCpuTranslator runtimeWineAudioDriver \
runtimeWineInputMode runtimeWineCpuCoreLimit runtimeWineSkipIntroVideoDecode runtimeWineExtraEnv \
runtimeWineLaunchArgs runtimeWineDinputDllMode runtimeWineDxvkVersion runtimeWineVkd3dVersion \
runtimeMenuRequired";

fn bool_payload(value: bool) -> Value {
    Value::String(if value { "1" } else { "0" }.into())
}

fn int_payload(value: i64) -> Value {
    Value::String(value.to_string())
}

fn fixed_payload(value: f64, decimals: usize) -> Value {
    Value::String(format!("{value:.decimals$}"))
}

fn anchor_payload(x: f64, y: f64) -> Value {
    if x < 0.0 || y < 0.0 {
        Value::String("default".into())
    } else {
        Value::String(format!("{x:.3},{y:.3}"))
    }
}

pub(super) fn build_runtime_snapshot(
    validated: &ValidatedPackageEditor,
    sizes: &SizeEvidence,
) -> Value {
    let data = &validated.runtime_data;
    let mut map = Map::new();
    map.insert("schema".into(), json!(1));
    map.insert(
        "source".into(),
        json!(if validated.runtime_settings_had_input {
            "direct-package-runtime-menu"
        } else {
            "direct-package-default-runtime-menu"
        }),
    );
    map.insert(
        "runtimeLowLatencyMode".into(),
        bool_payload(data.low_latency_mode),
    );
    map.insert(
        "runtimeBatterySaverMode".into(),
        bool_payload(data.battery_saver_mode),
    );
    map.insert(
        "runtimeFpsLimitEnabled".into(),
        bool_payload(data.fps_limit_enabled),
    );
    let target_fps_payload = if data.fps_limit_enabled {
        data.target_fps
    } else {
        0
    };
    map.insert("runtimeTargetFps".into(), int_payload(data.target_fps));
    map.insert(
        "runtimeFpsLimitValue".into(),
        int_payload(target_fps_payload),
    );
    map.insert(
        "runtimeFpsLimitLabel".into(),
        json!(if data.fps_limit_enabled {
            format!("{}fps limit", data.target_fps)
        } else {
            "unlimited fps".into()
        }),
    );
    map.insert(
        "runtimeRenderQueueMode".into(),
        json!(data.render_queue_mode),
    );
    map.insert("runtimeThreadPolicy".into(), json!(data.thread_policy));
    map.insert(
        "runtimeCpuAffinityMode".into(),
        json!(data.cpu_affinity_mode),
    );
    map.insert(
        "runtimeTextureCacheMode".into(),
        json!(data.texture_cache_mode),
    );
    map.insert(
        "runtimeLowMemoryMode".into(),
        bool_payload(data.low_memory_mode),
    );
    map.insert(
        "runtimePackageSizeOptimizationEnabled".into(),
        bool_payload(data.package_size_optimization_enabled),
    );
    map.insert(
        "runtimePackageSizeOptimizationLabel".into(),
        json!(if data.package_size_optimization_enabled {
            "default package slim"
        } else {
            "full assets allowed"
        }),
    );
    map.insert(
        "runtimeScreenAdaptiveEnabled".into(),
        bool_payload(data.screen_adaptive_enabled),
    );
    map.insert(
        "runtimeAutoLandscapeEnabled".into(),
        bool_payload(data.auto_landscape_enabled),
    );
    map.insert(
        "runtimeGraphicsVsyncMode".into(),
        json!(data.graphics_vsync_mode),
    );
    map.insert(
        "runtimeGraphicsEvidenceExportEnabled".into(),
        bool_payload(data.graphics_evidence_export_enabled),
    );
    map.insert(
        "runtimeGraphicsPackageSizeEvidenceSource".into(),
        json!(PACKAGE_SIZE_EVIDENCE_SOURCE),
    );
    map.insert(
        "runtimeGraphicsPackageSizeMissingEvidence".into(),
        json!(sizes.missing),
    );
    map.insert(
        "runtimeGraphicsPackageSizeTrimReason".into(),
        json!(PACKAGE_SIZE_TRIM_REASON),
    );
    map.insert(
        "runtimeGraphicsPackageSizeEvidenceSummary".into(),
        json!(sizes.summary),
    );
    map.insert("runtimeClientRenderer".into(), json!(data.client_renderer));
    map.insert(
        "runtimeClientAngleBackend".into(),
        json!(data.client_angle_backend),
    );
    map.insert(
        "runtimeFloatingBallOpacity".into(),
        fixed_payload(data.floating_ball_opacity, 2),
    );
    map.insert(
        "runtimeFloatingBallScale".into(),
        fixed_payload(data.floating_ball_scale, 2),
    );
    map.insert(
        "runtimeMenuDockSide".into(),
        json!(data.runtime_menu_dock_side),
    );
    map.insert(
        "runtimeMenuDockRight".into(),
        bool_payload(data.runtime_menu_dock_side == "right"),
    );
    map.insert(
        "runtimeSideBarEnabled".into(),
        bool_payload(data.runtime_side_bar_enabled),
    );
    map.insert(
        "runtimeSideBarWidth".into(),
        int_payload(data.runtime_side_bar_width.round() as i64),
    );
    map.insert(
        "runtimeSideBarOpacity".into(),
        fixed_payload(data.runtime_side_bar_opacity, 2),
    );
    map.insert(
        "runtimeFloatingBallIconMode".into(),
        json!(data.floating_ball_icon_mode),
    );
    map.insert(
        "runtimeFloatingBallUsesAppIcon".into(),
        bool_payload(data.floating_ball_icon_mode == "app-icon"),
    );
    map.insert(
        "runtimeVirtualControlsEnabled".into(),
        bool_payload(data.virtual_controls_enabled),
    );
    map.insert(
        "runtimeVirtualControlsLayout".into(),
        json!(data.virtual_controls_layout),
    );
    map.insert(
        "runtimeVirtualControlsOpacity".into(),
        fixed_payload(data.virtual_controls_opacity, 2),
    );
    map.insert(
        "runtimeVirtualControlsScale".into(),
        fixed_payload(data.virtual_controls_scale, 2),
    );
    map.insert(
        "runtimeVirtualControlsSafeMargin".into(),
        int_payload(data.virtual_controls_safe_margin.round() as i64),
    );
    map.insert(
        "runtimeVirtualControlsHandedness".into(),
        json!(data.virtual_controls_handedness),
    );
    map.insert(
        "runtimeVirtualControlsHapticFeedbackEnabled".into(),
        bool_payload(data.virtual_controls_haptic_feedback_enabled),
    );
    map.insert(
        "runtimeVirtualControlsEditModeEnabled".into(),
        bool_payload(data.virtual_controls_edit_mode_enabled),
    );
    map.insert(
        "runtimeVirtualControlsComboKeysEnabled".into(),
        bool_payload(data.virtual_controls_combo_keys_enabled),
    );
    map.insert(
        "runtimeVirtualControlsLongPressEnabled".into(),
        bool_payload(data.virtual_controls_long_press_enabled),
    );
    map.insert(
        "runtimeVirtualControlsRapidFireEnabled".into(),
        bool_payload(data.virtual_controls_rapid_fire_enabled),
    );
    map.insert(
        "runtimeVirtualControlsDpadAnchorX".into(),
        fixed_payload(data.virtual_controls_dpad_anchor_x, 3),
    );
    map.insert(
        "runtimeVirtualControlsDpadAnchorY".into(),
        fixed_payload(data.virtual_controls_dpad_anchor_y, 3),
    );
    map.insert(
        "runtimeVirtualControlsFaceAnchorX".into(),
        fixed_payload(data.virtual_controls_face_anchor_x, 3),
    );
    map.insert(
        "runtimeVirtualControlsFaceAnchorY".into(),
        fixed_payload(data.virtual_controls_face_anchor_y, 3),
    );
    map.insert(
        "runtimeVirtualControlsSystemAnchorX".into(),
        fixed_payload(data.virtual_controls_system_anchor_x, 3),
    );
    map.insert(
        "runtimeVirtualControlsSystemAnchorY".into(),
        fixed_payload(data.virtual_controls_system_anchor_y, 3),
    );
    map.insert(
        "runtimeVirtualControlsDpadAnchor".into(),
        anchor_payload(
            data.virtual_controls_dpad_anchor_x,
            data.virtual_controls_dpad_anchor_y,
        ),
    );
    map.insert(
        "runtimeVirtualControlsFaceAnchor".into(),
        anchor_payload(
            data.virtual_controls_face_anchor_x,
            data.virtual_controls_face_anchor_y,
        ),
    );
    map.insert(
        "runtimeVirtualControlsSystemAnchor".into(),
        anchor_payload(
            data.virtual_controls_system_anchor_x,
            data.virtual_controls_system_anchor_y,
        ),
    );
    map.insert(
        "runtimeVirtualControlsJoystickMode".into(),
        json!(data.virtual_controls_joystick_mode),
    );
    map.insert(
        "runtimeVirtualControlsKeyMouseMapping".into(),
        json!(data.virtual_controls_key_mouse_mapping),
    );
    map.insert(
        "runtimeVirtualControlsProfileCodec".into(),
        json!(BUILT_IN_VIRTUAL_CONTROL_PROFILE_CODEC),
    );
    map.insert(
        "runtimeVirtualControlsProfileSummary".into(),
        json!(format!(
            "enabled={} / layout={} / joystick={}",
            data.virtual_controls_enabled,
            data.virtual_controls_layout,
            data.virtual_controls_joystick_mode
        )),
    );
    map.insert("runtimeTouchMode".into(), json!(data.touch_mode));
    map.insert(
        "runtimeTouchGestureMenuEnabled".into(),
        bool_payload(data.touch_gesture_menu_enabled),
    );
    map.insert(
        "runtimeTouchHapticFeedbackEnabled".into(),
        bool_payload(data.touch_haptic_feedback_enabled),
    );
    map.insert(
        "runtimeTouchSensitivity".into(),
        fixed_payload(data.touch_sensitivity, 2),
    );
    map.insert(
        "runtimeTouchDeadZone".into(),
        fixed_payload(data.touch_dead_zone, 2),
    );
    map.insert("runtimeUpscaleMode".into(), json!(data.upscale_mode));
    map.insert(
        "runtimeUpscaleSharpnessLevel".into(),
        int_payload(data.upscale_sharpness_percent),
    );
    let interpolation_enabled = data.frame_interpolation_mode != "off";
    map.insert(
        "runtimeFrameInterpolationMode".into(),
        json!(data.frame_interpolation_mode),
    );
    map.insert(
        "runtimeFrameInterpolationTargetFps".into(),
        int_payload(if interpolation_enabled {
            data.frame_interpolation_target_fps
        } else {
            0
        }),
    );
    map.insert(
        "runtimeFrameInterpolationSyntheticBudget".into(),
        int_payload(if interpolation_enabled {
            data.frame_interpolation_synthetic_budget
        } else {
            -1
        }),
    );
    map.insert(
        "runtimeFrameInterpolationMaxSourceGap".into(),
        int_payload(if interpolation_enabled {
            data.frame_interpolation_max_source_gap
        } else {
            0
        }),
    );
    map.insert(
        "runtimeFrameInterpolationDropLateMode".into(),
        json!(if interpolation_enabled {
            data.frame_interpolation_drop_late_mode.as_str()
        } else {
            "auto"
        }),
    );
    map.insert(
        "runtimeWineProfileLabel".into(),
        json!(
            validated
                .wine_identity
                .as_ref()
                .map(|identity| identity.profile_label)
                .unwrap_or("Native Wine 11 / WineAndroid")
        ),
    );
    map.insert(
        "runtimeWineDetailLabel".into(),
        json!(
            validated
                .wine_identity
                .as_ref()
                .map(|identity| identity.detail_label)
                .unwrap_or("Native Wine 11 系统图形栈")
        ),
    );
    map.insert(
        "runtimeWineCompatibilityLayer".into(),
        json!(data.wine_compatibility_layer),
    );
    map.insert("runtimeWineScreenSize".into(), json!(data.wine_screen_size));
    if !data.wine_language.is_empty() {
        map.insert("runtimeWineLanguage".into(), json!(data.wine_language));
    }
    map.insert(
        "runtimeWineDisplayRenderer".into(),
        json!(data.wine_display_renderer),
    );
    map.insert(
        "runtimeWinePresentMode".into(),
        json!(data.wine_present_mode),
    );
    map.insert(
        "runtimeWineGraphicsDriver".into(),
        json!(data.wine_graphics_driver),
    );
    map.insert(
        "runtimeWineDirectXMode".into(),
        json!(data.wine_direct_x_mode),
    );
    map.insert(
        "runtimeWineCpuTranslator".into(),
        json!(data.wine_cpu_translator),
    );
    map.insert(
        "runtimeWineAudioDriver".into(),
        json!(data.wine_audio_driver),
    );
    map.insert("runtimeWineInputMode".into(), json!(data.wine_input_mode));
    map.insert(
        "runtimeWineCpuCoreLimit".into(),
        json!(data.wine_cpu_core_limit),
    );
    map.insert(
        "runtimeWineSkipIntroVideoDecode".into(),
        bool_payload(data.wine_skip_intro_video_decode),
    );
    map.insert("runtimeWineExtraEnv".into(), json!(data.wine_extra_env));
    map.insert("runtimeWineLaunchArgs".into(), json!(data.wine_launch_args));
    map.insert(
        "runtimeWineDinputDllMode".into(),
        json!(if data.wine_dinput_dll_mode == "disabled" {
            "disabled"
        } else {
            "wine-default"
        }),
    );
    map.insert(
        "runtimeWineDxvkVersion".into(),
        json!(data.wine_dxvk_version),
    );
    map.insert(
        "runtimeWineVkd3dVersion".into(),
        json!(data.wine_vkd3d_version),
    );
    map.insert("runtimeMenuRequired".into(), Value::Bool(true));

    map.insert(
        "selectedGameSourceFileCount".into(),
        json!(sizes.source.file_count),
    );
    map.insert(
        "selectedGameSourceBytes".into(),
        json!(sizes.source.total_bytes),
    );
    map.insert(
        "selectedGameStagingFileCount".into(),
        json!(sizes.staging.file_count),
    );
    map.insert(
        "selectedGameStagingBytes".into(),
        json!(sizes.staging.total_bytes),
    );
    map.insert(
        "selectedEngineAssetPath".into(),
        json!(path_to_string(&sizes.engine_path)),
    );
    map.insert(
        "selectedEngineAssetFileCount".into(),
        json!(sizes.engine.file_count),
    );
    map.insert(
        "selectedEngineAssetBytes".into(),
        json!(sizes.engine.total_bytes),
    );
    map.insert(
        "fullEngineAssetFileCount".into(),
        json!(sizes.full_engine.file_count),
    );
    map.insert(
        "fullEngineAssetBytes".into(),
        json!(sizes.full_engine.total_bytes),
    );
    map.insert(
        "selectedAndroidAbiNativeLibFileCount".into(),
        json!(sizes.abi_libs.file_count),
    );
    map.insert(
        "selectedAndroidAbiNativeLibBytes".into(),
        json!(sizes.abi_libs.total_bytes),
    );
    map.insert(
        "selectedAndroidAbiNativeLibSizeMatrix".into(),
        sizes.abi_matrix.clone(),
    );

    for key in REQUIRED_SNAPSHOT_KEYS_TEXT.split_whitespace() {
        map.entry(key.to_owned())
            .or_insert_with(|| metadata_default(key, data, validated.wine_identity.as_ref()));
    }
    Value::Object(map)
}

fn metadata_default(
    key: &str,
    data: &RuntimeSettingsData,
    identity: Option<&WineRuntimeIdentity>,
) -> Value {
    let wine_mode = data.wine_direct_x_mode.as_str();
    let (dx_label, dx_api, dx_role, dx_backend) = match wine_mode {
        "dxvk" => (
            "DXVK",
            "D3D9-D3D11 -> Vulkan",
            "d3d9-d3d11-vulkan-translator",
            "launcher-owned-dxvk",
        ),
        "vkd3d" => (
            "VKD3D",
            "D3D12 -> Vulkan",
            "d3d12-vulkan-translator",
            "launcher-owned-vkd3d",
        ),
        _ => (
            "WineD3D",
            "D3D -> OpenGL/GDI",
            "opengl-gdi-fallback",
            if data.wine_graphics_driver == "virgl" { "launcher-owned-virgl-wined3d" } else { "launcher-owned-wined3d" },
        ),
    };
    let text = match key {
        "runtimePerformanceLabel" => format!(
            "lowLatency={} batterySaver={}",
            data.low_latency_mode, data.battery_saver_mode
        ),
        "runtimePerformancePolicyLabel" => format!(
            "fps={} queue={} threads={}",
            data.target_fps, data.render_queue_mode, data.thread_policy
        ),
        "runtimeRenderQueueLabel" => data.render_queue_mode.clone(),
        "runtimeThreadPolicyLabel" => data.thread_policy.clone(),
        "runtimeCpuAffinityLabel" => data.cpu_affinity_mode.clone(),
        "runtimeTextureCacheLabel" => data.texture_cache_mode.clone(),
        "runtimePerformanceTuningLabel" => format!(
            "{} / {} / {} / {}",
            data.render_queue_mode, data.thread_policy, data.cpu_affinity_mode, data.texture_cache_mode
        ),
        "runtimeDisplayLabel" => format!(
            "adaptive={} landscape={} vsync={}",
            data.screen_adaptive_enabled, data.auto_landscape_enabled, data.graphics_vsync_mode
        ),
        "runtimeGraphicsVsyncLabel" => data.graphics_vsync_mode.clone(),
        "runtimeGraphicsEvidenceLabel" => format!("export={}", data.graphics_evidence_export_enabled),
        "runtimeGraphicsPolicyLabel" => format!("{} / vsync={}", data.client_renderer, data.graphics_vsync_mode),
        "runtimeRendererBackendCapabilityMatrix" => "android=opengl-es|vulkan|angle-gles|angle-vulkan;windows=d3d11|d3d12|vulkan|opengl|angle-d3d;linux=vulkan|opengl;macos=metal;ios=metal-only".into(),
        "runtimeRendererBackendPackagePolicy" => "selected-backend-only-no-unused-driver-bundles".into(),
        "runtimeRendererBackendRequiredAssetMatrix" => "opengl=platform-egl-gles;vulkan=platform-vulkan-loader;angle=angle-runtime".into(),
        "runtimeGraphicsFrameSyncPolicy" => "vsync=auto|on|off".into(),
        "runtimeGraphicsCachePackagePolicy" => "generated-cache-excluded".into(),
        "runtimeGraphicsShaderPrewarmPolicy" => "runtime-capability-check".into(),
        "runtimeGraphicsTextureUploadPolicy" => "runtime-backend-managed".into(),
        "runtimeGraphicsResolutionScalePolicy" => "runtime-scale-managed".into(),
        "runtimeGraphicsPackageFootprintPolicy" => "slim-selected-engine-selected-abis".into(),
        "runtimeGraphicsPackageSizeBudgetPolicy" => "enumerated-headers-only".into(),
        "runtimeClientRendererLabel" => data.client_renderer.clone(),
        "runtimeClientRendererApi" => data.client_renderer.clone(),
        "runtimeClientRendererFallbackRole" => "runtime-platform-fallback".into(),
        "runtimeClientRendererSupport" => "capability-proof-required".into(),
        "runtimeClientRendererProofState" => "runtime-proof-required".into(),
        "runtimeClientRendererBlocker" => "none".into(),
        "runtimeClientRendererPlatformBackendId" => data.client_renderer.clone(),
        "runtimeClientRendererDisplayName" => data.client_renderer.clone(),
        "runtimeClientRendererPlatformScope" => "android|windows|linux|macos|ios".into(),
        "runtimeClientRendererPlatformProofState" => "runtime-proof-required".into(),
        "runtimeClientRendererPlatformBlocker" => "none".into(),
        "runtimeClientAngleBackendLabel" => data.client_angle_backend.clone(),
        "runtimeClientAngleBackendApi" => data.client_angle_backend.clone(),
        "runtimeClientAngleBackendFallbackRole" => "angle-backend-fallback".into(),
        "runtimeClientAngleBackendSupport" => "capability-proof-required".into(),
        "runtimeClientAngleBackendProofState" => "runtime-proof-required".into(),
        "runtimeClientAngleBackendBlocker" => "none".into(),
        "runtimeClientAngleBackendPlatformBackendId" => data.client_angle_backend.clone(),
        "runtimeClientAngleBackendDisplayName" => data.client_angle_backend.clone(),
        "runtimeClientAngleBackendPlatformScope" => "angle-platform-backend".into(),
        "runtimeClientAngleBackendPlatformProofState" => "runtime-proof-required".into(),
        "runtimeClientAngleBackendPlatformBlocker" => "none".into(),
        "runtimeClientGraphicsPolicyLabel" => format!("{} / {}", data.client_renderer, data.client_angle_backend),
        "runtimeFloatingBallLabel" => format!("opacity={:.2} scale={:.2}", data.floating_ball_opacity, data.floating_ball_scale),
        "runtimeVirtualControlsLabel" => format!("enabled={} layout={}", data.virtual_controls_enabled, data.virtual_controls_layout),
        "runtimeVirtualControlsLayoutPositionLabel" => "runtime-anchor-driven".into(),
        "runtimeVirtualControlsJoystickLabel" => data.virtual_controls_joystick_mode.clone(),
        "runtimeVirtualControlsKeyMouseMappingLabel" => data.virtual_controls_key_mouse_mapping.clone(),
        "runtimeVirtualControlsInteractionLabel" => format!(
            "combo={} longPress={} rapidFire={}",
            data.virtual_controls_combo_keys_enabled,
            data.virtual_controls_long_press_enabled,
            data.virtual_controls_rapid_fire_enabled
        ),
        "runtimeTouchLabel" => data.touch_mode.clone(),
        "runtimeTouchPointerModel" => data.touch_mode.clone(),
        "runtimeTouchTuningLabel" => format!("sensitivity={} deadZone={}", data.touch_sensitivity, data.touch_dead_zone),
        "runtimeEnhancementLabel" => format!("upscale={} interpolation={}", data.upscale_mode, data.frame_interpolation_mode),
        "runtimeEnhancementDisplayLabel" => format!("upscale={} interpolation={}", data.upscale_mode, data.frame_interpolation_mode),
        "runtimeUpscaleLabel" => data.upscale_mode.clone(),
        "runtimeUpscaleAlgorithm" => data.upscale_mode.clone(),
        "runtimeUpscaleAvailabilityState" => if data.upscale_mode == "off" { "disabled" } else { "runtime-capability-check" }.into(),
        "runtimeUpscaleAvailabilityReason" => "runtime-renderer-capability".into(),
        "runtimeUpscaleFallbackRole" => "disable-with-runtime-reason".into(),
        "runtimeUpscaleProofState" => "runtime-proof-required".into(),
        "runtimeUpscaleBlocker" => if data.upscale_mode == "off" { "none" } else { "runtime-renderer-capability" }.into(),
        "runtimeUpscaleAvailabilityMatrix" => "off=disabled;selected=runtime-capability-check".into(),
        "runtimeUpscalePackageSizePolicy" => "builtin-shader-no-model-assets".into(),
        "runtimeUpscaleModelAssetPolicy" => "no-model-assets-bundled".into(),
        "runtimeUpscaleRequiredAssetMatrix" => "selected=runtime-capability-check".into(),
        "runtimeUpscalePlatformSupportMatrix" => "android|windows|wine=runtime-capability-check".into(),
        "runtimeUpscaleQualityPreset" => data.upscale_mode.clone(),
        "runtimeUpscaleResolutionScale" => "runtime-managed".into(),
        "runtimeUpscalePerformanceProfile" => "runtime-managed".into(),
        "runtimeFrameInterpolationLabel" => data.frame_interpolation_mode.clone(),
        "runtimeFrameInterpolationAlgorithm" => data.frame_interpolation_mode.clone(),
        "runtimeFrameInterpolationAvailabilityState" => if data.frame_interpolation_mode == "off" { "disabled" } else { "runtime-capability-check" }.into(),
        "runtimeFrameInterpolationAvailabilityReason" => "runtime-renderer-capability".into(),
        "runtimeFrameInterpolationProofScope" => "renderer-synthetic-submission-required".into(),
        "runtimeFrameInterpolationLaunchProof" => "runtime-renderer-status-required".into(),
        "runtimeFrameInterpolationFramePacingGate" => "renderer-display-cadence".into(),
        "runtimeFrameInterpolationFrameMetricsGate" => "physical-presentation-evidence-required".into(),
        "runtimeFrameInterpolationBlocker" => if data.frame_interpolation_mode == "off" { "none" } else { "runtime-renderer-capability" }.into(),
        "runtimeFrameInterpolationFallback" => "original-frame".into(),
        "runtimeFrameInterpolationAvailabilityMatrix" => "off=disabled;selected=runtime-capability-check".into(),
        "runtimeFrameInterpolationPackagePolicy" => "builtin-shaders-no-model-assets".into(),
        "runtimeFrameInterpolationTuningLabel" => data.frame_interpolation_mode.clone(),
        "runtimeWineGraphicsDriverLabel" => data.wine_graphics_driver.clone(),
        "runtimeWineGraphicsDriverApi" => "device-managed".into(),
        "runtimeWineGraphicsDriverFallbackRole" => "fixed-system-driver".into(),
        "runtimeWineGraphicsDriverSupport" => "abi-selected-route".into(),
        "runtimeWineGraphicsDriverProofState" => "runtime-proof-required".into(),
        "runtimeWineGraphicsDriverPlatformBackendId" => data.wine_graphics_driver.clone(),
        "runtimeWineGraphicsDriverDisplayName" => data.wine_graphics_driver.clone(),
        "runtimeWineGraphicsDriverPlatformScope" => "android-direct-wine".into(),
        "runtimeWineGraphicsDriverPlatformProofState" => "physical-runtime-proof-required".into(),
        "runtimeWineGraphicsDriverBlocker" => "physical-runtime-proof-required".into(),
        "runtimeWineGraphicsDriverPerAbiWineBlocker" => "selected-abi=physical-runtime-proof-required".into(),
        "runtimeWineDirectXModeLabel" | "runtimeWineDirectXModeDisplayName" => dx_label.into(),
        "runtimeWineDirectXApi" => dx_api.into(),
        "runtimeWineDirectXFallbackRole" => dx_role.into(),
        "runtimeWineDirectXSupport" => "runtime-payload-and-launch-proof-required".into(),
        "runtimeWineDirectXProofState" => "physical-runtime-proof-required".into(),
        "runtimeWineDirectXModePlatformBackendId" => dx_backend.into(),
        "runtimeWineDirectXModePlatformScope" => "android-direct-wine".into(),
        "runtimeWineDirectXModePlatformProofState" => "physical-runtime-proof-required".into(),
        "runtimeWineDirectXModeBlocker" => "physical-runtime-proof-required".into(),
        "runtimeWineDirectXModePerAbiWineBlocker" => "selected-abi=physical-runtime-proof-required".into(),
        _ => {
            if let Some(identity) = identity {
                format!("{} / {}", key, identity.profile_label)
            } else {
                format!("direct-package:{key}")
            }
        }
    };
    Value::String(text)
}
