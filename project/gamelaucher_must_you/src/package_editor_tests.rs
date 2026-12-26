    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "gamelauncher-package-editor-test-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fixed_time() -> OffsetDateTime {
        OffsetDateTime::parse("2026-01-02T03:04:05.123456Z", &Rfc3339).unwrap()
    }

    fn game_dir(root: &Path) -> PathBuf {
        let game = root.join("game");
        fs::create_dir_all(game.join("data")).unwrap();
        fs::write(game.join("startup.tjs"), b"startup").unwrap();
        fs::write(game.join("data").join("asset.bin"), b"12345").unwrap();
        game
    }

    fn valid_profile() -> Value {
        json!({
            "id": "profile-1",
            "name": "Demo controls",
            "elements": [
                {"id":"move","type":"dpad","label":"方向","action":"wasd","x":0.05,"y":0.62,"width":0.22,"height":0.30},
                {"id":"ok","type":"button","label":"A","action":"enter","x":0.84,"y":0.66,"width":0.12,"height":0.12},
                {"id":"mouse","type":"touchpad","label":"触摸板","action":"mouse_relative","x":0.32,"y":0.18,"width":0.36,"height":0.32}
            ]
        })
    }

    fn base_result(game: &Path) -> PackageGameEditorResult {
        PackageGameEditorResult {
            source_path: path_to_string(game),
            package_path: path_to_string(game),
            engine: GameEngineType::Kr2,
            runtime_variant: None,
            start_file: Some("startup.tjs".into()),
            target_platform: RuntimePlatform::Android,
            selected_android_abis: vec![AndroidAbi::Arm64V8a],
            customization: DirectPackageCustomization {
                application_id: Some("org.example.demo".into()),
                game_title: Some("Demo".into()),
                icon_path: None,
                virtual_control_profile: None,
                android_package: AndroidPackageCustomization {
                    version_name: Some("1.2.0".into()),
                    version_code: Some(12),
                    min_sdk: Some(24),
                    target_sdk: Some(36),
                },
            },
            runtime_settings: json!({
                "screenAdaptiveEnabled": true,
                "targetFps": 90,
                "wineDirectXMode": "vkd3d",
                "upscaleMode": "lanczos2"
            }),
        }
    }

    fn wine_result(game: &Path, abi: AndroidAbi, min_sdk: i32) -> PackageGameEditorResult {
        let mut result = base_result(game);
        result.engine = GameEngineType::Windows;
        result.start_file = Some("Game.exe".into());
        result.selected_android_abis = vec![abi];
        result.customization.android_package.min_sdk = Some(min_sdk);
        result
    }

    fn error_code<T: fmt::Debug>(result: PackageEditorResult<T>) -> String {
        result.expect_err("expected validation error").code
    }

    #[test]
    fn windows_plans_fail_fast_before_writing() {
        let plans = windows_target_plans();
        let allowed = |platform| {
            plans
                .iter()
                .find(|plan| plan.platform == platform)
                .unwrap()
                .allowed
        };
        assert!(allowed(RuntimePlatform::Android));
        assert!(allowed(RuntimePlatform::Windows));
        assert!(!allowed(RuntimePlatform::Linux));
        assert!(!allowed(RuntimePlatform::Macos));
        assert!(!allowed(RuntimePlatform::Ios));
        assert_eq!(
            builder_selection_for(RuntimePlatform::Android).unwrap().action,
            "PackageGameLaucherApk"
        );
        assert_eq!(
            builder_selection_for(RuntimePlatform::Windows).unwrap().action,
            "PackageWindowsExe"
        );

        let temp = TempDir::new();
        let game = game_dir(temp.path());
        let output = temp.path().join("requests");
        for platform in [
            RuntimePlatform::Linux,
            RuntimePlatform::Macos,
            RuntimePlatform::Ios,
        ] {
            let mut result = base_result(&game);
            result.target_platform = platform;
            let error = write_package_request_at(
                &result,
                &result.runtime_settings,
                &output,
                fixed_time(),
                PackageHost::Windows,
            )
            .unwrap_err();
            assert_eq!(error.code, "wrong_host");
            assert!(!output.exists(), "fail-fast must not create output files");
        }
    }

    #[test]
    fn validation_rejects_bad_source_entry_abi_customization_and_profile() {
        let temp = TempDir::new();
        let game = game_dir(temp.path());
        let host = PackageHost::Windows;

        let mut result = base_result(&game);
        result.start_file = None;
        assert_eq!(error_code(validate_package_editor_result(&result, &result.runtime_settings, host)), "missing_start_file");

        for bad in ["../evil.exe", "C:/evil.exe", "/evil.exe", "a/../../b.exe"] {
            let mut result = base_result(&game);
            result.start_file = Some(bad.into());
            assert_eq!(error_code(validate_package_editor_result(&result, &result.runtime_settings, host)), "invalid_start_file");
        }

        let mut result = base_result(&game);
        result.selected_android_abis = vec![AndroidAbi::Arm64V8a, AndroidAbi::ArmeabiV7a];
        assert_eq!(error_code(validate_package_editor_result(&result, &result.runtime_settings, host)), "abi_count");

        let mut result = base_result(&game);
        result.runtime_settings["virtualControlsEnabled"] = json!(true);
        assert_eq!(
            error_code(validate_package_editor_result(&result, &result.runtime_settings, host)),
            "virtual_controls_profile_required"
        );
        result.customization.virtual_control_profile = Some(json!({"id": "x", "elements": []}));
        assert_eq!(
            error_code(validate_package_editor_result(&result, &result.runtime_settings, host)),
            "invalid_virtual_control_profile"
        );

        let mut result = base_result(&game);
        result.customization.game_title = Some("x".repeat(81));
        assert_eq!(error_code(validate_package_editor_result(&result, &result.runtime_settings, host)), "invalid_game_title");
        let mut result = base_result(&game);
        result.customization.application_id = Some("bad-id".into());
        assert_eq!(error_code(validate_package_editor_result(&result, &result.runtime_settings, host)), "invalid_application_id");
        let icon = temp.path().join("icon.txt");
        fs::write(&icon, b"icon").unwrap();
        let mut result = base_result(&game);
        result.customization.icon_path = Some(path_to_string(&icon));
        assert_eq!(error_code(validate_package_editor_result(&result, &result.runtime_settings, host)), "unsupported_icon_format");

        let mut result = base_result(&game);
        result.customization.android_package.min_sdk = Some(31);
        result.customization.android_package.target_sdk = Some(30);
        assert_eq!(error_code(validate_package_editor_result(&result, &result.runtime_settings, host)), "target_sdk_below_min_sdk");
        let mut result = base_result(&game);
        result.customization.android_package.min_sdk = Some(23);
        assert_eq!(error_code(validate_package_editor_result(&result, &result.runtime_settings, host)), "invalid_android_min_sdk");

        let archive = temp.path().join("game.zip");
        fs::write(&archive, b"PK").unwrap();
        let selection = PackageGameSourceSelection {
            source_path: path_to_string(&archive),
            package_path: path_to_string(&archive),
            engine: GameEngineType::Kr2,
            runtime_variant: None,
            suggested_title: "Demo".into(),
        };
        assert_eq!(selection.validate().unwrap_err().code, "invalid_package_root");
    }

    #[test]
    fn zip_source_requires_confirmed_extracted_directory() {
        let temp = TempDir::new();
        let archive = temp.path().join("game.zip");
        fs::write(&archive, b"PK\x03\x04").unwrap();
        let extracted = temp.path().join("extracted");
        fs::create_dir_all(&extracted).unwrap();
        let error = resolve_package_source(&path_to_string(&archive), &path_to_string(&archive))
            .unwrap_err();
        assert_eq!(error.code, "invalid_package_root");
        let resolved = resolve_package_source(
            &path_to_string(&archive),
            &path_to_string(&extracted),
        )
        .unwrap();
        assert_eq!(resolved.selected_game_source_kind, "zip-archive");
        assert_eq!(resolved.selected_game_path, path_to_string(&extracted));
        assert_eq!(resolved.selected_game_source_path, path_to_string(&archive));
    }

    #[test]
    fn wine_runtime_sdk_abi_and_profile_requirements_are_enforced() {
        let temp = TempDir::new();
        let game = game_dir(temp.path());
        fs::write(game.join("Game.exe"), b"exe").unwrap();
        let host = PackageHost::Windows;

        let mut result = wine_result(&game, AndroidAbi::Arm64V8a, 28);
        assert_eq!(
            error_code(validate_package_editor_result(&result, &result.runtime_settings, host)),
            "min_sdk_below_wine_runtime"
        );
        result.customization.android_package.min_sdk = Some(29);
        let manifest = prepare_package_request_for_host(
            &result,
            &result.runtime_settings,
            fixed_time(),
            host,
        )
        .unwrap()
        .manifest;
        assert_eq!(manifest["packageMinSdk"], json!(29));
        assert_eq!(manifest["runtimeSettingsSnapshot"]["runtimeWineCompatibilityLayer"], json!("proton10-gamelauncher-modern"));
        assert_eq!(manifest["runtimeSettingsSnapshot"]["runtimeWineCpuTranslator"], json!("box64"));

        let mut result = wine_result(&game, AndroidAbi::ArmeabiV7a, 30);
        assert_eq!(
            error_code(validate_package_editor_result(&result, &result.runtime_settings, host)),
            "min_sdk_below_wine_runtime"
        );
        result.customization.android_package.min_sdk = Some(31);
        let manifest = prepare_package_request_for_host(
            &result,
            &result.runtime_settings,
            fixed_time(),
            host,
        )
        .unwrap()
        .manifest;
        assert_eq!(manifest["packageMinSdk"], json!(31));
        assert_eq!(manifest["runtimeSettingsSnapshot"]["runtimeWineCompatibilityLayer"], json!("wine9.2-legacy"));
        assert_eq!(manifest["runtimeSettingsSnapshot"]["runtimeWineCpuTranslator"], json!("box86"));

        let result = wine_result(&game, AndroidAbi::X86_64, 36);
        assert_eq!(
            error_code(validate_package_editor_result(&result, &result.runtime_settings, host)),
            "abi_not_for_windows_wine"
        );

        let mut result = base_result(&game);
        result.customization.virtual_control_profile = Some(valid_profile());
        result.runtime_settings["virtualControlsEnabled"] = json!(true);
        let manifest = prepare_package_request_for_host(
            &result,
            &result.runtime_settings,
            fixed_time(),
            host,
        )
        .unwrap()
        .manifest;
        assert_eq!(manifest["builtInVirtualControlProfileCodec"], json!(BUILT_IN_VIRTUAL_CONTROL_PROFILE_CODEC));
        assert!(manifest["builtInVirtualControlProfile"].is_object());
        assert_eq!(manifest["runtimeSettingsSnapshot"]["runtimeVirtualControlsEnabled"], json!("1"));
        assert_eq!(manifest["runtimeSettingsSnapshot"]["runtimeVirtualControlsDpadAnchorX"], json!("0.160"));
    }

    #[test]
    fn value_and_appsettings_shaped_inputs_produce_complete_request() {
        #[derive(Serialize)]
        struct AppSettingsShaped {
            dark: bool,
            screen_adaptive_enabled: bool,
            target_fps: i32,
            virtual_controls_enabled: bool,
            pc_engine: PcEngineShaped,
        }
        #[derive(Serialize)]
        struct PcEngineShaped {
            desktop_width: i32,
            desktop_height: i32,
            direct_x_mode: &'static str,
            dxvk_version: &'static str,
            vkd3d_version: &'static str,
            environment: &'static str,
            launch_arguments: &'static str,
        }
        let temp = TempDir::new();
        let game = game_dir(temp.path());
        fs::write(game.join("Game.exe"), b"renpy").unwrap();
        let mut result = base_result(&game);
        result.engine = GameEngineType::Renpy;
        result.runtime_variant = Some(GameRuntimeVariant::Renpy8);
        result.start_file = Some("Game.exe".into());
        result.customization.android_package.min_sdk = Some(29);
        let app_settings = AppSettingsShaped {
            dark: false,
            screen_adaptive_enabled: false,
            target_fps: 120,
            virtual_controls_enabled: false,
            pc_engine: PcEngineShaped {
                desktop_width: 1600,
                desktop_height: 900,
                direct_x_mode: "dxvk",
                dxvk_version: "2.4.1-gplasync",
                vkd3d_version: "2.14.1",
                environment: "WINEDEBUG=+seh",
                launch_arguments: "--window",
            },
        };
        let manifest = prepare_package_request_for_host(
            &result,
            &app_settings,
            fixed_time(),
            PackageHost::Windows,
        )
        .unwrap()
        .manifest;
        let snapshot = &manifest["runtimeSettingsSnapshot"];
        let required = REQUIRED_SNAPSHOT_KEYS_TEXT.split_whitespace().collect::<HashSet<_>>();
        assert!(required.len() >= 188);
        for key in &required {
            assert!(snapshot.get(*key).is_some(), "snapshot missing {key}");
        }
        assert_eq!(snapshot["runtimeMenuRequired"], json!(true));
        assert_eq!(snapshot["runtimeScreenAdaptiveEnabled"], json!("0"));
        assert_eq!(snapshot["runtimeTargetFps"], json!("120"));
        assert_eq!(snapshot["runtimeWineDirectXMode"], json!("dxvk"));
        assert_eq!(snapshot["runtimeWineScreenSize"], json!("1600x900"));
        assert_eq!(snapshot["runtimeWineExtraEnv"], json!("WINEDEBUG=+seh"));

        let explicit_value = json!({
            "targetFps": 144,
            "upscaleMode": "lanczos2",
            "wineDirectXMode": "vkd3d",
            "wineScreenSize": "1920x1080"
        });
        let value_manifest = prepare_package_request_for_host(
            &result,
            &explicit_value,
            fixed_time(),
            PackageHost::Windows,
        )
        .unwrap()
        .manifest;
        let value_snapshot = &value_manifest["runtimeSettingsSnapshot"];
        assert_eq!(value_snapshot["runtimeTargetFps"], json!("144"));
        assert_eq!(value_snapshot["runtimeUpscaleMode"], json!("lanczos2"));
        assert_eq!(value_snapshot["runtimeWineDirectXMode"], json!("vkd3d"));
        assert_eq!(value_snapshot["source"], json!("direct-package-runtime-menu"));

        assert_eq!(manifest["format"], json!(1));
        assert_eq!(manifest["source"], json!("GameLaucher"));
        assert_eq!(manifest["engine"], json!("renpy"));
        assert_eq!(manifest["engineLabel"], json!("Ren'Py"));
        assert_eq!(manifest["runtimeVariant"], json!("renpy-8"));
        assert_eq!(manifest["requestedEngine"], json!("renpy"));
        assert_eq!(manifest["selectedEngine"], json!("renpy"));
        assert_eq!(manifest["engineSelection"], json!("engine_selection_explicit=renpy"));
        assert_eq!(manifest["gameKind"], json!("directory"));
        assert_eq!(manifest["selectedGameSourceKind"], json!("directory"));
        assert_eq!(manifest["selectedGameSourceFileCount"], json!(3));
        assert_eq!(manifest["selectedGameSourceBytes"], json!(17));
        assert_eq!(manifest["title"], json!("Demo"));
        assert_eq!(manifest["packageMetadataSource"], json!("package-editor"));
        assert_eq!(manifest["packageApplicationId"], json!("org.example.demo"));
        assert_eq!(manifest["packageVersionName"], json!("1.2.0"));
        assert_eq!(manifest["packageVersionCode"], json!(12));
        assert_eq!(manifest["packageCompileSdk"], json!(36));
        assert_eq!(manifest["packageOutputFormat"], json!("apk"));
        assert_eq!(manifest["packageSigningMode"], json!("on-device-or-debug-certificate"));
        assert_eq!(manifest["selectedStartFile"], json!("Game.exe"));
        assert_eq!(manifest["selectedStartFileSource"], json!("explicit"));
        assert_eq!(manifest["autoDetectStartFileAttempted"], json!(false));
        assert_eq!(manifest["directPackageTargetPlatform"], json!("Android"));
        assert_eq!(manifest["directPackageTargetAllowed"], json!(true));
        assert_eq!(manifest["directPackageSelectedAndroidAbis"], json!(["arm64-v8a"]));
        assert_eq!(manifest["runtimeReadiness"]["noFakeRuntime"], json!(true));
        assert_eq!(manifest["androidAbiAvailability"]["allAndroidAbis"], json!(["arm64-v8a", "armeabi-v7a", "x86_64"]));
        assert_eq!(manifest["builder"], json!("command/Invoke-EngineApkPackager.ps1"));
        assert_eq!(manifest["builderAction"], json!("PackageGameLaucherApk"));
        assert_eq!(manifest["producedArtifact"], json!(false));

        result.target_platform = RuntimePlatform::Windows;
        let windows_manifest = prepare_package_request_for_host(
            &result,
            &explicit_value,
            fixed_time(),
            PackageHost::Windows,
        )
        .unwrap()
        .manifest;
        assert_eq!(windows_manifest["builder"], json!("command/Invoke-CrossPlatformGamePackager.ps1"));
        assert_eq!(windows_manifest["builderAction"], json!("PackageWindowsExe"));
    }

    #[test]
    fn writes_request_atomically_with_safe_title_and_duplicate_guard() {
        let temp = TempDir::new();
        let game = game_dir(temp.path());
        let mut result = base_result(&game);
        result.customization.game_title = Some("A/B: C?".into());
        let output = temp.path().join("requests");
        let written = write_package_request_at(
            &result,
            &result.runtime_settings,
            &output,
            fixed_time(),
            PackageHost::Windows,
        )
        .unwrap();
        assert_eq!(
            written.file_name,
            "A-B-C-kr2-2026-01-02T03-04-05-123456Z.json"
        );
        assert!(!written.produced_artifact());
        assert!(written.request_path.is_file());
        let persisted = fs::read_to_string(&written.request_path).unwrap();
        let parsed: Value = serde_json::from_str(&persisted).unwrap();
        assert_eq!(parsed, written.manifest);
        assert_eq!(parsed["producedArtifact"], json!(false));
        assert!(fs::read_dir(&output)
            .unwrap()
            .flatten()
            .all(|entry| !entry.file_name().to_string_lossy().ends_with(".tmp")));
        let again = write_package_request_at(
            &result,
            &result.runtime_settings,
            &output,
            fixed_time(),
            PackageHost::Windows,
        )
        .unwrap_err();
        assert_eq!(again.code, "request_already_exists");
        assert_eq!(fs::read_to_string(&written.request_path).unwrap(), persisted);
    }

