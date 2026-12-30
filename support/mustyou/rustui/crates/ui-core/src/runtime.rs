use crate::model::{
    AbsolutePosition, AttachedSurface, Bounds, ButtonVisual, ColorRole, CornerRadii, Direction,
    HitTargetStyle, Key, Layout, MaterialIcon, NodeId, PhysicalShadow, Role, Rotation, Scale,
    ShapeClipBehavior, Size, Source, SurfaceBorder, SurfaceTint, SwitchLayout, TextFormat,
    Translation, View, Widget, snap_to_device_pixel,
};
use crate::scrollbar::{self, PointerDevice, ScrollbarProfile, ScrollbarSnapshot, ScrollbarState};
use crate::text::{TextAffinity, TextEditor};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::ops::{Deref, DerefMut};
use std::time::Duration;
#[cfg(not(target_family = "wasm"))]
use std::time::Instant;
use taffy::prelude::{auto, fr, length};
use taffy::{
    self as tf, AvailableSpace, Display, FlexDirection, Overflow, TaffyTree, TraversePartialTree,
};
use thiserror::Error;

mod actions;
mod button_press;
mod switch_drag;
mod text_input;
mod validation;
mod visual;

pub use actions::RangeInputError;
use visual::{transform_point, transformed_bounds};

#[derive(Debug, Error)]
pub enum UiError {
    #[error("UI001: duplicate or empty key {0:?}")]
    InvalidKey(Key),
    #[error("UI002: invalid {property} for node {key:?}")]
    InvalidProperty { key: Key, property: &'static str },
    #[error("UI003: unknown or inactive node {0:?}")]
    InactiveNode(Key),
    #[error("UI004: {0}")]
    Layout(#[from] tf::TaffyError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyInput {
    Tab,
    Enter,
    Space,
    Escape,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Backspace,
    Delete,
    A,
    C,
    V,
    X,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Down,
    Up,
}

#[derive(Clone, Debug)]
pub enum Input {
    Pointer {
        x: f32,
        y: f32,
    },
    PointerLeft,
    PointerButton {
        x: f32,
        y: f32,
        phase: Phase,
    },
    PointerCancel,
    Scroll {
        x: f32,
        y: f32,
        delta: f32,
    },
    Key {
        key: KeyInput,
        shift: bool,
        shortcut: bool,
    },
    Text(String),
    Composition(String),
    /// UTF-8 byte positions in the committed value of the focused editor.
    SetTextSelection {
        anchor: usize,
        caret: usize,
    },
    /// UTF-8 selection with the caret's visual side at an ambiguous boundary.
    SetTextSelectionAffinity {
        anchor: usize,
        caret: usize,
        affinity: TextAffinity,
    },
    /// Replace a committed UTF-8 byte range. The selection describes the result.
    ReplaceTextRange {
        start: usize,
        end: usize,
        text: String,
        anchor: usize,
        caret: usize,
    },
    LoseFocus,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Command {
    Click {
        key: Key,
    },
    ChangeBool {
        key: Key,
        value: bool,
    },
    ChangeNumber {
        key: Key,
        value: f32,
    },
    ChangeText {
        key: Key,
        value: String,
    },
    Copy {
        text: String,
    },
    Cut {
        key: Key,
        text: String,
        value: String,
    },
    Paste,
    Back,
}

#[derive(Clone, Debug, Serialize)]
pub struct NodeSnapshot {
    pub id: NodeId,
    pub key: Key,
    pub parent: Option<NodeId>,
    pub role: Role,
    pub source: Option<Source>,
    pub bounds: Bounds,
    pub clip: Bounds,
    /// Rectangular constraints that are not already enforced by a hard clip scope.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paint_clip: Option<Bounds>,
    /// Conservative screen-space AABB after intersecting transformed ancestor
    /// clip AABBs; precise rounded/rotated hit testing uses the actual clips.
    /// Omitted when no scale or rotation affects this node.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visual_bounds: Option<Bounds>,
    pub widget: Widget,
    pub focused: bool,
    /// Whether a focused Ink-style control should paint its focus highlight.
    #[serde(skip_serializing_if = "is_false")]
    pub ink_focus_highlight: bool,
    pub hovered: bool,
    /// Current 50 ms hover highlight progress for opt-in buttons.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub button_hover_progress: Option<f32>,
    /// Fitted track scale for a settings row, shared by hit testing and paint.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub switch_track_scale: Option<f32>,
    #[serde(skip)]
    pub switch_layout: SwitchLayout,
    /// Origin of the nearest scrolling paint boundary for fitted child transforms.
    #[serde(skip)]
    pub paint_origin: (f32, f32),
    /// Subpixel remainders of the scroll-relative position. Public hit
    /// bounds remain f32, while local transforms use both coordinates.
    #[serde(skip)]
    pub local_x_residual: f32,
    #[serde(skip)]
    pub local_y_residual: f32,
    #[serde(skip_serializing_if = "is_false")]
    pub switch_track_hovered: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub switch_track_pressed: bool,
    /// Logical off-to-on position while a horizontal switch drag is active.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub switch_drag_fraction: Option<f64>,
    pub pressed: bool,
    pub disabled: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub input_excluded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantic_selected: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantic_expanded: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantic_value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hit_target_style: Option<HitTargetStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub button_visual: Option<ButtonVisual>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub button_inset: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub button_leading_icon: Option<MaterialIcon>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub segment: Option<crate::model::SegmentVisual>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slider_visual: Option<Box<crate::model::SliderVisual>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_format: Option<TextFormat>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_prefix_icon: Option<MaterialIcon>,
    #[serde(skip_serializing_if = "is_false")]
    pub obscured_input: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub semantics_excluded: bool,
    pub rtl: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_alpha: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_radii: Option<CornerRadii>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_fill_bounds: Option<Bounds>,
    /// Paint-frame origin for `surface_fill_bounds`. Flutter records a
    /// repaint-boundary child in local coordinates before compositing it at
    /// the layer offset; keeping that origin lets the surface use the same
    /// coordinate space when the node's layout bounds move separately.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_fill_origin: Option<(f32, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_border: Option<SurfaceBorder>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_color: Option<[u8; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_srgba: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_sweep: Option<crate::model::SurfaceSweep>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_tint: Option<SurfaceTint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub physical_shadow: Option<PhysicalShadow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub box_shadows: Option<Box<[crate::model::BoxShadow]>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attached_surface: Option<AttachedSurface>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attached_recording_offset: Option<Translation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation: Option<Rotation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<Scale>,
    /// Paint and hit-test offset applied after layout without changing stored
    /// bounds, clips, scroll geometry or descendant layout constraints.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visual_offset: Option<Translation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opacity_layer_bounds: Option<Bounds>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_blur_sigma: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip_radii: Option<CornerRadii>,
    #[serde(skip_serializing_if = "ShapeClipBehavior::is_default")]
    pub shape_clip_behavior: ShapeClipBehavior,
    #[serde(skip_serializing_if = "is_false")]
    pub hard_clip_rect: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub split_handle: bool,
    #[serde(
        default,
        skip_serializing_if = "crate::model::SplitHandleStyle::is_standard"
    )]
    pub split_handle_style: crate::model::SplitHandleStyle,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub split_handle_offset: Option<f32>,
    #[serde(skip_serializing_if = "is_false")]
    pub keyboard_focused: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub animation_ms: Option<f64>,
    pub scroll_dp: f32,
    pub max_scroll_dp: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scrollbar: Option<ScrollbarSnapshot>,
    pub selection: Option<[usize; 2]>,
    pub caret: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caret_affinity: Option<TextAffinity>,
    pub preedit: Option<String>,
}

impl NodeSnapshot {
    /// Splitters move along their horizontal axis. Other ranges use vertical
    /// arrows so that reading direction cannot invert an accessibility action.
    pub fn range_adjustment_key(&self, increase: bool) -> KeyInput {
        match (self.split_handle, increase) {
            (true, true) => KeyInput::Right,
            (true, false) => KeyInput::Left,
            (false, true) => KeyInput::Up,
            (false, false) => KeyInput::Down,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Snapshot {
    pub frame_id: u64,
    pub viewport: Size,
    pub nodes: Vec<NodeSnapshot>,
}

impl Snapshot {
    pub fn semantic_nodes(&self) -> impl Iterator<Item = &NodeSnapshot> {
        self.nodes.iter().filter(|node| !node.semantics_excluded)
    }
}

/// Borrowed preorder view of mounted nodes. Frames no longer own a second
/// copy of every NodeSnapshot; callers that need an owned value use snapshot().
pub struct TreeFrame<'a> {
    pub frame_id: u64,
    pub viewport: Size,
    nodes: Vec<&'a NodeSnapshot>,
}

impl TreeFrame<'_> {
    pub fn nodes(&self) -> &[&NodeSnapshot] {
        &self.nodes
    }

    pub fn iter(&self) -> impl Iterator<Item = &&NodeSnapshot> {
        self.nodes.iter()
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn semantic_nodes(&self) -> impl Iterator<Item = &NodeSnapshot> {
        self.nodes
            .iter()
            .copied()
            .filter(|node| !node.semantics_excluded)
    }

    /// Clone only nodes needed by an interface that still accepts Snapshot.
    pub fn subset(&self, mut predicate: impl FnMut(&NodeSnapshot) -> bool) -> Snapshot {
        Snapshot {
            frame_id: self.frame_id,
            viewport: self.viewport,
            nodes: self
                .nodes
                .iter()
                .copied()
                .filter(|node| predicate(node))
                .cloned()
                .collect(),
        }
    }
}

mod button_hover;
use button_hover::ButtonHover;

#[cfg(test)]
#[path = "../../../test/longterm/retained_node_storage.rs"]
mod retained_node_storage;

struct Node {
    snapshot: NodeSnapshot,
    engine: tf::NodeId,
    parent_key: Option<Key>,
    child_count: usize,
    layout: Layout,
    semantic_role: Option<Role>,
    pointer_barrier: bool,
    pointer_clip: bool,
    scrollbar_owner: Option<Key>,
    button_hover: Option<ButtonHover>,
    button_loading: bool,
    loading_started: Duration,
    button_press_radius: Option<f32>,
    translation: Option<Translation>,
    fractional_translation: Option<Translation>,
    keep_hit_test_position: bool,
    transformed: bool,
    left_residual: f64,
    top_residual: f64,
    layout_parent_y: f64,
    paint_clip_rect: Bounds,
    order_index: usize,
    scroll: f32,
    max_scroll: f32,
    scrollbar: Option<Box<ScrollbarState>>,
    edit: Option<Box<TextEditor>>,
    input_secret: Option<Box<crate::model::ObscuredInput>>,
}

impl Node {
    fn animation_ms_at(&self, now: Duration) -> Option<f64> {
        let elapsed = if self.button_loading {
            now.saturating_sub(self.loading_started)
        } else if matches!(self.widget, Widget::ProgressBar { value: None, .. }) {
            now
        } else {
            return None;
        };
        Some(elapsed.as_secs_f64() * 1000.0)
    }
}

impl Deref for Node {
    type Target = NodeSnapshot;

    fn deref(&self) -> &Self::Target {
        &self.snapshot
    }
}

impl DerefMut for Node {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.snapshot
    }
}

pub struct UiTree {
    taffy: TaffyTree<Measure>,
    // Preorder relative rectangles and scroll content edges survive idle.
    // Widget state and public NodeId values always live in nodes.
    idle_layout: Vec<(Bounds, f32)>,
    nodes: HashMap<Key, Node>,
    order: Vec<Key>,
    root: Option<Key>,
    viewport: Size,
    viewport_bottom: f64,
    next_id: u64,
    layout_dirty: bool,
    geometry_dirty: bool,
    pending_scroll_geometry: Option<Key>,
    animation_time: Duration,
    button_presses: HashMap<Key, button_press::Press>,
    reduce_button_motion: bool,
    scrollbar_profile: ScrollbarProfile,
    scrollbar_reduced_motion: bool,
    pointer_device: PointerDevice,
    scrollbar_drag: Option<Key>,
    retained_scroll: HashMap<Key, f32>,
    focused: Option<Key>,
    hovered: Option<Key>,
    hover_position: Option<(f32, f32)>,
    pressed: Option<Key>,
    switch_drag: Option<switch_drag::SwitchDrag>,
    input_timestamp: Option<Duration>,
    #[cfg(not(target_family = "wasm"))]
    input_clock_start: Instant,
    focus_by_pointer: bool,
    touch_highlight_mode: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone, PartialEq)]
struct Measure {
    label: String,
    font_dp: f32,
    padding: f32,
    min_width: f32,
    wrap: bool,
    format: Option<TextFormat>,
}

impl Default for UiTree {
    fn default() -> Self {
        let mut taffy = TaffyTree::new();
        taffy.disable_rounding();
        Self {
            taffy,
            idle_layout: Vec::new(),
            nodes: HashMap::new(),
            order: Vec::new(),
            root: None,
            viewport: Size::default(),
            viewport_bottom: 0.0,
            next_id: 1,
            layout_dirty: true,
            geometry_dirty: true,
            pending_scroll_geometry: None,
            animation_time: Duration::ZERO,
            button_presses: HashMap::new(),
            reduce_button_motion: false,
            scrollbar_profile: ScrollbarProfile::None,
            scrollbar_reduced_motion: false,
            pointer_device: PointerDevice::Mouse,
            scrollbar_drag: None,
            retained_scroll: HashMap::new(),
            focused: None,
            hovered: None,
            hover_position: None,
            pressed: None,
            switch_drag: None,
            input_timestamp: None,
            #[cfg(not(target_family = "wasm"))]
            input_clock_start: Instant::now(),
            focus_by_pointer: false,
            touch_highlight_mode: false,
        }
    }
}

impl UiTree {
    /// Drop the layout solver after a completed frame. Hit testing, selection,
    /// accessibility, and scroll-only frames continue using the same geometry.
    pub fn release_idle_resources(&mut self) {
        if self.layout_dirty || self.order.is_empty() {
            return;
        }
        if self.idle_layout.is_empty() {
            self.idle_layout = self
                .order
                .iter()
                .map(|key| {
                    let node = &self.nodes[key];
                    Self::local_geometry(&self.taffy, node)
                        .expect("completed layout has live nodes")
                })
                .collect();
            self.taffy = TaffyTree::with_capacity(0);
        }
        // A long-lived window must not keep the largest page's spare slots
        // after a covered route is popped. Refill lazily on the next reconcile.
        self.idle_layout.shrink_to_fit();
        self.nodes.shrink_to_fit();
        self.order.shrink_to_fit();
        self.retained_scroll.shrink_to_fit();
    }

    fn local_geometry(taffy: &TaffyTree<Measure>, node: &Node) -> Result<(Bounds, f32), UiError> {
        let layout = taffy.layout(node.engine)?;
        let local = Bounds::new(
            layout.location.x,
            layout.location.y,
            layout.size.width,
            layout.size.height,
        );
        let bottom = if matches!(node.widget, Widget::Scroll) {
            taffy
                .child_ids(node.engine)
                .map(|id| taffy.layout(id).map(|l| l.location.y + l.size.height))
                .try_fold(0.0_f32, |max, y| y.map(|y| max.max(y)))?
                // Child positions include the leading inset, not the padding
                // after the last item. Preserve it at the end of a scroll.
                + layout.padding.bottom
        } else {
            0.0
        };
        Ok((local, bottom))
    }

    fn resume_layout(&mut self) -> Result<(), UiError> {
        if self.idle_layout.is_empty() {
            return Ok(());
        }
        let mut solver = TaffyTree::with_capacity(self.order.len());
        solver.disable_rounding();
        // Parents precede their children. No child key lists or widget clones
        // are needed to reconstruct the solver's internal IDs.
        for key in &self.order {
            let node = &self.nodes[key];
            let style = engine_style(&node.layout, &node.widget);
            let id = match measure(
                &node.widget,
                node.text_format,
                node.button_loading || node.button_leading_icon.is_some(),
                node.button_inset,
            ) {
                Some(context) => solver.new_leaf_with_context(style, context)?,
                None => solver.new_leaf(style)?,
            };
            if let Some(parent) = &node.parent_key {
                solver.add_child(self.nodes[parent].engine, id)?;
            }
            self.nodes.get_mut(key).expect("mounted node").engine = id;
        }
        self.taffy = solver;
        self.idle_layout = Vec::new();
        self.layout_dirty = true;
        Ok(())
    }

    pub fn reconcile(&mut self, view: View) -> Result<(), UiError> {
        self.reconcile_selected(view, u32::MAX)
    }

    /// Check the compiled painter's supported widgets during validation.
    /// A failed update leaves the previous tree and its focus untouched.
    pub fn reconcile_selected(&mut self, view: View, allowed: u32) -> Result<(), UiError> {
        let mut keys = HashSet::with_capacity(self.nodes.len());
        let mut retained = HashSet::new();
        validation::validate(&view, &mut keys, &mut retained, allowed)?;
        self.resume_layout()?;
        self.retained_scroll
            .retain(|key, _| retained.contains(key.as_str()));
        for key in retained {
            if !keys.contains(key)
                && let Some(node) = self.nodes.get(key)
                && matches!(node.widget, Widget::Scroll)
                && node.scroll > 0.0
            {
                self.retained_scroll.insert(key.to_owned(), node.scroll);
            }
        }
        // Validation and scroll retention must finish first. Retire old nodes
        // before mounting replacements so both tables can reuse their slots.
        for (_, node) in self.nodes.extract_if(|key, _| !keys.contains(key.as_str())) {
            // Taffy 0.9 removes topology but not its secondary measurement map.
            if self.taffy.get_node_context(node.engine).is_some() {
                self.taffy.set_node_context(node.engine, None)?;
            }
            self.taffy.remove(node.engine)?;
        }
        drop(keys);
        let previous_root = self.root.replace(view.key.clone());
        self.layout_dirty |= previous_root != self.root;
        let mut edges = Vec::new();
        self.order.clear();
        self.mount(view, None, false, None, &mut edges)?;
        for (parent, _) in &edges {
            self.taffy.set_children(*parent, &[])?;
        }
        for (parent, children) in edges {
            self.taffy.set_children(parent, &children)?;
        }
        if self.focused.as_ref().is_some_and(|key| {
            self.nodes
                .get(key)
                .and_then(|node| node.hit_target_style)
                .is_some_and(|s| s.exclude_focus)
        }) {
            self.clear_focus();
        }
        for retained in [&mut self.focused, &mut self.pressed] {
            if retained.as_ref().is_some_and(|k| {
                self.nodes.get(k).is_none_or(|node| {
                    node.disabled || node.input_excluded || !node.widget.interactive()
                })
            }) {
                *retained = None;
            }
        }
        if self.switch_drag.as_ref().is_some_and(|drag| {
            self.pressed.as_deref() != Some(drag.key.as_str())
                || self.nodes.get(&drag.key).is_none_or(|node| {
                    node.disabled || node.input_excluded
                        || !matches!(node.widget, Widget::AppSwitch { checked, .. } if checked == drag.checked)
                })
        }) {
            self.switch_drag = None;
            self.pressed = None;
        }
        if self.hovered.as_ref().is_some_and(|key| {
            self.nodes.get(key).is_none_or(|node| {
                node.disabled || node.input_excluded || !node.widget.interactive()
            })
        }) {
            self.set_hovered(None);
        }
        if self.scrollbar_drag.as_ref().is_some_and(|key| {
            self.nodes
                .get(key)
                .is_none_or(|node| node.input_excluded || !matches!(node.widget, Widget::Scroll))
        }) {
            self.scrollbar_drag = None;
        }
        self.sync_button_presses(Duration::ZERO, true);
        Ok(())
    }

    fn mount(
        &mut self,
        view: View,
        parent: Option<&str>,
        parent_disabled: bool,
        parent_scrollbar_owner: Option<&Key>,
        edges: &mut Vec<(tf::NodeId, Vec<tf::NodeId>)>,
    ) -> Result<tf::NodeId, UiError> {
        let View {
            key,
            widget,
            layout,
            children,
            source,
            disabled,
            input_excluded,
            pointer_barrier,
            pointer_clip,
            scrollbar_owner,
            retained_scroll_keys: _,
            semantic_role,
            semantic_selected,
            semantic_expanded,
            semantic_value,
            hit_target_style,
            button_visual,
            button_inset,
            button_leading_icon,
            segment,
            slider_visual,
            switch_track_scale,
            switch_layout,
            animated_button_hover,
            button_loading,
            button_press_radius,
            text_format,
            input_prefix_icon,
            input_secret,
            semantics_excluded,
            surface_alpha,
            surface_radii,
            surface_fill_bounds,
            surface_border,
            surface_color,
            surface_srgba,
            surface_sweep,
            surface_tint,
            physical_shadow,
            box_shadows,
            attached_surface,
            attached_recording_offset,
            translation,
            fractional_translation,
            visual_offset,
            keep_hit_test_position,
            rotation,
            scale,
            opacity,
            opacity_layer_bounds,
            image_blur_sigma,
            clip_radii,
            shape_clip_behavior,
            hard_clip_rect,
            split_handle,
            split_handle_style,
            split_handle_offset,
        } = view;
        let text_format = if layout.rtl && matches!(&widget, Widget::Text { .. }) {
            let mut resolved = text_format.unwrap_or_default();
            resolved.rtl.get_or_insert(true);
            Some(resolved)
        } else {
            text_format
        };
        let transformed = rotation.is_some_and(|value| value.radians != 0.0)
            || scale.is_some_and(|value| !value.is_identity())
            || visual_offset.is_some()
            || parent.is_some_and(|key| self.nodes[key].transformed);
        let disabled = disabled || parent_disabled;
        let input_excluded =
            input_excluded || parent.is_some_and(|parent| self.nodes[parent].input_excluded);
        let semantics_excluded = semantics_excluded
            || parent.is_some_and(|parent| self.nodes[parent].semantics_excluded);
        let scrollbar_owner = scrollbar_owner.or_else(|| parent_scrollbar_owner.cloned());
        let order_index = self.order.len();
        self.order.push(String::new());
        let child_count = children.len();
        let engine;
        let previous_count;
        let active_hover =
            self.hovered.as_deref() == Some(key.as_str()) && !disabled && !input_excluded;
        let needs_bar = self.scrollbar_profile == ScrollbarProfile::FlutterDesktopReference
            && matches!(widget, Widget::Scroll);
        if let Some(node) = self.nodes.get_mut(&key) {
            if needs_bar && (node.scrollbar.is_none() || node.scrollbar_owner != scrollbar_owner) {
                let mut bar = Box::new(ScrollbarState::new(self.scrollbar_reduced_motion));
                if node.scroll > 0.0 {
                    bar.changed();
                }
                node.scrollbar = Some(bar);
                if self.scrollbar_drag.as_deref() == Some(key.as_str()) {
                    self.scrollbar_drag = None;
                }
            } else if !needs_bar {
                node.scrollbar = None;
            }
            self.geometry_dirty |= node.translation != translation
                || node.fractional_translation != fractional_translation
                || node.rotation != rotation
                || node.scale != scale
                || node.clip_radii != clip_radii
                || node.shape_clip_behavior != shape_clip_behavior
                || node.hard_clip_rect != hard_clip_rect
                || node.layout.pixel_aligned_dpr != layout.pixel_aligned_dpr
                || node.layout.pixel_grid_offset_x != layout.pixel_grid_offset_x;
            engine = node.engine;
            previous_count = std::mem::replace(&mut node.child_count, child_count);
            let widget_changed = node.widget != widget;
            if node.layout != layout || widget_changed {
                let style = engine_style(&layout, &widget);
                if self.taffy.style(node.engine)? != &style {
                    self.taffy.set_style(node.engine, style)?;
                    self.layout_dirty = true;
                }
            }
            if widget_changed
                || node.text_format != text_format
                || node.button_loading != button_loading
                || node.button_leading_icon != button_leading_icon
                || node.button_inset != button_inset
            {
                let measurement = measure(
                    &widget,
                    text_format,
                    button_loading || button_leading_icon.is_some(),
                    button_inset,
                );
                if self.taffy.get_node_context(node.engine) != measurement.as_ref() {
                    self.taffy.set_node_context(node.engine, measurement)?;
                    self.layout_dirty = true;
                }
            }
            reconcile_editor(&widget, &mut node.edit);
            node.widget = widget;
            node.layout = layout;
            node.source = source;
            node.disabled = disabled;
            node.input_excluded = input_excluded;
            node.pointer_barrier = pointer_barrier;
            node.pointer_clip = pointer_clip;
            node.scrollbar_owner = scrollbar_owner.clone();
            node.semantic_role = semantic_role;
            node.semantic_selected = semantic_selected;
            node.semantic_expanded = semantic_expanded;
            node.semantic_value = semantic_value;
            node.hit_target_style = hit_target_style;
            node.button_visual = button_visual;
            node.button_inset = button_inset;
            node.button_leading_icon = button_leading_icon;
            node.segment = segment;
            node.slider_visual = slider_visual;
            if button_loading && !node.button_loading {
                node.loading_started = self.animation_time;
            }
            node.button_loading = button_loading;
            node.button_press_radius = button_press_radius;
            node.switch_track_scale = switch_track_scale;
            node.switch_layout = switch_layout;
            if animated_button_hover {
                if disabled || input_excluded {
                    node.button_hover = Some(ButtonHover::new(
                        self.animation_time,
                        0.0,
                        button_press_radius.is_some(),
                        self.reduce_button_motion,
                    ));
                } else if node
                    .button_hover
                    .as_ref()
                    .is_none_or(|hover| hover.expressive != button_press_radius.is_some())
                {
                    node.button_hover = Some(ButtonHover::new(
                        self.animation_time,
                        if active_hover { 1.0 } else { 0.0 },
                        button_press_radius.is_some(),
                        self.reduce_button_motion,
                    ));
                }
            } else {
                node.button_hover = None;
            }
            node.text_format = text_format;
            node.input_prefix_icon = input_prefix_icon;
            node.obscured_input = input_secret.is_some();
            node.input_secret = input_secret;
            node.semantics_excluded = semantics_excluded;
            node.surface_alpha = surface_alpha;
            node.surface_radii = surface_radii;
            node.surface_fill_bounds = surface_fill_bounds;
            node.surface_fill_origin = None;
            node.surface_border = surface_border;
            node.surface_color = surface_color;
            node.surface_srgba = surface_srgba;
            node.surface_sweep = surface_sweep;
            node.surface_tint = surface_tint;
            node.physical_shadow = physical_shadow;
            node.box_shadows = box_shadows;
            node.attached_surface = attached_surface;
            node.attached_recording_offset = attached_recording_offset;
            node.translation = translation;
            node.fractional_translation = fractional_translation;
            node.visual_offset = visual_offset;
            node.keep_hit_test_position = keep_hit_test_position;
            node.rotation = rotation;
            node.scale = scale;
            node.transformed = transformed || node.visual_offset.is_some();
            node.opacity = opacity;
            node.opacity_layer_bounds = opacity_layer_bounds;
            node.image_blur_sigma = image_blur_sigma;
            node.clip_radii = clip_radii;
            node.shape_clip_behavior = shape_clip_behavior;
            node.hard_clip_rect = hard_clip_rect;
            node.split_handle = split_handle;
            node.split_handle_style = split_handle_style;
            node.split_handle_offset = split_handle_offset;
            if node.parent_key.as_deref() != parent {
                node.parent_key = parent.map(ToOwned::to_owned);
            }
        } else {
            previous_count = 0;
            let parent = parent.map(ToOwned::to_owned);
            let style = engine_style(&layout, &widget);
            engine = match measure(
                &widget,
                text_format,
                button_loading || button_leading_icon.is_some(),
                button_inset,
            ) {
                Some(context) => self.taffy.new_leaf_with_context(style, context)?,
                None => self.taffy.new_leaf(style)?,
            };
            // The next layout clamps the restored offset to the new content extent.
            let scroll = if matches!(widget, Widget::Scroll) {
                self.retained_scroll.remove(&key).unwrap_or_default()
            } else {
                0.0
            };
            let autofocus = match widget {
                Widget::AppSwitch { .. } => switch_layout.autofocus,
                Widget::HitTarget { .. } => {
                    hit_target_style.is_some_and(|s| s.autofocus && !s.exclude_focus)
                }
                _ => false,
            };
            if autofocus && self.focused.is_none() && !disabled && !input_excluded {
                self.focused = Some(key.clone());
                self.focus_by_pointer = false;
            }
            let edit = match &widget {
                Widget::Input { value, .. } => Some(Box::new(TextEditor::at_end(value))),
                _ => None,
            };
            let snapshot = NodeSnapshot {
                id: NodeId(self.next_id),
                key: key.clone(),
                parent: parent.as_ref().map(|parent| self.nodes[parent].id),
                role: semantic_role.unwrap_or_else(|| widget.role()),
                source,
                bounds: Bounds::default(),
                clip: Bounds::default(),
                paint_clip: None,
                visual_bounds: None,
                widget,
                focused: false,
                ink_focus_highlight: false,
                hovered: false,
                button_hover_progress: None,
                switch_track_scale,
                switch_layout,
                paint_origin: (0.0, 0.0),
                local_x_residual: 0.0,
                local_y_residual: 0.0,
                switch_track_hovered: false,
                switch_track_pressed: false,
                switch_drag_fraction: None,
                pressed: false,
                disabled,
                input_excluded,
                semantic_selected,
                semantic_expanded,
                semantic_value,
                hit_target_style,
                button_visual,
                button_inset,
                button_leading_icon,
                segment,
                slider_visual,
                text_format,
                input_prefix_icon,
                obscured_input: input_secret.is_some(),
                semantics_excluded,
                rtl: layout.rtl,
                surface_alpha,
                surface_radii,
                surface_fill_bounds,
                surface_fill_origin: None,
                surface_border,
                surface_color,
                surface_srgba,
                surface_sweep,
                surface_tint,
                physical_shadow,
                box_shadows,
                attached_surface,
                attached_recording_offset,
                rotation,
                scale,
                visual_offset,
                opacity,
                opacity_layer_bounds,
                image_blur_sigma,
                clip_radii,
                shape_clip_behavior,
                hard_clip_rect,
                split_handle,
                split_handle_style,
                split_handle_offset,
                keyboard_focused: false,
                animation_ms: None,
                scroll_dp: scroll,
                max_scroll_dp: 0.0,
                scrollbar: None,
                selection: None,
                caret: None,
                caret_affinity: None,
                preedit: None,
            };
            self.nodes.insert(
                key.clone(),
                Node {
                    snapshot,
                    input_secret,
                    engine,
                    parent_key: parent,
                    layout,
                    semantic_role,
                    pointer_barrier,
                    pointer_clip,
                    scrollbar_owner: scrollbar_owner.clone(),
                    button_loading,
                    loading_started: self.animation_time,
                    button_press_radius,
                    button_hover: animated_button_hover.then(|| {
                        ButtonHover::new(
                            self.animation_time,
                            if active_hover { 1.0 } else { 0.0 },
                            button_press_radius.is_some(),
                            self.reduce_button_motion,
                        )
                    }),
                    translation,
                    fractional_translation,
                    keep_hit_test_position,
                    transformed,
                    child_count,
                    left_residual: 0.0,
                    top_residual: 0.0,
                    layout_parent_y: 0.0,
                    paint_clip_rect: Bounds::default(),
                    order_index,
                    scroll,
                    max_scroll: 0.0,
                    scrollbar: needs_bar
                        .then(|| Box::new(ScrollbarState::new(self.scrollbar_reduced_motion))),
                    edit,
                },
            );
            self.next_id += 1;
            self.layout_dirty = true;
        }
        // Taffy owns the child IDs. Keep existing edges until all subtrees
        // have been reconciled, including moves between parents.
        let mut changed = (previous_count != child_count
            || self.taffy.child_count(engine) != child_count)
            .then(|| Vec::with_capacity(child_count));
        for (index, child) in children.into_iter().enumerate() {
            let id = self.mount(child, Some(&key), disabled, scrollbar_owner.as_ref(), edges)?;
            if changed.is_none() && self.taffy.child_at_index(engine, index)? != id {
                let mut ids = Vec::with_capacity(child_count);
                ids.extend(self.taffy.child_ids(engine).take(index));
                changed = Some(ids);
            }
            if let Some(ids) = &mut changed {
                ids.push(id);
            }
        }
        if let Some(ids) = changed {
            edges.push((engine, ids));
            self.layout_dirty = true;
        }
        self.order[order_index] = key;
        self.nodes
            .get_mut(&self.order[order_index])
            .expect("mounted node")
            .order_index = order_index;
        Ok(engine)
    }

    pub fn invalidate_text_measurements(&mut self) -> Result<(), UiError> {
        if !self.idle_layout.is_empty() {
            self.layout_dirty = true;
            return Ok(());
        }
        for node in self
            .nodes
            .values()
            .filter(|node| node.widget.label().is_some())
        {
            self.taffy.mark_dirty(node.engine)?;
        }
        self.layout_dirty = true;
        Ok(())
    }

    pub fn layout(
        &mut self,
        viewport: Size,
        mut text_size: impl FnMut(&str, f32, Option<f32>) -> Size,
    ) -> Result<(), UiError> {
        self.layout_styled(viewport, |text, size, width, _| {
            text_size(text, size, width)
        })
    }

    pub fn layout_styled(
        &mut self,
        viewport: Size,
        text_size: impl FnMut(&str, f32, Option<f32>, Option<TextFormat>) -> Size,
    ) -> Result<(), UiError> {
        self.layout_styled_logical(
            f64::from(viewport.width),
            f64::from(viewport.height),
            text_size,
        )
    }

    /// Keep the window's fractional logical height until the final positions
    /// are computed. A viewport at 150% may end on a third of a logical pixel.
    pub fn layout_styled_logical(
        &mut self,
        width: f64,
        height: f64,
        mut text_size: impl FnMut(&str, f32, Option<f32>, Option<TextFormat>) -> Size,
    ) -> Result<(), UiError> {
        self.layout_measured(width, height, &mut text_size)
    }

    // Keep Taffy's flex and grid algorithms out of the generic call site.
    // Only text leaves dispatch through the borrowed callback. No boxing or
    // per-node allocations, and a clean layout never invokes the callback.
    #[inline(never)]
    fn layout_measured(
        &mut self,
        width: f64,
        height: f64,
        text_size: &mut dyn FnMut(&str, f32, Option<f32>, Option<TextFormat>) -> Size,
    ) -> Result<(), UiError> {
        let viewport = Size::new(width as f32, height as f32);
        if self.viewport_bottom != height {
            self.viewport_bottom = height;
            self.geometry_dirty = true;
        }
        if self.layout_dirty || self.viewport != viewport {
            self.resume_layout()?;
        }
        let Some(root) = self.root.as_ref() else {
            return Ok(());
        };
        if self.layout_dirty || self.viewport != viewport {
            let node = &self.nodes[root];
            let mut root_style = engine_style(&node.layout, &node.widget);
            root_style.size = tf::Size {
                width: length(viewport.width),
                height: length(viewport.height),
            };
            self.taffy.set_style(node.engine, root_style)?;
            self.taffy.compute_layout_with_measure(
                node.engine,
                tf::Size {
                    width: AvailableSpace::Definite(viewport.width),
                    height: AvailableSpace::Definite(viewport.height),
                },
                |known, available, _, context, _| {
                    let text = context
                        .map(|m| {
                            let width = match (m.wrap, available.width) {
                                (true, AvailableSpace::Definite(w)) => {
                                    Some((w - m.padding).max(1.0))
                                }
                                _ => None,
                            };
                            let width = if m.format.is_some() {
                                known.width.map(|w| (w - m.padding).max(1.0)).or(width)
                            } else {
                                width
                            };
                            let size = text_size(&m.label, m.font_dp, width, m.format);
                            Size::new((size.width + m.padding).max(m.min_width), size.height)
                        })
                        .unwrap_or_default();
                    tf::Size {
                        width: known.width.unwrap_or(text.width),
                        height: known.height.unwrap_or(text.height),
                    }
                },
            )?;
            self.layout_dirty = false;
            self.geometry_dirty = true;
            self.viewport = viewport;
        }
        if self.geometry_dirty {
            let screen = Bounds::new(0.0, 0.0, viewport.width, viewport.height);
            self.position(0, 0.0, 0.0, screen, screen, 0.)?;
            self.geometry_dirty = false;
            self.pending_scroll_geometry = None;
        } else if let Some(key) = self.pending_scroll_geometry.take() {
            self.geometry_dirty = true;
            if self.position_scroll_subtree(&key)? {
                self.geometry_dirty = false;
            } else {
                let screen = Bounds::new(0.0, 0.0, viewport.width, viewport.height);
                self.position(0, 0.0, 0.0, screen, screen, 0.)?;
                self.geometry_dirty = false;
            }
        }
        Ok(())
    }

    // Mount order is preorder. Return the first index after this subtree
    // instead of copying every descendant key on each scrolling frame.
    fn position(
        &mut self,
        index: usize,
        x: f64,
        y: f64,
        clip: Bounds,
        paint_clip: Bounds,
        grid_x: f64,
    ) -> Result<usize, UiError> {
        let node = self
            .nodes
            .get_mut(&self.order[index])
            .expect("mounted node");
        let (local, bottom) = if self.idle_layout.is_empty() {
            Self::local_geometry(&self.taffy, node)?
        } else {
            self.idle_layout[index]
        };
        let translation = node.translation.unwrap_or_default();
        node.layout_parent_y = y;
        let grid_x = grid_x + f64::from(node.layout.pixel_grid_offset_x.unwrap_or_default());
        let mut left = x + f64::from(local.x) + f64::from(translation.x);
        let mut top = y + f64::from(local.y) + f64::from(translation.y);
        if let Some(dpr) = node.layout.pixel_aligned_dpr {
            left = snap_to_device_pixel(left - grid_x, dpr) + grid_x;
            top = snap_to_device_pixel(top, dpr);
        }
        if let Some(fraction) = node.fractional_translation {
            left += f64::from(fraction.x) * f64::from(local.width);
            top += f64::from(fraction.y) * f64::from(local.height);
        }
        let bounds = Bounds::new(left as f32, top as f32, local.width, local.height);
        node.bounds = bounds;
        node.left_residual = left - f64::from(bounds.x);
        node.top_residual = top - f64::from(bounds.y);
        let clip = if node.clip_radii.is_some() || node.hard_clip_rect {
            clip.intersection(bounds)
        } else {
            clip
        };
        node.clip = clip;
        let inherited_paint_clip = paint_clip;
        let paint_clip = if node.clip_radii.is_some() {
            paint_clip.intersection(bounds)
        } else {
            paint_clip
        };
        // A physical surface paints its own outline before it clips its children.
        // Intersecting the surface itself with its rectangular bounds would
        // antialias a fractional edge twice when the opposite edge is offscreen.
        node.paint_clip_rect = if node.physical_shadow.is_some() {
            inherited_paint_clip
        } else {
            paint_clip
        };
        let child_count = node.child_count;
        let mut child_clip = clip;
        let mut child_paint_clip = paint_clip;
        let mut child_top = top;
        if matches!(node.widget, Widget::Scroll) {
            node.max_scroll = (bottom - bounds.height).max(0.0);
            node.scroll = node.scroll.clamp(0.0, node.max_scroll);
            child_top = if node.scroll > 0.0
                && node.scroll == node.max_scroll
                && bounds.bottom() == self.viewport.height
            {
                // Anchor the final content edge directly to the window. Subtracting
                // an already rounded scroll offset can shift a whole glyph row.
                self.viewport_bottom - f64::from(bottom)
            } else {
                top - f64::from(node.scroll)
            };
            child_clip = clip.intersection(bounds);
            if node.max_scroll > 0.0 {
                child_paint_clip = paint_clip.intersection(bounds);
            }
        } else {
            node.scroll = 0.0;
            node.max_scroll = 0.0;
        }
        let mut next = index + 1;
        for _ in 0..child_count {
            next = self.position(next, left, child_top, child_clip, child_paint_clip, grid_x)?;
        }
        Ok(next)
    }

    fn position_scroll_subtree(&mut self, key: &str) -> Result<bool, UiError> {
        let Some(node) = self.nodes.get(key) else {
            return Ok(false);
        };
        if !matches!(node.widget, Widget::Scroll)
            || node.left_residual != 0.0
            || node.top_residual != 0.0
            || (node.physical_shadow.is_some() && node.clip_radii.is_some())
        {
            return Ok(false);
        }
        let index = node.order_index;
        let grid_x = std::iter::successors(Some(node), |node| {
            node.parent_key.as_ref().and_then(|key| self.nodes.get(key))
        })
        .filter_map(|n| n.layout.pixel_grid_offset_x.map(f64::from))
        .sum();
        let left = f64::from(node.bounds.x);
        let top = f64::from(node.bounds.y);
        let child_clip = node.clip.intersection(node.bounds);
        let child_paint_clip = node.paint_clip_rect.intersection(node.bounds);
        let child_count = node.child_count;
        let bottom = if self.idle_layout.is_empty() {
            Self::local_geometry(&self.taffy, node)?.1
        } else {
            self.idle_layout[index].1
        };
        let node = self.nodes.get_mut(key).expect("scroll node");
        node.max_scroll = (bottom - node.bounds.height).max(0.0);
        node.scroll = node.scroll.clamp(0.0, node.max_scroll);
        let child_top = if node.scroll > 0.0
            && node.scroll == node.max_scroll
            && node.bounds.bottom() == self.viewport.height
        {
            self.viewport_bottom - f64::from(bottom)
        } else {
            top - f64::from(node.scroll)
        };
        let mut next = index + 1;
        for _ in 0..child_count {
            next = self.position(next, left, child_top, child_clip, child_paint_clip, grid_x)?;
        }
        Ok(true)
    }

    pub fn advance_animations(&mut self, elapsed: Duration) {
        self.advance_with_motion_preference(elapsed, false);
    }

    /// Whether an opt-in control hover highlight needs animation frames.
    pub fn has_animated_button_hover(&self) -> bool {
        self.nodes.values().any(|node| {
            node.button_hover
                .as_ref()
                .is_some_and(|hover| hover.animating(self.animation_time))
        })
    }

    fn set_hovered(&mut self, next: Option<Key>) {
        if self.hovered == next {
            return;
        }
        let now = self.animation_time;
        if let Some(animation) = self
            .hovered
            .as_ref()
            .and_then(|key| self.nodes.get_mut(key))
            .and_then(|node| node.button_hover.as_mut())
        {
            animation.retarget(now, 0.0, self.reduce_button_motion);
        }
        if let Some(animation) = next
            .as_ref()
            .and_then(|key| self.nodes.get_mut(key))
            .and_then(|node| node.button_hover.as_mut())
        {
            animation.retarget(now, 1.0, self.reduce_button_motion);
        }
        self.hovered = next;
    }

    /// Enable the Flutter desktop reference scrollbar independently of the
    /// ordinary and mobile profiles. Existing scroll positions are retained.
    pub fn set_scrollbar_profile(&mut self, profile: ScrollbarProfile) {
        if self.scrollbar_profile == profile {
            return;
        }
        self.scrollbar_profile = profile;
        self.scrollbar_drag = None;
        for node in self.nodes.values_mut() {
            node.scrollbar = (profile == ScrollbarProfile::FlutterDesktopReference
                && matches!(node.widget, Widget::Scroll))
            .then(|| Box::new(ScrollbarState::new(self.scrollbar_reduced_motion)));
        }
    }

    /// Use Flutter's reduced-motion durations for the reference scrollbar.
    pub fn set_scrollbar_reduced_motion(&mut self, reduced: bool) {
        if self.scrollbar_reduced_motion == reduced {
            return;
        }
        self.scrollbar_reduced_motion = reduced;
        for bar in self
            .nodes
            .values_mut()
            .filter_map(|node| node.scrollbar.as_mut())
        {
            bar.set_reduced_motion(reduced);
        }
    }

    pub fn set_pointer_device(&mut self, device: PointerDevice) {
        if device == PointerDevice::Touch && self.pointer_device != PointerDevice::Touch {
            self.set_hovered(None);
            self.update_scrollbar_hover(None);
        }
        self.pointer_device = device;
    }

    /// Note a desktop window keyboard event or an explicitly simulated keyboard event.
    /// Generic key commands and IME edits do not imply a change of highlight mode.
    pub fn note_keyboard_activity(&mut self) -> bool {
        let changed = self.touch_highlight_mode;
        self.touch_highlight_mode = false;
        changed
    }

    /// Advance scrollbar timing using wall time even when unrelated animations
    /// are disabled by reduced motion.
    pub fn advance_scrollbars(&mut self, elapsed: Duration) -> bool {
        if self.scrollbar_profile != ScrollbarProfile::FlutterDesktopReference {
            return false;
        }
        let mut moved = false;
        for node in self.nodes.values_mut() {
            if let Some(bar) = &mut node.scrollbar {
                moved |= bar.advance(elapsed, &mut node.scroll);
            }
        }
        self.geometry_dirty |= moved;
        moved
    }

    pub fn scrollbar_next_frame(&self) -> Option<Duration> {
        self.scrollbar_next_frame_in(Duration::from_millis(16))
    }

    pub fn scrollbar_next_frame_in(&self, frame_interval: Duration) -> Option<Duration> {
        if self.scrollbar_profile != ScrollbarProfile::FlutterDesktopReference {
            return None;
        }
        self.nodes
            .values()
            .filter(|node| node.max_scroll > 0.0)
            .filter_map(|node| node.scrollbar.as_ref()?.next_frame(frame_interval))
            .min()
    }

    pub fn is_dragging_scrollbar(&self) -> bool {
        self.scrollbar_drag.is_some()
    }

    /// While waiting for horizontal slop, use the latest painted position as
    /// the starting point. Once the drag wins, pointer deltas own the thumb.
    pub fn sync_pending_switch(&mut self, position: impl FnOnce(&str) -> Option<f64>) {
        if let Some(drag) = &mut self.switch_drag
            && !drag.active
            && let Some(value) = position(&drag.key)
        {
            drag.fraction = value.clamp(0.0, 1.0);
        }
    }

    /// Whether a switch has claimed the current horizontal pointer gesture.
    pub fn is_dragging_switch(&self) -> bool {
        self.switch_drag.as_ref().is_some_and(|drag| drag.active)
    }

    /// Logical layout origin after scrolling and translation, before paint
    /// transforms. Use this for platform anchors that consume double precision.
    pub fn logical_origin(&self, key: &str) -> Option<(f64, f64)> {
        let node = self.nodes.get(key)?;
        Some((
            f64::from(node.bounds.x) + node.left_residual,
            f64::from(node.bounds.y) + node.top_residual,
        ))
    }

    /// Current geometry for a mounted anchor, without copying widget data.
    pub fn bounds_and_clip(&self, key: &str) -> Option<(Bounds, Bounds)> {
        self.nodes.get(key).map(|node| (node.bounds, node.clip))
    }

    /// One current node for event adapters. Derived fields match snapshot().
    pub fn node_snapshot(&self, key: &str) -> Option<NodeSnapshot> {
        let (key, node) = self.nodes.get_key_value(key)?;
        Some(self.snapshot_record(key, node))
    }

    fn snapshot_record(&self, key: &Key, node: &Node) -> NodeSnapshot {
        let (paint_origin, local_x_residual, local_y_residual) =
            if node.switch_track_scale.is_some() || node.physical_shadow.is_some() {
                self.paint_origin(node)
            } else {
                (
                    (0.0, 0.0),
                    node.left_residual as f32,
                    node.top_residual as f32,
                )
            };
        NodeSnapshot {
            id: node.id,
            key: key.clone(),
            parent: node.parent_key.as_ref().map(|p| self.nodes[p].id),
            role: node.semantic_role.unwrap_or_else(|| node.widget.role()),
            source: node.source.clone(),
            bounds: node.bounds,
            clip: node.clip,
            paint_clip: (node.paint_clip_rect != node.clip).then_some(node.paint_clip_rect),
            visual_bounds: self.visual_bounds(node),
            widget: node.widget.clone(),
            focused: self.focused.as_ref() == Some(key),
            ink_focus_highlight: self.focused.as_ref() == Some(key)
                && !self.touch_highlight_mode
                && !(self.focus_by_pointer
                    && node
                        .hit_target_style
                        .is_some_and(|style| style.keyboard_focus_only))
                && matches!(
                    node.widget,
                    Widget::HitTarget { .. } | Widget::Button { .. }
                ),
            hovered: self.hovered.as_ref() == Some(key),
            button_hover_progress: node
                .button_hover
                .as_ref()
                .map(|hover| hover.value(self.animation_time)),
            switch_track_scale: node.switch_track_scale,
            switch_layout: node.switch_layout,
            paint_origin,
            local_x_residual,
            local_y_residual,
            switch_track_hovered: matches!(node.widget, Widget::AppSwitch { .. })
                && self.hovered.as_ref() == Some(key)
                && self.hover_position.is_some_and(|(x, y)| {
                    let (x, y) = self.local_pointer(node, x, y);
                    node.switch_layout.hit(
                        node.bounds,
                        node.layout.rtl,
                        node.switch_track_scale,
                        x,
                        y,
                    )
                }),
            switch_track_pressed: self
                .switch_drag
                .as_ref()
                .is_some_and(|drag| drag.track_hit && drag.key == *key),
            switch_drag_fraction: self
                .switch_drag
                .as_ref()
                .filter(|drag| drag.active && drag.key == *key)
                .map(|drag| drag.fraction),
            pressed: self.pressed.as_ref() == Some(key),
            disabled: node.disabled,
            input_excluded: node.input_excluded,
            semantic_selected: node.semantic_selected,
            semantic_expanded: node.semantic_expanded,
            semantic_value: node.semantic_value.clone(),
            hit_target_style: node.hit_target_style,
            button_visual: node.button_visual,
            button_inset: node.button_inset,
            button_leading_icon: node.button_leading_icon,
            segment: node.segment,
            slider_visual: node.slider_visual.clone(),
            text_format: node.text_format,
            input_prefix_icon: node.input_prefix_icon,
            obscured_input: node.obscured_input,
            semantics_excluded: node.semantics_excluded,
            rtl: node.layout.rtl,
            surface_alpha: node.surface_alpha,
            surface_radii: node.surface_radii,
            surface_fill_bounds: node.surface_fill_bounds,
            surface_fill_origin: node.surface_fill_origin,
            surface_border: node.surface_border,
            surface_color: node.surface_color,
            surface_srgba: node.surface_srgba,
            surface_sweep: node.surface_sweep,
            surface_tint: node.surface_tint,
            physical_shadow: node.physical_shadow,
            box_shadows: node.box_shadows.clone(),
            attached_surface: node.attached_surface,
            attached_recording_offset: node.attached_recording_offset,
            rotation: node.rotation,
            scale: node.scale,
            visual_offset: node.visual_offset,
            opacity: node.opacity,
            opacity_layer_bounds: node.opacity_layer_bounds,
            image_blur_sigma: node.image_blur_sigma,
            clip_radii: node.clip_radii,
            shape_clip_behavior: node.shape_clip_behavior,
            hard_clip_rect: node.hard_clip_rect,
            split_handle: node.split_handle,
            split_handle_style: node.split_handle_style,
            split_handle_offset: node.split_handle_offset,
            keyboard_focused: (matches!(
                node.widget,
                Widget::AppSwitch { .. } | Widget::Slider { .. }
            ) || (matches!(node.widget, Widget::HitTarget { .. })
                && node.hit_target_style.is_some()))
                && self.focused.as_ref() == Some(key)
                && !self.focus_by_pointer,
            animation_ms: node.animation_ms_at(self.animation_time),
            scroll_dp: node.scroll,
            max_scroll_dp: node.max_scroll,
            scrollbar: node.scrollbar.as_ref().and_then(|bar| {
                bar.snapshot(node.bounds, node.scroll, node.max_scroll, node.layout.rtl)
            }),
            selection: node.edit.as_ref().map(|edit| {
                let range = edit.selection();
                [range.start, range.end]
            }),
            caret: node.edit.as_deref().map(TextEditor::caret),
            caret_affinity: node.edit.as_deref().map(TextEditor::caret_affinity),
            preedit: node.edit.as_ref().map(|edit| edit.preedit().to_owned()),
        }
    }

    pub fn snapshot(&self, frame_id: u64) -> Snapshot {
        let nodes = self
            .order
            .iter()
            .map(|key| self.snapshot_record(key, &self.nodes[key]))
            .collect();
        Snapshot {
            frame_id,
            nodes,
            viewport: self.viewport,
        }
    }

    /// Whether a mounted node can receive a host animation update without
    /// changing the tree's topology.
    #[doc(hidden)]
    pub fn contains_animated_node(&self, key: &str) -> bool {
        self.nodes.contains_key(key)
    }

    /// Update an already mounted node's paint opacity in place.
    #[doc(hidden)]
    pub fn set_animated_opacity(&mut self, key: &str, opacity: f32) {
        let node = self.nodes.get_mut(key).expect("checked animated node");
        node.snapshot.opacity = Some(opacity);
    }

    /// Place an already laid out paint-only node at a new local logical y
    /// without changing its layout, preserving the same coordinate addition
    /// order as a full layout pass.
    #[doc(hidden)]
    pub fn set_animated_local_y(&mut self, key: &str, local_y: f64) {
        let node = self.nodes.get_mut(key).expect("checked animated node");
        let translation = node.translation.unwrap_or_default();
        // Taffy stores laid-out positions as f32, so match the rounded local
        // offset before adding the f64 parent origin.
        let local_y = f64::from(local_y as f32);
        let mut top = node.layout_parent_y + local_y + f64::from(translation.y);
        if let Some(dpr) = node.layout.pixel_aligned_dpr {
            top = snap_to_device_pixel(top, dpr);
        }
        if let Some(fraction) = node.fractional_translation {
            top += f64::from(fraction.y) * f64::from(node.snapshot.bounds.height);
        }
        let snapped = top as f32;
        node.snapshot.bounds.y = snapped;
        node.top_residual = top - f64::from(snapped);
    }

    /// Update a mounted text/icon node's role color and format while keeping
    /// its measured font metrics and geometry unchanged.
    #[doc(hidden)]
    pub fn set_animated_text_style(
        &mut self,
        key: &str,
        color: ColorRole,
        format: Option<TextFormat>,
    ) {
        let node = self.nodes.get_mut(key).expect("checked animated node");
        node.snapshot.text_format = format;
        match &mut node.snapshot.widget {
            Widget::Icon { color: role, .. }
            | Widget::VectorIcon { color: role, .. }
            | Widget::Text { color: role, .. } => *role = color,
            _ => {}
        }
    }

    /// Refresh derived fields in each node's single canonical record and
    /// return borrowed preorder references without cloning node payloads.
    pub fn borrowed_frame(&mut self, frame_id: u64) -> TreeFrame<'_> {
        for index in 0..self.order.len() {
            let key = self.order[index].as_str();
            let derived = {
                let node = &self.nodes[key];
                let (paint_origin, local_x_residual, local_y_residual) =
                    if node.switch_track_scale.is_some() || node.physical_shadow.is_some() {
                        self.paint_origin(node)
                    } else {
                        (
                            (0.0, 0.0),
                            node.left_residual as f32,
                            node.top_residual as f32,
                        )
                    };
                let focused = self.focused.as_deref() == Some(key);
                (
                    node.parent_key.as_ref().map(|parent| self.nodes[parent].id),
                    node.semantic_role.unwrap_or_else(|| node.widget.role()),
                    self.visual_bounds(node),
                    focused,
                    focused
                        && !self.touch_highlight_mode
                        && !(self.focus_by_pointer
                            && node
                                .hit_target_style
                                .is_some_and(|style| style.keyboard_focus_only))
                        && matches!(
                            node.widget,
                            Widget::HitTarget { .. } | Widget::Button { .. }
                        ),
                    self.hovered.as_deref() == Some(key),
                    node.button_hover
                        .as_ref()
                        .map(|hover| hover.value(self.animation_time)),
                    paint_origin,
                    local_x_residual,
                    local_y_residual,
                    matches!(node.widget, Widget::AppSwitch { .. })
                        && self.hovered.as_deref() == Some(key)
                        && self.hover_position.is_some_and(|(x, y)| {
                            let (x, y) = self.local_pointer(node, x, y);
                            node.switch_layout.hit(
                                node.bounds,
                                node.layout.rtl,
                                node.switch_track_scale,
                                x,
                                y,
                            )
                        }),
                    self.switch_drag
                        .as_ref()
                        .is_some_and(|drag| drag.track_hit && drag.key == *key),
                    self.switch_drag
                        .as_ref()
                        .filter(|drag| drag.active && drag.key == *key)
                        .map(|drag| drag.fraction),
                    self.pressed.as_deref() == Some(key),
                    node.layout.rtl,
                    (matches!(
                        node.widget,
                        Widget::AppSwitch { .. } | Widget::Slider { .. }
                    ) || (matches!(node.widget, Widget::HitTarget { .. })
                        && node.hit_target_style.is_some()))
                        && focused
                        && !self.focus_by_pointer,
                    node.animation_ms_at(self.animation_time),
                    node.scroll,
                    node.max_scroll,
                    node.scrollbar.as_ref().and_then(|bar| {
                        bar.snapshot(node.bounds, node.scroll, node.max_scroll, node.layout.rtl)
                    }),
                    node.edit.as_ref().map(|edit| {
                        let range = edit.selection();
                        [range.start, range.end]
                    }),
                    node.edit.as_deref().map(TextEditor::caret),
                    node.edit.as_deref().map(TextEditor::caret_affinity),
                    node.edit.as_ref().map(|edit| edit.preedit().to_owned()),
                )
            };
            let node = self.nodes.get_mut(key).expect("mounted node");
            node.parent = derived.0;
            node.role = derived.1;
            node.visual_bounds = derived.2;
            node.focused = derived.3;
            node.ink_focus_highlight = derived.4;
            node.hovered = derived.5;
            node.button_hover_progress = derived.6;
            node.paint_origin = derived.7;
            node.local_x_residual = derived.8;
            node.local_y_residual = derived.9;
            node.switch_track_hovered = derived.10;
            node.switch_track_pressed = derived.11;
            node.switch_drag_fraction = derived.12;
            node.pressed = derived.13;
            node.rtl = derived.14;
            node.keyboard_focused = derived.15;
            node.animation_ms = derived.16;
            node.scroll_dp = derived.17;
            node.max_scroll_dp = derived.18;
            node.snapshot.scrollbar = derived.19;
            node.selection = derived.20;
            node.caret = derived.21;
            node.caret_affinity = derived.22;
            node.preedit = derived.23;
            node.paint_clip = (node.paint_clip_rect != node.clip).then_some(node.paint_clip_rect);
        }
        let nodes = self
            .order
            .iter()
            .map(|key| &self.nodes[key].snapshot)
            .collect();
        TreeFrame {
            frame_id,
            viewport: self.viewport,
            nodes,
        }
    }

    /// Current text and keyboard target, regardless of how it gained focus.
    pub fn focused_key(&self) -> Option<&str> {
        self.focused.as_deref()
    }

    /// Returns explicit focus, excluding focus assigned by a pointer press.
    pub fn keyboard_focus_key(&self) -> Option<&str> {
        if self.focus_by_pointer {
            None
        } else {
            self.focused.as_deref()
        }
    }

    /// The captured interactive node and its current logical bounds.
    pub fn pressed_target(&self) -> Option<(&str, Bounds)> {
        let key = self.pressed.as_deref()?;
        self.nodes.get(key).map(|node| (key, node.bounds))
    }

    /// Restore a pointer-activated target without switching to keyboard cues.
    pub fn focus_from_pointer(&mut self, key: &str) -> Result<(), UiError> {
        self.focus(key)?;
        self.focus_by_pointer = true;
        Ok(())
    }

    pub fn focus(&mut self, key: &str) -> Result<(), UiError> {
        let node = self
            .nodes
            .get(key)
            .filter(|n| n.widget.interactive() && !n.disabled && !n.input_excluded)
            .filter(|n| !n.hit_target_style.is_some_and(|s| s.exclude_focus))
            .ok_or_else(|| UiError::InactiveNode(key.to_owned()))?;
        let mut parent = node.parent_key.clone();
        let bounds = node.bounds;
        self.focus_by_pointer = false;
        if self.focused.as_deref() != Some(key) {
            if let Some(previous) = &self.focused {
                if let Some(editor) = self.nodes.get_mut(previous).and_then(|n| n.edit.as_mut()) {
                    editor.set_preedit(String::new());
                }
            }
            self.focused = Some(key.to_owned());
        }
        while let Some(ancestor) = parent {
            let node = self.nodes.get_mut(&ancestor).expect("mounted ancestor");
            parent = node.parent_key.clone();
            if matches!(node.widget, Widget::Scroll) {
                let correction = if bounds.y < node.bounds.y {
                    bounds.y - node.bounds.y
                } else {
                    (bounds.bottom() - node.bounds.bottom()).max(0.0)
                };
                let scroll = (node.scroll + correction).clamp(0.0, node.max_scroll);
                self.geometry_dirty |= scroll != node.scroll;
                if scroll != node.scroll
                    && let Some(bar) = &mut node.scrollbar
                {
                    bar.changed();
                }
                node.scroll = scroll;
            }
        }
        Ok(())
    }

    pub fn scroll_node(&mut self, key: &str, delta: f32) -> Result<(), UiError> {
        let node = self
            .nodes
            .get_mut(key)
            .filter(|n| matches!(n.widget, Widget::Scroll) && !n.input_excluded)
            .ok_or_else(|| UiError::InactiveNode(key.to_owned()))?;
        let scroll = (node.scroll + delta).clamp(0.0, node.max_scroll);
        let changed = scroll != node.scroll;
        let defer_geometry = changed
            && !self.layout_dirty
            && !self.geometry_dirty
            && node.left_residual == 0.0
            && node.top_residual == 0.0
            && !(node.physical_shadow.is_some() && node.clip_radii.is_some());
        if changed && let Some(bar) = &mut node.scrollbar {
            bar.changed();
        }
        node.scroll = scroll;
        if changed {
            if defer_geometry
                && self
                    .pending_scroll_geometry
                    .as_deref()
                    .is_none_or(|pending| pending == key)
            {
                self.pending_scroll_geometry
                    .get_or_insert_with(|| key.to_owned());
            } else {
                self.pending_scroll_geometry = None;
                self.geometry_dirty = true;
            }
        }
        Ok(())
    }

    /// Identify the topmost scrollable content without taking input from controls.
    pub fn content_scroll_target(&self, x: f32, y: f32) -> Option<Key> {
        if self.scrollbar_hit(x, y, false).is_some() {
            return None;
        }
        let key = self.hit(x, y, |node| {
            matches!(node.widget, Widget::Input { .. } | Widget::Slider { .. })
                || (matches!(node.widget, Widget::Scroll)
                    && !node.disabled
                    && node.max_scroll > 0.0)
        })?;
        matches!(self.nodes[&key].widget, Widget::Scroll).then_some(key)
    }

    /// Current and maximum offset of a mounted input-eligible scroll container.
    pub fn scroll_metrics(&self, key: &str) -> Option<(f32, f32)> {
        let node = self.nodes.get(key)?;
        (matches!(node.widget, Widget::Scroll) && !node.disabled && !node.input_excluded)
            .then_some((node.scroll, node.max_scroll))
    }

    /// Returns the node followed by its ancestors, so forward transforms can
    /// be applied in that order and inverse transforms in reverse order.
    fn ancestry<'a>(&'a self, node: &'a Node) -> Vec<&'a Node> {
        let mut result = Vec::new();
        let mut current = Some(node);
        while let Some(node) = current {
            result.push(node);
            current = node.parent_key.as_ref().and_then(|key| self.nodes.get(key));
        }
        result
    }

    fn paint_origin(&self, node: &Node) -> ((f32, f32), f32, f32) {
        let mut parent = node.parent_key.as_ref();
        while let Some(key) = parent {
            let ancestor = &self.nodes[key];
            if matches!(ancestor.widget, Widget::Scroll) {
                return (
                    (ancestor.bounds.x, ancestor.bounds.y),
                    (node.left_residual - ancestor.left_residual) as f32,
                    (node.top_residual - ancestor.top_residual) as f32,
                );
            }
            parent = ancestor.parent_key.as_ref();
        }
        (
            (0.0, 0.0),
            node.left_residual as f32,
            node.top_residual as f32,
        )
    }

    fn visual_bounds(&self, node: &Node) -> Option<Bounds> {
        if !node.transformed {
            return None;
        }
        let path = self.ancestry(node);
        if !node.bounds.visible() {
            return Some(Bounds::new(node.bounds.x, node.bounds.y, 0.0, 0.0));
        }
        let mut visible = transformed_bounds(node.bounds, &path).intersection(Bounds::new(
            0.0,
            0.0,
            self.viewport.width,
            self.viewport.height,
        ));
        for (index, ancestor) in path.iter().enumerate() {
            if ancestor.clip_radii.is_some()
                || ancestor.attached_surface.is_some()
                || ancestor.hard_clip_rect
                || matches!(ancestor.widget, Widget::Scroll)
            {
                visible = visible.intersection(transformed_bounds(ancestor.bounds, &path[index..]));
            }
        }
        Some(visible)
    }

    fn local_pointer(&self, node: &Node, mut x: f32, mut y: f32) -> (f32, f32) {
        if !node.transformed {
            return (x, y);
        }
        for ancestor in self.ancestry(node).into_iter().rev() {
            (x, y) = transform_point(ancestor, x, y, true);
        }
        (x, y)
    }

    fn hit(&self, x: f32, y: f32, predicate: impl Fn(&Node) -> bool) -> Option<Key> {
        self.order
            .iter()
            .rev()
            .find(|key| {
                let node = &self.nodes[*key];
                if node.input_excluded || (!node.pointer_barrier && !predicate(node)) {
                    return false;
                }
                self.node_contains_point(node, x, y)
            })
            .and_then(|key| (!self.nodes[key].pointer_barrier).then(|| key.clone()))
    }

    /// Whether a screen point lies inside a mounted node after visual transforms
    /// and ancestor clips. This checks geometry, not input eligibility or z order.
    pub fn node_contains(&self, key: &str, x: f32, y: f32) -> bool {
        self.nodes
            .get(key)
            .is_some_and(|node| self.node_contains_point(node, x, y))
    }

    /// Check a rounded hit outline without requiring the child painting to be clipped.
    pub fn node_contains_rounded(&self, key: &str, radii: CornerRadii, x: f32, y: f32) -> bool {
        self.nodes.get(key).is_some_and(|node| {
            if !self.node_contains_point(node, x, y) {
                return false;
            }
            let (local_x, local_y) = self.local_pointer(node, x, y);
            radii.contains(node.bounds, local_x, local_y)
        })
    }

    fn node_contains_point(&self, node: &Node, x: f32, y: f32) -> bool {
        if node.transformed {
            if !Bounds::new(0.0, 0.0, self.viewport.width, self.viewport.height).contains(x, y) {
                return false;
            }
            let (mut px, mut py) = (x, y);
            for ancestor in self.ancestry(node).into_iter().rev() {
                (px, py) = transform_point(ancestor, px, py, true);
                if ancestor
                    .clip_radii
                    .is_some_and(|radii| !radii.contains(ancestor.bounds, px, py))
                    || ancestor
                        .attached_surface
                        .is_some_and(|shape| !shape.contains_body(ancestor.bounds, px, py))
                    || ((ancestor.pointer_clip
                        || ancestor.hard_clip_rect
                        || matches!(ancestor.widget, Widget::Scroll))
                        && !ancestor.bounds.contains(px, py))
                {
                    return false;
                }
            }
            return node.bounds.contains(px, py);
        }
        if !node.bounds.contains(x, y) || !node.clip.contains(x, y) {
            return false;
        }
        let mut current = Some(node);
        while let Some(ancestor) = current {
            if (ancestor.pointer_clip && !ancestor.bounds.contains(x, y))
                || ancestor
                    .clip_radii
                    .is_some_and(|radii| !radii.contains(ancestor.bounds, x, y))
                || ancestor
                    .attached_surface
                    .is_some_and(|shape| !shape.contains_body(ancestor.bounds, x, y))
            {
                return false;
            }
            current = ancestor
                .parent_key
                .as_ref()
                .and_then(|key| self.nodes.get(key));
        }
        true
    }

    fn scrollbar_hit(&self, x: f32, y: f32, hover: bool) -> Option<(Key, bool)> {
        if self.scrollbar_profile != ScrollbarProfile::FlutterDesktopReference {
            return None;
        }
        let reveal_on_hover = hover && self.pointer_device == PointerDevice::Mouse;
        let candidate = self.hit(x, y, |node| {
            let (local_x, local_y) = self.local_pointer(node, x, y);
            (node.widget.interactive() && !node.disabled)
                || (node
                    .scrollbar
                    .as_ref()
                    .is_some_and(|bar| reveal_on_hover || bar.visible())
                    && scrollbar::hit(
                        node.bounds,
                        node.scroll,
                        node.max_scroll,
                        node.layout.rtl,
                        local_x,
                        local_y,
                        self.pointer_device,
                        hover,
                    )
                    .is_some())
        })?;
        let mut current = Some(candidate.as_str());
        while let Some(key) = current {
            let node = &self.nodes[key];
            if !node.input_excluded
                && node
                    .scrollbar
                    .as_ref()
                    .is_some_and(|bar| reveal_on_hover || bar.visible())
                && node.clip.contains(x, y)
            {
                let (local_x, local_y) = self.local_pointer(node, x, y);
                if let Some(thumb) = scrollbar::hit(
                    node.bounds,
                    node.scroll,
                    node.max_scroll,
                    node.layout.rtl,
                    local_x,
                    local_y,
                    self.pointer_device,
                    hover,
                ) {
                    return Some((key.to_owned(), thumb));
                }
            }
            current = node.parent_key.as_deref();
        }
        None
    }

    fn update_scrollbar_hover(&mut self, target: Option<&str>) {
        if self.scrollbar_profile != ScrollbarProfile::FlutterDesktopReference {
            return;
        }
        for (key, node) in &mut self.nodes {
            if let Some(bar) = &mut node.scrollbar {
                bar.set_hovered(target == Some(key.as_str()));
            }
        }
    }

    /// Dispatch with a monotonic pointer timestamp, including when animation
    /// clocks are paused for reduced motion. Use consistently for a gesture.
    pub fn input_at(&mut self, input: Input, timestamp: Duration) -> Option<Command> {
        self.input_timestamp = Some(timestamp);
        let result = self.input(input);
        self.input_timestamp = None;
        result
    }

    pub fn input(&mut self, input: Input) -> Option<Command> {
        let result = self.dispatch_input_event(input);
        if self.pressed.is_some() || !self.button_presses.is_empty() {
            self.sync_button_presses(Duration::ZERO, false);
        }
        result
    }

    fn dispatch_input_event(&mut self, input: Input) -> Option<Command> {
        if matches!(
            self.pointer_device,
            PointerDevice::Touch | PointerDevice::Stylus
        ) && matches!(
            &input,
            Input::Pointer { .. }
                | Input::PointerButton { .. }
                | Input::PointerCancel
                | Input::Scroll { .. }
        ) {
            self.touch_highlight_mode = true;
        }
        let active =
            |node: &Node| node.widget.interactive() && !node.disabled && !node.input_excluded;
        match input {
            Input::Pointer { x, y } => {
                if let Some(key) = self.scrollbar_drag.clone() {
                    let (_, local_y) = self.local_pointer(&self.nodes[&key], x, y);
                    let node = self.nodes.get_mut(&key).expect("mounted scrollbar");
                    let bounds = node.bounds;
                    let max_scroll = node.max_scroll;
                    let bar = node
                        .scrollbar
                        .as_mut()
                        .expect("dragging an active scrollbar");
                    if let Some(scroll) = bar.drag_to(local_y, bounds, max_scroll) {
                        if scroll != node.scroll {
                            node.scroll = scroll;
                            bar.changed();
                            self.geometry_dirty = true;
                        }
                    }
                    return None;
                }
                self.update_switch_drag(x, y);
                if matches!(
                    self.pointer_device,
                    PointerDevice::Mouse | PointerDevice::Trackpad
                ) {
                    let target = self.scrollbar_hit(x, y, true).map(|(key, _)| key);
                    self.update_scrollbar_hover(target.as_deref());
                }
                if self.pointer_device != PointerDevice::Touch {
                    self.hover_position = Some((x, y));
                    let next = self.hit(x, y, active);
                    self.set_hovered(next);
                }
                self.pressed
                    .as_ref()
                    .and_then(|key| self.slider_by_pointer(key, x, y))
            }
            Input::PointerLeft => {
                self.hover_position = None;
                self.set_hovered(None);
                self.update_scrollbar_hover(None);
                None
            }
            Input::PointerButton {
                x,
                y,
                phase: Phase::Down,
            } => {
                self.switch_drag = None;
                if let Some((key, thumb)) = self.scrollbar_hit(x, y, false) {
                    let (_, local_y) = self.local_pointer(&self.nodes[&key], x, y);
                    let node = self.nodes.get_mut(&key).expect("mounted scrollbar");
                    let bounds = node.bounds;
                    let scroll = node.scroll;
                    let max_scroll = node.max_scroll;
                    let rtl = node.layout.rtl;
                    let bar = node.scrollbar.as_mut().expect("hit an active scrollbar");
                    if thumb {
                        bar.begin_drag(local_y, scroll);
                        self.scrollbar_drag = Some(key);
                    } else if let Some(geometry) =
                        scrollbar::geometry(bounds, scroll, max_scroll, rtl)
                    {
                        bar.page_by(
                            scroll,
                            bounds.height,
                            max_scroll,
                            local_y > geometry.thumb.y,
                        );
                    }
                    self.pressed = None;
                    return None;
                }
                self.pressed = self.hit(x, y, active);
                if let Some(key) = self.pressed.clone() {
                    if !self.nodes[&key]
                        .hit_target_style
                        .is_some_and(|s| s.exclude_focus)
                    {
                        self.focus_from_pointer(&key).expect("hit interactive node");
                    }
                    self.begin_switch_drag(&key, x, y);
                    self.slider_by_pointer(&key, x, y)
                } else {
                    self.clear_focus();
                    None
                }
            }
            Input::PointerButton {
                x,
                y,
                phase: Phase::Up,
            } => {
                if let Some(key) = self.scrollbar_drag.take() {
                    self.end_scrollbar_drag(&key);
                    return None;
                }
                self.update_switch_drag(x, y);
                if let Some(drag) = self.switch_drag.take() {
                    if drag.active {
                        self.pressed = None;
                        let node = self.nodes.get(&drag.key)?;
                        let Widget::AppSwitch { checked, .. } = node.widget else {
                            return None;
                        };
                        let value = drag.selected(self.input_time());
                        return (value != checked).then_some(Command::ChangeBool {
                            key: drag.key,
                            value,
                        });
                    }
                }
                let key = self.pressed.take()?;
                if matches!(self.nodes[&key].widget, Widget::Slider { .. }) {
                    self.slider_by_pointer(&key, x, y)
                } else {
                    let released = self.hit(x, y, active);
                    (released.as_ref() == Some(&key))
                        .then(|| self.activate(&key))
                        .flatten()
                }
            }
            Input::PointerCancel => {
                self.switch_drag = None;
                if let Some(key) = self.scrollbar_drag.take() {
                    self.end_scrollbar_drag(&key);
                }
                self.pressed = None;
                None
            }
            Input::Scroll { x, y, delta } => {
                if self.switch_drag.is_some() {
                    self.switch_drag = None;
                    self.pressed = None;
                }
                if let Some(key) = self.hit(x, y, |node| {
                    !node.disabled
                        && match delta.is_sign_positive() {
                            true => node.scroll < node.max_scroll,
                            false => node.scroll > 0.0,
                        }
                }) {
                    self.scroll_node(&key, delta).expect("hit scrollable node");
                }
                None
            }
            Input::LoseFocus => {
                self.switch_drag = None;
                if let Some(key) = self.scrollbar_drag.take() {
                    self.end_scrollbar_drag(&key);
                }
                self.update_scrollbar_hover(None);
                self.clear_focus();
                self.pressed = None;
                self.set_hovered(None);
                None
            }
            Input::Composition(text) => {
                if let Some(node) = self
                    .focused
                    .as_ref()
                    .and_then(|key| self.nodes.get_mut(key))
                {
                    let text = if node.obscured_input {
                        crate::model::ObscuredInput::mask(&text)
                    } else {
                        text
                    };
                    if let Some(edit) = node.edit.as_mut() {
                        edit.set_preedit(text);
                    }
                }
                None
            }
            Input::Text(text) => self.insert(&text),
            Input::SetTextSelection { anchor, caret } => {
                if let Some(node) = self
                    .focused
                    .as_ref()
                    .and_then(|key| self.nodes.get_mut(key))
                {
                    let snapshot = &node.snapshot;
                    if let (Widget::Input { value, .. }, Some(edit)) =
                        (&snapshot.widget, &mut node.edit)
                    {
                        edit.set_byte_selection(value, anchor, caret);
                    }
                }
                None
            }
            Input::SetTextSelectionAffinity {
                anchor,
                caret,
                affinity,
            } => {
                if let Some(node) = self
                    .focused
                    .as_ref()
                    .and_then(|key| self.nodes.get_mut(key))
                {
                    let snapshot = &node.snapshot;
                    if let (Widget::Input { value, .. }, Some(edit)) =
                        (&snapshot.widget, &mut node.edit)
                    {
                        edit.set_byte_selection_affinity(value, anchor, caret, affinity);
                    }
                }
                None
            }
            Input::ReplaceTextRange {
                start,
                end,
                text,
                anchor,
                caret,
            } => self.replace_text_range(start..end, &text, anchor, caret),
            Input::Key {
                key,
                shift,
                shortcut,
            } => self.key(key, shift, shortcut),
        }
    }

    fn end_scrollbar_drag(&mut self, key: &str) {
        self.nodes
            .get_mut(key)
            .and_then(|node| node.scrollbar.as_mut())
            .expect("dragging an active scrollbar")
            .end_drag();
    }

    fn input_time(&self) -> Duration {
        if let Some(timestamp) = self.input_timestamp {
            return timestamp;
        }
        #[cfg(not(target_family = "wasm"))]
        {
            self.input_clock_start.elapsed()
        }
        #[cfg(target_family = "wasm")]
        {
            self.animation_time
        }
    }

    fn begin_switch_drag(&mut self, key: &str, x: f32, y: f32) {
        let node = &self.nodes[key];
        let Widget::AppSwitch { checked, .. } = node.widget else {
            return;
        };
        let (x, y) = self.local_pointer(node, x, y);
        let track_hit =
            node.switch_layout
                .hit(node.bounds, node.layout.rtl, node.switch_track_scale, x, y);
        let scale = node.switch_track_scale.unwrap_or(1.0);
        let slop = match self.pointer_device {
            PointerDevice::Mouse | PointerDevice::Trackpad => 1.0,
            _ => 18.0,
        };
        self.switch_drag = Some(switch_drag::SwitchDrag::new(
            key.to_owned(),
            x,
            y,
            checked,
            node.layout.rtl,
            track_hit,
            scale,
            slop,
            self.input_time(),
        ));
    }

    fn update_switch_drag(&mut self, x: f32, y: f32) {
        let Some(drag) = self.switch_drag.as_ref() else {
            return;
        };
        let Some(node) = self.nodes.get(&drag.key) else {
            self.switch_drag = None;
            return;
        };
        let (x, y) = self.local_pointer(node, x, y);
        let now = self.input_time();
        let drag = self.switch_drag.as_mut().expect("switch drag present");
        if drag.update(x, y, now) {
            self.switch_drag = None;
            self.pressed = None;
        }
    }

    fn clear_focus(&mut self) {
        if let Some(key) = self.focused.take() {
            if let Some(edit) = &mut self.nodes.get_mut(&key).expect("focused node").edit {
                edit.set_preedit(String::new());
            }
        }
    }

    fn activate(&self, key: &str) -> Option<Command> {
        if self.nodes[key].input_excluded {
            return None;
        }
        match self.nodes[key].widget {
            Widget::Button { .. } | Widget::HitTarget { .. } => Some(Command::Click {
                key: key.to_owned(),
            }),
            Widget::AppSwitch { checked, .. } | Widget::Checkbox { checked, .. } => {
                Some(Command::ChangeBool {
                    key: key.to_owned(),
                    value: !checked,
                })
            }
            Widget::Radio {
                selected: false, ..
            } => Some(Command::ChangeBool {
                key: key.to_owned(),
                value: true,
            }),
            _ => None,
        }
    }

    fn slider_by_pointer(&self, key: &str, x: f32, y: f32) -> Option<Command> {
        let node = &self.nodes[key];
        if node.split_handle {
            return None;
        }
        let Widget::Slider {
            value,
            min,
            max,
            step,
            ..
        } = node.widget
        else {
            return None;
        };
        let (x, _) = self.local_pointer(node, x, y);
        let fraction = if let Some(spec) = &node.slider_visual {
            let height = (spec.track_height as f32)
                .min(node.bounds.height)
                .min(node.bounds.width);
            let inset = height * 0.5 + 2.0;
            let span = (node.bounds.width - 2.0 * inset).max(1.0);
            ((x - node.bounds.x - inset) / span).clamp(0.0, 1.0)
        } else {
            ((x - node.bounds.x - 14.0) / (node.bounds.width - 28.0).max(1.0)).clamp(0.0, 1.0)
        };
        let fraction = if node.layout.rtl {
            1.0 - fraction
        } else {
            fraction
        };
        number_change(key, value, min + fraction * (max - min), min, max, step)
    }

    fn focus_next(&mut self, reverse: bool) {
        let keys: Vec<_> = self
            .order
            .iter()
            .filter(|key| {
                let node = &self.nodes[*key];
                node.widget.interactive()
                    && !node.disabled
                    && !node.input_excluded
                    && node
                        .hit_target_style
                        .is_none_or(|s| !s.exclude_focus && !s.skip_traversal)
            })
            .cloned()
            .collect();
        let Some(last) = keys.len().checked_sub(1) else {
            return;
        };
        let index = self
            .focused
            .as_ref()
            .and_then(|focus| keys.iter().position(|k| k == focus));
        let next = match (index, reverse) {
            (None, true) | (Some(0), true) => last,
            (None, false) => 0,
            (Some(i), true) => i - 1,
            (Some(i), false) => (i + 1) % keys.len(),
        };
        self.focus(&keys[next]).expect("interactive focus target");
    }
}

fn number_change(
    key: &str,
    current: f32,
    target: f32,
    min: f32,
    max: f32,
    step: f32,
) -> Option<Command> {
    let rounded = if step > 0.0 && target != max {
        let index = ((target - min) / step).round();
        let divisions = (max - min) / step;
        if divisions > 0.0 && divisions.fract() == 0.0 {
            // A closed set of stops uses index / count. Multiplying a
            // rounded step drifts from the pointer value at the same stop.
            let fraction = f64::from(index) / f64::from(divisions);
            (f64::from(min) + fraction * (f64::from(max) - f64::from(min))) as f32
        } else {
            min + index * step
        }
    } else {
        target
    };
    let value = rounded.clamp(min, max);
    (value != current).then(|| Command::ChangeNumber {
        key: key.to_owned(),
        value,
    })
}

fn reconcile_editor(widget: &Widget, editor: &mut Option<Box<TextEditor>>) {
    match (widget, editor.as_mut()) {
        (Widget::Input { value, .. }, Some(edit)) => edit.reconcile(value),
        (Widget::Input { value, .. }, None) => *editor = Some(Box::new(TextEditor::at_end(value))),
        _ => *editor = None,
    }
}

mod intrinsic_layout;
use intrinsic_layout::{engine_style, measure};

#[cfg(test)]
mod borrowed_frame_tests {
    use super::*;
    use crate::ColorRole;

    #[test]
    fn icon_accepts_color_blend_text_format() {
        let view = View::new(
            "icon",
            Widget::Icon {
                icon: MaterialIcon::WidgetsOutlined,
                size: 18.0,
                color: ColorRole::OnSurfaceVariant,
            },
        )
        .with_text_format(TextFormat {
            weight: 400.0,
            color_blend: Some((ColorRole::Primary, 0.5)),
            ..TextFormat::default()
        });

        let mut tree = UiTree::default();
        tree.reconcile(view).unwrap();
        let snapshot = tree.snapshot(0);
        assert_eq!(
            snapshot.nodes[0].text_format.unwrap().color_blend,
            Some((ColorRole::Primary, 0.5)),
        );
    }

    fn page() -> View {
        View::group(
            "root",
            [
                View::new(
                    "field",
                    Widget::Input {
                        label: "name".into(),
                        value: "中文".into(),
                        hint: String::new(),
                        multiline: false,
                    },
                )
                .with_layout(Layout {
                    height: Some(40.0),
                    ..Layout::default()
                }),
                View::new(
                    "switch",
                    Widget::AppSwitch {
                        label: "switch".into(),
                        checked: false,
                    },
                )
                .with_layout(Layout {
                    height: Some(48.0),
                    ..Layout::default()
                }),
                View::new("scroll", Widget::Scroll)
                    .with_layout(Layout {
                        height: Some(120.0),
                        ..Layout::default()
                    })
                    .with_children((0..24).map(|index| {
                        View::text(format!("row.{index}"), format!("行 {index}"), 14.0)
                    })),
            ],
        )
        .with_layout(Layout {
            padding: 12.0,
            gap: 8.0,
            ..Layout::default()
        })
    }

    fn assert_same(frame: &TreeFrame<'_>, expected: &Snapshot) {
        assert_eq!(frame.len(), expected.nodes.len());
        assert_eq!(frame.viewport, expected.viewport);
        for (actual, expected) in frame.iter().copied().zip(&expected.nodes) {
            assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
        }
    }

    fn assert_same_geometry(actual: &UiTree, expected: &UiTree) {
        assert_eq!(actual.order, expected.order);
        for key in &actual.order {
            let (actual, expected) = (&actual.nodes[key], &expected.nodes[key]);
            let geometry = |node: &Node| {
                [
                    node.bounds.x,
                    node.bounds.y,
                    node.bounds.width,
                    node.bounds.height,
                    node.clip.x,
                    node.clip.y,
                    node.clip.width,
                    node.clip.height,
                    node.paint_clip_rect.x,
                    node.paint_clip_rect.y,
                    node.paint_clip_rect.width,
                    node.paint_clip_rect.height,
                    node.scroll,
                    node.max_scroll,
                ]
                .map(f32::to_bits)
            };
            assert_eq!(
                geometry(actual),
                geometry(expected),
                "geometry mismatch at {key}"
            );
            assert_eq!(
                (
                    actual.left_residual.to_bits(),
                    actual.top_residual.to_bits()
                ),
                (
                    expected.left_residual.to_bits(),
                    expected.top_residual.to_bits()
                ),
                "residual mismatch at {key}",
            );
        }
    }

    fn measure_scroll_test(_: &str, _: f32, _: Option<f32>) -> Size {
        Size::new(64.0, 20.0)
    }

    #[test]
    fn borrowed_frame_matches_owned_snapshot_after_interaction() -> Result<(), UiError> {
        let mut tree = UiTree::default();
        tree.reconcile(page())?;
        tree.layout(Size::new(400.0, 300.0), |_, _, _| Size::new(64.0, 20.0))?;
        tree.focus("field")?;
        tree.input(Input::SetTextSelection {
            anchor: 0,
            caret: 3,
        });
        tree.scroll_node("scroll", 70.0)?;

        let expected = tree.snapshot(7);
        let frame = tree.borrowed_frame(7);
        assert_same(&frame, &expected);
        assert_eq!(frame.nodes()[0].key, "root");
        assert_eq!(frame.nodes().len(), 28);
        let expected_after = tree.snapshot(8);
        let frame_after = tree.borrowed_frame(8);
        assert_same(&frame_after, &expected_after);

        let switch = expected
            .nodes
            .iter()
            .find(|node| node.key == "switch")
            .expect("switch node");
        let x = switch.bounds.x + switch.bounds.width * 0.75;
        let y = switch.bounds.y + switch.bounds.height * 0.5;
        tree.input(Input::Pointer { x, y });
        let hovered = tree.snapshot(9);
        let frame = tree.borrowed_frame(9);
        assert_same(&frame, &hovered);
        assert!(
            frame
                .nodes()
                .iter()
                .any(|node| node.key == "switch" && node.hovered)
        );
        Ok(())
    }

    #[test]
    fn scroll_subtree_geometry_matches_full_positioning() -> Result<(), UiError> {
        let viewport = Size::new(400.0, 300.0);
        let mut fast = UiTree::default();
        fast.reconcile(page())?;
        fast.layout(viewport, measure_scroll_test)?;
        let mut full = UiTree::default();
        full.reconcile(page())?;
        full.layout(viewport, measure_scroll_test)?;

        let bounds = fast.nodes["scroll"].bounds;
        let samples: Vec<_> = (0..11)
            .map(|step| {
                (
                    bounds.x + bounds.width * 0.5,
                    bounds.y + (bounds.height - 1.0) * step as f32 / 10.0,
                )
            })
            .collect();
        let hits = |tree: &UiTree| {
            samples
                .iter()
                .map(|&(x, y)| tree.hit(x, y, |_| true))
                .collect::<Vec<_>>()
        };
        let before_hits = hits(&fast);

        fast.scroll_node("scroll", 70.0)?;
        full.scroll_node("scroll", 70.0)?;
        assert!(fast.pending_scroll_geometry.is_some());
        assert!(!fast.geometry_dirty);
        full.pending_scroll_geometry = None;
        full.geometry_dirty = true;
        fast.layout(viewport, measure_scroll_test)?;
        full.layout(viewport, measure_scroll_test)?;

        assert!(fast.pending_scroll_geometry.is_none());
        assert_same_geometry(&fast, &full);
        assert_eq!(fast.scroll_metrics("scroll"), full.scroll_metrics("scroll"));
        assert_eq!(hits(&fast), hits(&full));
        assert_ne!(before_hits, hits(&fast));
        Ok(())
    }
}
