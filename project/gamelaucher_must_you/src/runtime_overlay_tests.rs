use super::*;
use rustui::{
    core::{Size, UiTree},
    material::{ThemeConfig, measure_styled},
};

fn state() -> RuntimeOverlayState {
    let (priority_menu, priority_item_ids, priority_trigger, priority_viewport) =
        initial_priority_menu_state(320.0);
    RuntimeOverlayState {
        info: RuntimeOverlayInfo {
            title: "Fixture".into(),
            ..RuntimeOverlayInfo::default()
        },
        icon: None,
        settings: AppSettings::default(),
        expanded: false,
        hud_enabled: false,
        hud_style: "compact".into(),
        hud_opacity: 0.82,
        priority: "normal".into(),
        feedback: None,
        error: None,
        metrics: None,
        launcher_available: false,
        game_fullscreen: false,
        priority_menu_open: false,
        priority_menu,
        priority_trigger,
        priority_viewport,
        priority_item_ids,
        translation_result: None,
        translation_error: None,
        virtual_profile: VirtualControlProfile::default_profile(),
        virtual_profile_available: false,
        audio_state: RuntimeAudioState::default(),
        brightness_state: RuntimeBrightnessState::default(),
        media_controls_loading: false,
        running_macros: HashSet::new(),
        touchpad_active: false,
        graphics_pipeline: None,
    }
}

fn tree(state: &RuntimeOverlayState) -> UiTree {
    let (width, height) = state.logical_size();
    let theme = Theme::new(ThemeConfig::default());
    let mut renderer = CpuRenderer::new().with_windows_ui_fonts();
    let view = state.view(width, height, &theme, &mut renderer);
    let mut tree = UiTree::default();
    tree.reconcile(view).expect("overlay tree reconciles");
    tree.layout_styled(Size::new(width, height), |text, size, width, format| {
        measure_styled(&mut renderer, &theme, text, size, width, format)
    })
    .expect("overlay tree lays out");
    tree
}

fn keys(state: &RuntimeOverlayState) -> Vec<String> {
    let snapshot = tree(state).snapshot(0);
    snapshot.nodes.into_iter().map(|node| node.key).collect()
}

fn mounted_keys(state: &mut RuntimeOverlayState) -> Vec<String> {
    let (width, height) = state.logical_size();
    let theme = Theme::new(ThemeConfig::default());
    let mut renderer = CpuRenderer::new().with_windows_ui_fonts();
    let mut tree = UiTree::default();
    let host = state.view(width, height, &theme, &mut renderer);
    tree.reconcile(host).expect("overlay host reconciles");
    tree.layout_styled(Size::new(width, height), |text, size, width, format| {
        measure_styled(&mut renderer, &theme, text, size, width, format)
    })
    .expect("overlay host lays out");
    let snapshot = tree.snapshot(0);
    state.sync_priority_trigger(&snapshot);
    let host = state.view(width, height, &theme, &mut renderer);
    let mounted = state.mount_priority_overlay(host, width, height, &theme, &mut renderer);
    tree.reconcile(mounted).expect("overlay tree reconciles");
    tree.layout_styled(Size::new(width, height), |text, size, width, format| {
        measure_styled(&mut renderer, &theme, text, size, width, format)
    })
    .expect("overlay tree lays out");
    let snapshot = tree.snapshot(0);
    snapshot.nodes.into_iter().map(|node| node.key).collect()
}

#[test]
fn collapsed_and_expanded_views_match_flutter_dimensions_and_components() {
    let mut state = state();
    assert_eq!(state.logical_size(), (COLLAPSED_EXTENT, COLLAPSED_EXTENT));
    let collapsed = keys(&state);
    assert!(collapsed.iter().any(|key| key == "windows-overlay-ball"));

    state.expanded = true;
    assert_eq!(state.logical_size(), (320.0, EXPANDED_HEIGHT));
    state.hud_enabled = true;
    state.metrics = Some(RuntimeOverlayMetrics {
        running: true,
        cpu_percent: Some(12.5),
        working_set_bytes: Some(512 * 1024 * 1024),
        private_bytes: Some(768 * 1024 * 1024),
    });
    let expanded = keys(&state);
    for key in [
        "windows-overlay-expanded",
        "windows-overlay-drag-header",
        "windows-overlay-focus-game",
        "windows-overlay-fullscreen",
        "windows-overlay-screenshot",
        "windows-overlay-translate",
        "windows-overlay-auto-translate.switch",
        "windows-overlay-priority-dropdown/trigger",
        "windows-overlay-hud.switch",
        "windows-overlay-hud-style.compact",
        "windows-overlay-hud-style.detailed",
        "windows-overlay-hud-opacity",
        "windows-overlay-touchpad-default",
        "windows-overlay-footer-collapse",
        "windows-overlay-end-session",
    ] {
        assert!(expanded.iter().any(|item| item == key), "missing {key}");
    }
    state.hud_style = "detailed".into();
    let labels = hud_labels(state.metrics.as_ref().unwrap(), &state.hud_style);
    assert!(labels.iter().any(|label| label.starts_with("专用")));
}

#[test]
fn commands_toggle_resize_priority_hud_and_translation_card() {
    let mut state = state();
    assert_eq!(
        state.handle_command(&Command::Click {
            key: "windows-overlay-ball".into()
        }),
        RuntimeOverlayAction::Resize
    );
    assert!(state.expanded);

    assert_eq!(
        state.handle_command(&Command::Click {
            key: "windows-overlay-priority-dropdown/trigger".into()
        }),
        RuntimeOverlayAction::None
    );
    assert!(state.priority_menu_open);
    state.advance_priority_menu(0.5);
    assert_eq!(
        state.handle_command(&Command::Click {
            key: "windows-overlay-priority-dropdown/item/id/high".into()
        }),
        RuntimeOverlayAction::SetPriority("high".into())
    );
    assert!(!state.priority_menu_open);

    state.handle_command(&Command::ChangeNumber {
        key: "windows-overlay-hud-opacity".into(),
        value: 0.1,
    });
    assert_eq!(state.hud_opacity, 0.45);

    state.set_translation_result(RuntimeTranslationResult {
        source_text: "Hello".into(),
        translated_text: "你好".into(),
        image_hash: "hash".into(),
        regions: Vec::new(),
    });
    let card = keys(&state);
    assert!(
        card.iter()
            .any(|key| key == "windows-overlay-translation-card")
    );
    assert_eq!(
        state.handle_command(&Command::Click {
            key: "windows-overlay-translation-copy".into()
        }),
        RuntimeOverlayAction::CopyText("你好".into())
    );
    assert_eq!(
        state.handle_command(&Command::Click {
            key: "windows-overlay-translation-close".into()
        }),
        RuntimeOverlayAction::Resize
    );
    assert!(state.translation_result.is_none());
}

#[test]
fn priority_menu_mounts_the_shared_anchored_dropdown_overlay() {
    let mut state = state();
    state.expanded = true;
    assert_eq!(
        state.handle_command(&Command::Click {
            key: "windows-overlay-priority-dropdown/trigger".into()
        }),
        RuntimeOverlayAction::None
    );
    state.advance_priority_menu(0.5);
    let keys = mounted_keys(&mut state);
    assert!(
        keys.iter()
            .any(|key| key == "windows-overlay-priority-dropdown/menu")
    );
    for priority in ["idle", "below_normal", "normal", "above_normal", "high"] {
        let key = format!("windows-overlay-priority-dropdown/item/id/{priority}");
        assert!(keys.iter().any(|item| item == &key), "missing {key}");
    }
}

fn snapshot_bounds(state: &RuntimeOverlayState, key: &str) -> rustui::render::Rect {
    let snapshot = tree(state).snapshot(0);
    let node = snapshot
        .nodes
        .iter()
        .find(|node| node.key == key)
        .unwrap_or_else(|| panic!("missing node {key}"));
    rustui::render::Rect::new(
        f64::from(node.bounds.x),
        f64::from(node.bounds.y),
        f64::from(node.bounds.x + node.bounds.width),
        f64::from(node.bounds.y + node.bounds.height),
    )
}

#[test]
fn runtime_list_rows_use_flutter_theme_metrics_and_shared_controls() {
    let mut state = state();
    state.expanded = true;
    let focus = snapshot_bounds(&state, "windows-overlay-focus-game");
    assert_eq!(focus.height(), 32.0);
    let focus_icon = snapshot_bounds(&state, "windows-overlay-focus-game.icon");
    assert_eq!(
        (focus_icon.x0, focus_icon.width(), focus_icon.height()),
        (18.0, 24.0, 24.0)
    );
    let focus_label = snapshot_bounds(&state, "windows-overlay-focus-game.label");
    assert_eq!((focus_label.x0, focus_label.height()), (52.0, 20.0));
    let auto = snapshot_bounds(&state, "windows-overlay-auto-translate.switch");
    assert_eq!(auto.height(), 46.0);
    let priority = snapshot_bounds(&state, "windows-overlay-priority-dropdown/trigger");
    assert_eq!(priority.height(), 46.0);
    let priority_icon = snapshot_bounds(&state, "windows-overlay-priority-surface.icon");
    assert_eq!((priority_icon.x0, priority_icon.width()), (18.0, 24.0));

    state.hud_enabled = true;
    let compact = snapshot_bounds(&state, "windows-overlay-hud-style.compact");
    let detailed = snapshot_bounds(&state, "windows-overlay-hud-style.detailed");
    assert_eq!(compact.height(), 32.0);
    assert_eq!(detailed.height(), 32.0);
    assert!(compact.x1 <= detailed.x0);
    let opacity = snapshot_bounds(&state, "windows-overlay-hud-opacity-row");
    assert_eq!(opacity.height(), 60.0);

    state.audio_state = RuntimeAudioState {
        available: true,
        volume: 0.5,
        session_count: 1,
        ..RuntimeAudioState::default()
    };
    let slider = snapshot_bounds(&state, "windows-overlay-game-volume-slider");
    assert_eq!(
        (slider.x0, slider.width(), slider.height()),
        (64.0, 232.0, 32.0)
    );
}

#[test]
fn virtual_controls_keep_content_inside_304dp_scroll_width() {
    let mut state = state();
    state.expanded = true;
    let touchpad = snapshot_bounds(&state, "windows-overlay-touchpad-default");
    assert_eq!((touchpad.width(), touchpad.height()), (132.0, 96.0));
    state.settings.virtual_controls_enabled = true;
    let up = snapshot_bounds(&state, "windows-overlay-key-26/default-up");
    assert_eq!((up.width(), up.height()), (46.0, 46.0));
    assert!(up.x0 >= 8.0 && up.x1 <= 312.0);

    let mut touch = crate::virtual_controls::VirtualControlElement::default();
    touch.id = "touch".into();
    touch.r#type = VirtualControlElementType::Touchpad;
    touch.label = "触摸板".into();
    touch.action = "mouse_relative".into();
    touch.corner_radius_ratio = 0.18;
    let mut button = crate::virtual_controls::VirtualControlElement::default();
    button.id = "confirm".into();
    button.label = "确认".into();
    button.action = "enter".into();
    state.virtual_profile_available = true;
    state.virtual_profile = VirtualControlProfile {
        id: "fixture".into(),
        name: "测试方案".into(),
        elements: vec![touch, button],
        is_applied: true,
        version: 2,
        modified_at_iso: String::new(),
        alternate_profiles: Vec::new(),
        reserved_bottom_fraction: 0.0,
    };
    let touchpad = snapshot_bounds(&state, "windows-overlay-touchpad-custom-0");
    assert_eq!((touchpad.width(), touchpad.height()), (132.0, 96.0));
    assert!(touchpad.x0 >= 8.0 && touchpad.x1 <= 312.0);
    let confirm = snapshot_bounds(&state, "windows-overlay-key-D/custom-1");
    assert_eq!((confirm.width(), confirm.height()), (46.0, 46.0));
    assert!(confirm.x0 >= 8.0 && confirm.x1 <= 312.0);
    let _profile = snapshot_bounds(&state, "windows-overlay-virtual-profile");
    assert_eq!(_profile.height(), 18.0);
}

#[test]
fn collapsed_translation_panel_uses_hud_dimensions_and_opens_on_click() {
    let mut state = state();
    state.set_translation_error("翻译服务请求超时。");
    assert_eq!(
        state.logical_size(),
        (HUD_COLLAPSED_WIDTH, HUD_COLLAPSED_HEIGHT)
    );
    let collapsed = keys(&state);
    assert!(
        collapsed
            .iter()
            .any(|key| key == "windows-overlay-compact-translation-hit")
    );
    assert_eq!(
        state.handle_command(&Command::Click {
            key: "windows-overlay-compact-translation-hit".into()
        }),
        RuntimeOverlayAction::Resize
    );
    assert!(state.expanded);
}

#[test]
fn virtual_key_commands_decode_multi_key_sequences() {
    let mut state = state();
    assert_eq!(
        state.handle_command(&Command::Click {
            key: "windows-overlay-key-11-5A/custom-0".into()
        }),
        RuntimeOverlayAction::SendKeys(vec![0x11, 0x5A])
    );
    assert_eq!(virtual_keys_for_action("f12"), vec![0x7B]);
    assert_eq!(
        virtual_keys_from_command("windows-overlay-key-26/default-up"),
        vec![0x26]
    );
}
