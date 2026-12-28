use crate::toast_overlay::{ToastOverlay, ToastOverlayAction, ToastOverlayRole};
use ui_core::{Bounds, ColorRole, NodeId, NodeSnapshot, Role, Snapshot, Widget};
use ui_material3::Theme;
use ui_render::CpuRenderer;

// Keep the IDs separate from the main tree and the appearance dialog while
// remaining exactly representable by the browser's numeric IDs.
const OVERLAY_BIT: u64 = 1 << 49;
const DETAIL_BIT: u64 = 1 << 46;

fn key(id: u64) -> String {
    match id {
        value if value == DETAIL_BIT | 1 => "toast.detail.panel".into(),
        value if value == DETAIL_BIT | 2 => "toast.detail.close".into(),
        value if value == DETAIL_BIT | 3 => "toast.detail.message".into(),
        value if value == DETAIL_BIT | 4 => "toast.detail.copy".into(),
        value if value == DETAIL_BIT | 5 => "toast.detail.copy_selection".into(),
        _ => format!("toast.overlay.{id}"),
    }
}

pub(super) fn node_id(key: &str) -> Option<u64> {
    match key {
        "toast.detail.panel" => Some(DETAIL_BIT | 1),
        "toast.detail.close" => Some(DETAIL_BIT | 2),
        "toast.detail.message" => Some(DETAIL_BIT | 3),
        "toast.detail.copy" => Some(DETAIL_BIT | 4),
        "toast.detail.copy_selection" => Some(DETAIL_BIT | 5),
        _ => key.strip_prefix("toast.overlay.")?.parse().ok(),
    }
}

pub(super) fn action(
    overlay: &mut ToastOverlay,
    id: u64,
    action: ToastOverlayAction,
    theme: &Theme,
    text: &mut CpuRenderer,
) -> bool {
    if !overlay
        .semantic_nodes()
        .iter()
        .any(|node| node.id == id && !node.disabled)
    {
        return false;
    }
    overlay.semantic_action(id, action, theme, text)
}

pub(super) fn semantic_snapshot(overlay: &ToastOverlay, mut snapshot: Snapshot) -> Snapshot {
    let Some(root) = snapshot.nodes.first().map(|node| node.id) else {
        return snapshot;
    };
    let modal = overlay.is_modal();
    if modal {
        snapshot.nodes.truncate(1);
    }
    let focused = overlay.focus_id();
    if focused.is_some() {
        for node in &mut snapshot.nodes {
            node.focused = false;
        }
    }
    let clip = Bounds::new(0.0, 0.0, snapshot.viewport.width, snapshot.viewport.height);
    snapshot.nodes.extend(
        overlay
            .semantic_nodes()
            .into_iter()
            .filter(|node| !modal || node.id & DETAIL_BIT != 0)
            .map(|node| {
                let bounds = Bounds::new(
                    node.bounds.x0 as f32,
                    node.bounds.y0 as f32,
                    node.bounds.width() as f32,
                    node.bounds.height() as f32,
                );
                let (role, widget) = match node.role {
                    ToastOverlayRole::Dialog => (Role::Dialog, Widget::Dialog { title: node.name }),
                    ToastOverlayRole::Button => {
                        (Role::Button, Widget::HitTarget { label: node.name })
                    }
                    ToastOverlayRole::Text => (
                        Role::Text,
                        Widget::Text {
                            text: node.name,
                            size: 14.0,
                            color: ColorRole::OnSurface,
                            heading: false,
                        },
                    ),
                };
                NodeSnapshot {
                    id: NodeId(OVERLAY_BIT | node.id),
                    key: key(node.id),
                    parent: Some(node.parent.map_or(root, |id| NodeId(OVERLAY_BIT | id))),
                    role,
                    source: None,
                    bounds,
                    clip,
                    paint_clip: None,
                    visual_bounds: None,
                    widget,
                    focused: focused == Some(node.id),
                    ink_focus_highlight: false,
                    hovered: false,
                    button_hover_progress: None,
                    switch_track_scale: None,
                    paint_origin: (0.0, 0.0),
                    local_x_residual: 0.0,
                    local_y_residual: 0.0,
                    switch_layout: Default::default(),
                    switch_track_hovered: false,
                    switch_track_pressed: false,
                    switch_drag_fraction: None,
                    pressed: false,
                    disabled: node.disabled,
                    input_excluded: false,
                    semantic_selected: None,
                    semantic_expanded: None,
                    hit_target_style: None,
                    semantic_value: None,
                    button_visual: None,
                    button_inset: None,
                    button_leading_icon: None,
                    segment: None,
                    slider_visual: None,
                    text_format: None,
                    semantics_excluded: false,
                    rtl: false,
                    // Must You uses the current snapshot schema. Toasts have no swept edge.
                    surface_alpha: None,
                    surface_sweep: None,
                    surface_radii: None,
                    surface_fill_bounds: None,
                    surface_fill_origin: None,
                    surface_border: None,
                    surface_color: None,
                    surface_tint: None,
                    surface_srgba: None,
                    physical_shadow: None,
                    box_shadows: None,
                    attached_surface: None,
                    attached_recording_offset: None,
                    rotation: None,
                    scale: None,
                    visual_offset: None,
                    input_prefix_icon: None,
                    obscured_input: false,
                    opacity: None,
                    opacity_layer_bounds: None,
                    image_blur_sigma: None,
                    clip_radii: None,
                    hard_clip_rect: false,
                    shape_clip_behavior: Default::default(),
                    split_handle: false,
                    split_handle_style: Default::default(),
                    split_handle_offset: None,
                    keyboard_focused: false,
                    animation_ms: None,
                    scroll_dp: 0.0,
                    max_scroll_dp: 0.0,
                    scrollbar: None,
                    selection: None,
                    caret: None,
                    caret_affinity: None,
                    preedit: None,
                }
            }),
    );
    snapshot
}
