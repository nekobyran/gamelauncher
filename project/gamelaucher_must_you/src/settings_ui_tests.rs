    use super::*;
    use rustui::{
        core::UiTree,
        flutterdesign::controls::AppMaterialDialogMotion,
        material::{Density, ThemeConfig},
    };

    fn snapshot(view: View, width: f32, height: f32) -> Snapshot {
        let mut tree = UiTree::default();
        tree.reconcile(View::group("test-root", [view])).unwrap();
        tree.layout(Size::new(width, height), |_, size, _| {
            Size::new(size, if size >= 48.0 { 48.0 } else { 20.0 })
        })
        .unwrap();
        tree.snapshot(1)
    }

    fn assert_has(snapshot: &Snapshot, key: &str) {
        if !snapshot
            .nodes
            .iter()
            .any(|node| node.key == key || node.key.ends_with(key))
        {
            let mut keys: Vec<&str> = snapshot.nodes.iter().map(|node| node.key.as_str()).collect();
            keys.sort_unstable();
            panic!("missing shared-component key {key}; visible keys: {keys:?}");
        }
    }

    #[test]
    fn defaults_labels_and_normalization_match_flutter_runtime_settings() {
        let mut settings = AppSettings::default();
        assert_eq!(settings.text_scale, 1.0);
        assert!(settings.follow_system_theme);
        assert_eq!(settings.color_preset, "defaultPurple");
        assert_eq!(settings.page_switch_animation_style, "slide");
        assert_eq!(settings.top_route_animation_style, "fade");
        assert!(settings.screen_adaptive_enabled);
        assert!(settings.auto_landscape_enabled);
        assert_eq!(settings.client_renderer, "opengl");
        assert_eq!(settings.target_fps, 60);
        assert!(!settings.fps_limit_enabled);
        assert_eq!(settings.upscale_sharpness_percent, 45);
        assert_eq!(settings.frame_interpolation_synthetic_budget, -1);
        assert_eq!(settings.floating_ball_opacity, 0.72);
        assert_eq!(settings.runtime_side_bar_width, 320.0);
        assert_eq!(settings.virtual_controls_safe_margin, 18.0);
        assert_eq!(settings.touch_mode, "direct");
        assert_eq!(settings.wine_direct_x_mode, "wined3d");
        assert_eq!(settings.fps_limit_label(), "unlimited fps");
        assert_eq!(settings.touch_mode_label(), "直接触屏");

        settings.text_scale = 9.0;
        settings.target_fps = 61;
        settings.client_renderer = "invalid".into();
        settings.touch_dead_zone = -3.0;
        settings.frame_interpolation_target_fps = 77;
        settings.normalize();
        assert_eq!(settings.text_scale, 1.5);
        assert_eq!(settings.target_fps, 60);
        assert_eq!(settings.client_renderer, "opengl");
        assert_eq!(settings.touch_dead_zone, 0.0);
        assert_eq!(settings.frame_interpolation_target_fps, 0);
    }

    #[test]
    fn settings_round_trip_uses_the_same_values_and_bounds() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "must-you-settings-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("appearance.json");
        let mut settings = AppSettings::default();
        settings.color_preset = "animekoGreen".into();
        settings.fps_limit_enabled = true;
        settings.target_fps = 144;
        settings.upscale_sharpness_percent = 73;
        settings.touch_sensitivity = 1.4;
        settings.virtual_controls_layout = "galgame".into();
        settings.save_to(&path).unwrap();
        let loaded = AppSettings::load_from(&path).unwrap();
        assert_eq!(loaded.color_seed(), [0x3e, 0x69, 0x2e]);
        assert_eq!(loaded.target_fps, 144);
        assert_eq!(loaded.upscale_sharpness_percent, 73);
        assert_eq!(loaded.touch_sensitivity, 1.4);
        assert_eq!(loaded.virtual_controls_layout, "galgame");

        std::fs::write(
            &path,
            br#"{"text_scale":99.0,"target_fps":61,"touch_dead_zone":99.0,"client_renderer":"bogus"}"#,
        )
        .unwrap();
        let repaired = AppSettings::load_from(&path).unwrap();
        assert_eq!(repaired.text_scale, 1.5);
        assert_eq!(repaired.target_fps, 60);
        assert_eq!(repaired.touch_dead_zone, 24.0);
        assert_eq!(repaired.client_renderer, "opengl");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn all_eleven_source_categories_map_to_real_shared_controls() {
        let theme = Theme::new(ThemeConfig {
            density: Density::Standard,
            reduce_motion: true,
            ..ThemeConfig::default()
        });
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let settings = AppSettings::default();
        let mut ui = SettingsUi::new();
        let expected = [
            ["settings.text_scale.slider", "settings.color.0.choice.defaultPurple"],
            ["display.screen_adaptive.switch", "settings.field.display.vsync/trigger"],
            ["performance.fps_limit.switch", "settings.performance.metrics"],
            ["upscale.sharpness.slider", "settings.field.upscale.mode/trigger"],
            ["settings.field.interpolation.mode/trigger", "settings.field.interpolation.target_fps/trigger"],
            ["floating.opacity.slider", "settings.field.floating.icon/trigger"],
            ["translation.auto.switch", "settings.field.translation.interval/trigger"],
            ["virtual.enabled.switch", "settings.virtual-controls.editor.open"],
            ["touch.sensitivity.slider", "settings.field.touch.mode/trigger"],
            ["settings.field.wine.directx/trigger", "settings.wine.config"],
            ["settings.pc-engine.open.open", "settings.pc-engine.manifest-note"],
        ];
        assert_eq!(ui.page.categories.len(), 11);
        for (index, keys) in expected.iter().enumerate() {
            ui.page.set_selected(index, true);
            let view = ui.view_page(1280.0, 820.0, &theme, &mut font, &settings, true);
            let snap = snapshot(view, 1280.0, 820.0);
            for key in keys {
                assert_has(&snap, key);
            }
        }
        for (_, label) in CATEGORIES {
            assert!(ui.page.categories.iter().any(|category| category.label == label));
        }
    }

    #[test]
    fn dropdown_uses_shared_overlay_and_applies_selected_runtime_value() {
        let theme = Theme::new(ThemeConfig {
            density: Density::Standard,
            reduce_motion: true,
            ..ThemeConfig::default()
        });
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let mut settings = AppSettings::default();
        let mut ui = SettingsUi::new();
        ui.page.set_selected(1, true);
        let before = snapshot(
            ui.view_page(1280.0, 820.0, &theme, &mut font, &settings, true),
            1280.0,
            820.0,
        );
        let base = "settings.field.display.vsync";
        assert_has(&before, &format!("{base}/trigger"));
        assert!(ui.sync_overlay_snapshot(&before));
        let outcome = ui.update(
            &Command::Click {
                key: format!("{base}/trigger"),
            },
            &mut settings,
            true,
            AppMaterialDialogMotion::default(),
        );
        assert_eq!(outcome, SettingsUiOutcome::Changed);
        let host = ui.view_page(1280.0, 820.0, &theme, &mut font, &settings, true);
        let mounted = ui.mount_overlay(
            host,
            1280.0,
            820.0,
            &theme,
            &mut font,
            true,
        );
        let overlay = snapshot(mounted, 1280.0, 820.0);
        assert_has(&overlay, &format!("{base}/menu"));
        let item = format!("{base}/item/id/off");
        assert_has(&overlay, &item);
        let outcome = ui.update(
            &Command::Click { key: item },
            &mut settings,
            true,
            AppMaterialDialogMotion::default(),
        );
        assert_eq!(outcome, SettingsUiOutcome::Changed);
        assert_eq!(settings.graphics_vsync_mode, "off");
        assert!(ui.dropdowns.get("display.vsync").is_some_and(|state| !state.menu.is_open()));
    }

    #[test]
    fn shared_switch_slider_color_chip_and_restore_dialog_update_settings() {
        let mut settings = AppSettings::default();
        settings.screen_translation.auto_translate_enabled = true;
        settings.pc_engine.launch_arguments = "--keep-me".into();
        let mut ui = SettingsUi::new();
        for command in [
            Command::ChangeBool {
                key: "performance.fps_limit".into(),
                value: true,
            },
            Command::ChangeNumber {
                key: "upscale.sharpness".into(),
                value: 70.4,
            },
            Command::ChangeNumber {
                key: "touch.dead_zone".into(),
                value: 99.0,
            },
            Command::Click {
                key: "settings.color.1.choice.animekoGreen".into(),
            },
        ] {
            assert_eq!(
                ui.update(&command, &mut settings, true, AppMaterialDialogMotion::default()),
                SettingsUiOutcome::Changed
            );
        }
        assert!(settings.fps_limit_enabled);
        assert_eq!(settings.upscale_sharpness_percent, 70);
        assert_eq!(settings.touch_dead_zone, 24.0);
        assert_eq!(settings.color_preset, "animekoGreen");

        let restore = ui.page.restore_key();
        ui.update(
            &Command::Click { key: restore },
            &mut settings,
            false,
            AppMaterialDialogMotion::Spatial,
        );
        assert!(ui.has_dialog());
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let mounted = ui.mount_dialog(View::group("host", []), 1280.0, 820.0, &theme, &mut font);
        let snap = snapshot(mounted, 1280.0, 820.0);
        assert_has(&snap, "settings.restore/dialog");
        assert_has(&snap, "settings.restore.confirm");
        assert_has(&snap, "settings.restore.cancel");
        ui.update(
            &Command::Click {
                key: "settings.restore.confirm".into(),
            },
            &mut settings,
            false,
            AppMaterialDialogMotion::Spatial,
        );
        assert!(!settings.fps_limit_enabled);
        assert_eq!(settings.color_preset, "defaultPurple");
        assert_eq!(settings.touch_dead_zone, 0.0);
        assert!(settings.screen_translation.auto_translate_enabled);
        assert_eq!(settings.pc_engine.launch_arguments, "--keep-me");
    }

    #[test]
    fn translation_profile_dialog_validates_persists_profile_and_protects_secret() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "must-you-translation-ui-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let mut ui = SettingsUi::new();
        ui.secret_store =
            crate::translation_secret_store::TranslationSecretStore::at(root.join("secrets.json"));
        let mut settings = AppSettings::default();
        assert_eq!(
            ui.update(
                &Command::Click {
                    key: "translation.add".into(),
                },
                &mut settings,
                true,
                AppMaterialDialogMotion::default(),
            ),
            SettingsUiOutcome::Changed
        );
        assert!(ui.has_dialog());
        for (key, value) in [
            ("translation.profile.name", "视觉模型"),
            ("translation.profile.endpoint", "https://api.example.com/v1"),
            ("translation.profile.model", "gpt-vision"),
            ("translation.profile.credential", "sk-ui-test-not-real"),
        ] {
            assert_eq!(
                ui.update(
                    &Command::ChangeText {
                        key: key.into(),
                        value: value.into(),
                    },
                    &mut settings,
                    true,
                    AppMaterialDialogMotion::default(),
                ),
                SettingsUiOutcome::Changed
            );
        }
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let mounted = ui.mount_dialog(View::group("host", []), 1280.0, 900.0, &theme, &mut font);
        let snap = snapshot(mounted, 1280.0, 900.0);
        for key in [
            "translation.profile.dialog/dialog",
            "translation.profile.name",
            "translation.profile.credential",
            "translation.profile.save",
        ] {
            assert_has(&snap, key);
        }
        ui.update(
            &Command::Click {
                key: "translation.profile.save".into(),
            },
            &mut settings,
            true,
            AppMaterialDialogMotion::default(),
        );
        assert_eq!(settings.screen_translation.profiles.len(), 1);
        let profile_id = settings.screen_translation.profiles[0].id.clone();
        assert_eq!(settings.screen_translation.profiles[0].display_name(), "视觉模型");
        assert_eq!(
            settings.screen_translation.active_profile_id.as_deref(),
            Some(profile_id.as_str())
        );
        assert_eq!(
            ui.secret_store.read_api_key(&profile_id).unwrap().as_deref(),
            Some("sk-ui-test-not-real")
        );
        let raw = std::fs::read_to_string(root.join("secrets.json")).unwrap();
        assert!(!raw.contains("sk-ui-test-not-real"));

        ui.page.set_selected(6, true);
        let view = ui.view_page(1280.0, 900.0, &theme, &mut font, &settings, true);
        let snap = snapshot(view, 1280.0, 900.0);
        assert_has(&snap, &format!("translation.profile.select.{profile_id}.radio"));
        assert_has(&snap, &format!("translation.profile.edit.{profile_id}"));
        assert_has(&snap, &format!("translation.profile.delete.{profile_id}"));

        ui.update(
            &Command::Click {
                key: format!("translation.profile.delete.{profile_id}"),
            },
            &mut settings,
            true,
            AppMaterialDialogMotion::default(),
        );
        assert!(matches!(ui.dialog_kind, Some(SettingsDialog::DeleteProfile { .. })));
        ui.update(
            &Command::Click {
                key: "translation.profile.confirm_delete".into(),
            },
            &mut settings,
            true,
            AppMaterialDialogMotion::default(),
        );
        assert!(settings.screen_translation.profiles.is_empty());
        assert_eq!(ui.secret_store.read_api_key(&profile_id).unwrap(), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn pc_engine_page_maps_all_nine_categories_to_shared_controls() {
        let theme = Theme::new(ThemeConfig {
            density: Density::Standard,
            reduce_motion: true,
            ..ThemeConfig::default()
        });
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let settings = AppSettings::default();
        let mut ui = SettingsUi::new();
        let expected = [
            ["pc.field.launch_path", "settings.field.pc.language/trigger"],
            ["settings.field.pc.resolution/trigger", "pc.container.dpi"],
            ["settings.field.pc.directx/trigger", "pc.graphics.vram"],
            ["pc.compatibility.layer", "pc.compatibility.cores"],
            ["pc.backup.auto", "pc.backup.now"],
            ["pc.components.mono", "pc.components.vcredist_2005_2022"],
            ["pc.field.wine_debug_channels", "pc.developer.log-server"],
            ["pc.preset.performance.radio", "pc.recommended.note"],
            ["pc.assets.catalog", "pc.assets.clear"],
        ];
        assert_eq!(ui.pc_page.categories.len(), 9);
        for (index, keys) in expected.iter().enumerate() {
            ui.pc_page.set_selected(index, true);
            let view = ui.view_pc_page(1280.0, 820.0, &theme, &mut font, &settings, true);
            let snap = snapshot(view, 1280.0, 820.0);
            for key in keys {
                assert_has(&snap, key);
            }
        }
        for (_, label) in PC_CATEGORIES {
            assert!(ui.pc_page.categories.iter().any(|category| category.label == label));
        }
    }

    #[test]
    fn pc_engine_edits_presets_and_restore_are_independent_from_runtime_settings() {
        let mut settings = AppSettings::default();
        settings.screen_translation.auto_translate_enabled = true;
        settings.pc_engine.environment = "KEEP=1".into();
        let mut ui = SettingsUi::new();
        for command in [
            Command::Click {
                key: "pc.preset.performance.radio".into(),
            },
            Command::ChangeText {
                key: "pc.field.launch_arguments".into(),
                value: "--fullscreen".into(),
            },
            Command::ChangeText {
                key: "pc.field.wine_debug_channels".into(),
                value: "+seh".into(),
            },
            Command::ChangeBool {
                key: "pc.auto_orientation".into(),
                value: false,
            },
        ] {
            assert_eq!(
                ui.update_pc(
                    &command,
                    &mut settings,
                    true,
                    AppMaterialDialogMotion::default(),
                ),
                SettingsUiOutcome::Changed
            );
        }
        assert_eq!(settings.pc_engine.preset, "performance");
        assert_eq!(settings.pc_engine.direct_x_mode, "dxvk");
        assert_eq!(settings.pc_engine.effective_fps_limit(), 120);
        assert_eq!(settings.pc_engine.launch_arguments, "--fullscreen");
        assert_eq!(settings.pc_engine.wine_debug_channels, "+seh");
        assert!(!settings.pc_engine.auto_orientation);
        let restore = ui.pc_page.restore_key();
        ui.update_pc(
            &Command::Click { key: restore },
            &mut settings,
            true,
            AppMaterialDialogMotion::default(),
        );
        assert!(matches!(ui.dialog_kind, Some(SettingsDialog::RestorePcEngine)));
        ui.update_pc(
            &Command::Click {
                key: "settings.restore.confirm".into(),
            },
            &mut settings,
            true,
            AppMaterialDialogMotion::default(),
        );
        assert_eq!(settings.pc_engine, crate::pc_engine_settings::PcEngineSettings::default());
        assert!(settings.screen_translation.auto_translate_enabled);
    }

    #[test]
    fn virtual_controls_export_and_import_match_flutter_schema_and_coercions() {
        let mut settings = AppSettings::default();
        settings.virtual_controls_enabled = true;
        settings.virtual_controls_layout = "compact".into();
        settings.virtual_controls_opacity = 0.61;
        settings.virtual_controls_safe_margin = 33.0;
        settings.virtual_controls_dpad_anchor_x = 0.25;
        settings.virtual_controls_dpad_anchor_y = 0.75;
        settings.touch_mode = "trackpad".into();
        settings.touch_sensitivity = 1.65;
        let encoded = settings_model::virtual_controls_profile_export(&settings);
        let value: serde_json::Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(value["schema"], "gamelaucher.virtual-controls.v1");
        assert_eq!(value["fields"]["virtualControlsDpadAnchorX"], 0.25);

        let mut imported = AppSettings::default();
        let changed = settings_model::apply_virtual_controls_profile_text(
            &mut imported,
            r#"{
                "schema":"gamelaucher.virtual-controls.v1",
                "fields":{
                    "virtualControlsEnabled":"true",
                    "virtualControlsLayout":"galgame",
                    "virtualControlsOpacity":"0.73",
                    "virtualControlsSafeMargin":"99",
                    "touchMode":"gesture",
                    "touchDeadZone":"4.5",
                    "virtualControlsDpadAnchorX":"-0.4"
                }
            }"#,
        )
        .unwrap();
        assert!(changed);
        assert!(imported.virtual_controls_enabled);
        assert_eq!(imported.virtual_controls_layout, "galgame");
        assert_eq!(imported.virtual_controls_opacity, 0.73);
        assert_eq!(imported.virtual_controls_safe_margin, 48.0);
        assert_eq!(imported.touch_mode, "gesture");
        assert_eq!(imported.touch_dead_zone, 4.5);
        assert_eq!(imported.virtual_controls_dpad_anchor_x, -1.0);
        assert!(settings_model::apply_virtual_controls_profile_text(
            &mut imported,
            r#"{"schema":"other","fields":{}}"#
        )
        .is_err());
    }
