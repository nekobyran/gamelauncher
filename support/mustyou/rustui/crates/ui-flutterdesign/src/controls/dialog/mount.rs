//! Retained modal route and composable AlertDialog content.

use ui_core::{
    AbsolutePosition, AttachedSurface, Bounds, ColorRole, Command, CornerRadii, Input, KeyInput,
    Layout, NodeId, NodeSnapshot, Phase, PhysicalShadow, Role, Size as UiSize, Snapshot, UiError,
    UiTree, View, Widget,
};
use ui_render::{Rect, Scene, Size};

use super::{
    AppAttachedCardShape, AppMaterialDialog, AppMaterialDialogMotion, AppMaterialDialogRoute,
    DIALOG_INSET, DialogChildMetrics, DialogColors, DialogEvent, DialogPresentation,
    DialogSnapshot, desktop_safe_bounds, dialog_scroll_height, flutter_fade_opacity,
};

/// Logical viewport and safe-area/keyboard insets supplied by the window host.
#[derive(Clone, Copy, Debug, Default)]
pub struct AppDialogViewport {
    pub size: UiSize,
    pub safe_left: f32,
    pub safe_top: f32,
    pub safe_right: f32,
    pub safe_bottom: f32,
    pub view_bottom: f32,
}

impl AppDialogViewport {
    pub fn new(size: UiSize) -> Self {
        Self {
            size,
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppMaterialModalEvent {
    /// Commands from the dialog's supplied child, or from the host when closed.
    Command(Command),
    DismissStarted,
    Opened,
    Closed,
}

/// Route state is separate from the caller's model and from its retained View.
#[derive(Clone, Debug)]
pub struct AppMaterialDialogModal {
    pub route: AppMaterialDialogRoute,
    pub reduce_motion: bool,
    /// Flutter defaults to 0x80000000; hosts may inject DialogTheme's override.
    pub barrier_color: [u8; 4],
    /// Material 3 AlertDialog defaults to surfaceContainerHigh.
    pub surface_role: ColorRole,
    /// Explicit DialogTheme background, when supplied by the host.
    pub surface_color: Option<[u8; 4]>,
    previous_focus: Option<String>,
    barrier_pressed: bool,
    pub(super) input_motion: Option<Box<super::prompt::InputMotion>>,
}

/// `previous_focus` is the key focused before the route was mounted.
pub fn show_app_material_dialog(
    presentation: DialogPresentation,
    reduce_motion: bool,
    previous_focus: Option<String>,
) -> AppMaterialDialogModal {
    show_app_material_dialog_with_motion(
        presentation,
        reduce_motion,
        previous_focus,
        AppMaterialDialogMotion::Spatial,
    )
}

/// Use `MaterialReference` for the framework's explicit reference animation.
pub fn show_app_material_dialog_with_motion(
    presentation: DialogPresentation,
    reduce_motion: bool,
    previous_focus: Option<String>,
    motion: AppMaterialDialogMotion,
) -> AppMaterialDialogModal {
    AppMaterialDialogModal {
        route: AppMaterialDialogRoute::new_with_motion(presentation, reduce_motion, motion),
        reduce_motion,
        barrier_color: [0, 0, 0, 128],
        surface_role: ColorRole::SurfaceContainerHigh,
        surface_color: None,
        previous_focus,
        barrier_pressed: false,
        input_motion: None,
    }
}

impl AppMaterialDialogModal {
    /// Apply FlutterDesign AppTheme's dialog scrim. Unthemed routes keep black50.
    pub fn apply_app_barrier(&mut self, transparent_window: bool) {
        self.barrier_color = Self::app_barrier_color(transparent_window);
    }

    pub(crate) fn app_barrier_color(transparent_window: bool) -> [u8; 4] {
        [0, 0, 0, if transparent_window { 82 } else { 0x8a }]
    }

    pub fn previous_focus_from(tree: &UiTree) -> Option<String> {
        tree.snapshot(0)
            .nodes
            .into_iter()
            .find(|node| node.focused)
            .map(|node| node.key)
    }

    pub fn is_animating(&self) -> bool {
        self.route.mounted
            && if self.route.motion == AppMaterialDialogMotion::Spatial {
                self.route.response.moving() || !self.route.opening
            } else if self.route.opening {
                self.route.controller < 1.0
            } else {
                self.route.controller > 0.0
            }
    }

    /// Whether the mounted route is still blocking input to its host.
    pub fn blocks_host_input(&self) -> bool {
        self.route.is_mounted() && self.route.opening
    }

    pub fn geometry(&self, viewport: AppDialogViewport, content: Size) -> Option<DialogSnapshot> {
        self.geometry_at_width(viewport, content, f64::from(viewport.size.width))
    }

    /// Preserve the width before the layout engine rounds it to f32.
    pub fn geometry_at_width(
        &self,
        viewport: AppDialogViewport,
        content: Size,
        logical_width: f64,
    ) -> Option<DialogSnapshot> {
        let top = if self.route.presentation == DialogPresentation::Mobile {
            viewport.safe_top
        } else {
            0.0
        };
        let bounds = Rect::new(
            0.0,
            f64::from(top),
            logical_width,
            f64::from(viewport.size.height),
        );
        self.route.snapshot(
            bounds,
            content,
            (
                f64::from(viewport.safe_left),
                f64::from(viewport.safe_right),
            ),
            f64::from(viewport.safe_bottom.max(viewport.view_bottom)),
        )
    }

    /// Compose the route over `host`; the caller rebuilds this after input or a
    /// frame advance and routes input through `dispatch_input`.
    pub fn mount(
        &self,
        base: &str,
        host: View,
        child: View,
        viewport: AppDialogViewport,
        content: Size,
    ) -> View {
        self.mount_at_width(
            base,
            host,
            child,
            viewport,
            content,
            f64::from(viewport.size.width),
        )
    }

    /// Mount a dialog using the same fractional viewport as the page it covers.
    pub fn mount_at_width(
        &self,
        base: &str,
        mut host: View,
        mut child: View,
        viewport: AppDialogViewport,
        content: Size,
        logical_width: f64,
    ) -> View {
        let screen = Rect::new(0.0, 0.0, logical_width, f64::from(viewport.size.height));
        host.layout.width = Some(viewport.size.width);
        host.layout.height = Some(viewport.size.height);
        host.layout.absolute = Some(AbsolutePosition {
            left: 0.0,
            top: 0.0,
        });
        if self.route.is_mounted() {
            host = host.with_semantics_excluded();
        }
        if self.blocks_host_input() {
            host = host.with_input_excluded();
        }
        let mut layers = vec![host];
        if let Some(snapshot) = self.geometry_at_width(viewport, content, logical_width) {
            let barrier_alpha =
                (f64::from(self.barrier_color[3]) / 255.0 * self.route.barrier_progress()) as f32;
            let mut barrier = View::new(
                format!("{base}/barrier-paint"),
                Widget::Surface {
                    color: ColorRole::Scrim,
                    radius: 0.0,
                },
            )
            .with_layout(positioned(screen))
            .with_surface_color(self.barrier_color)
            .with_surface_alpha(barrier_alpha)
            .with_semantics_excluded();
            if self.blocks_host_input() {
                barrier = barrier.with_pointer_barrier();
            }
            layers.push(barrier);
            let body = snapshot.body;
            let local = Rect::new(0.0, 0.0, body.width(), body.height());
            if child.key != format!("{base}/dialog") {
                let title = child.widget.label().unwrap_or_default().to_owned();
                child.layout.width = None;
                child.layout.height = None;
                child.layout.grow = 1.0;
                child = View::new(format!("{base}/dialog"), Widget::Dialog { title })
                    .with_children([child]);
            }
            child.layout.width = Some(body.width().max(0.0) as f32);
            child.layout.height = Some(body.height().max(0.0) as f32);
            child.layout.absolute = Some(AbsolutePosition {
                left: 0.0,
                top: 0.0,
            });
            let desktop = self.route.presentation == DialogPresentation::Desktop;
            let mut chrome = View::new(
                format!("{base}/chrome"),
                Widget::Surface {
                    color: self.surface_role,
                    radius: if desktop {
                        28.0
                    } else {
                        self.route.mobile_radius.max(0.0) as f32
                    },
                },
            )
            .with_layout(positioned(local))
            .with_physical_shadow(PhysicalShadow {
                elevation: 6.0,
                color: ColorRole::Shadow,
                alpha: if desktop { 1.0 } else { 0.0 },
                transparent_occluder: self.surface_color.is_some_and(|color| color[3] != 255),
            });
            if let Some(color) = self.surface_color {
                chrome = chrome.with_surface_color(color);
            }
            if desktop {
                chrome = chrome.with_attached_surface(AttachedSurface {
                    connection_radius: snapshot.shoulder_radius,
                    bottom_radius: 28.0,
                    connect_left: true,
                    connect_right: true,
                });
                // The desktop shell remains a repaint boundary after the
                // transition, including when reduced motion skips the fade.
                let safe = desktop_safe_bounds(
                    screen,
                    (
                        f64::from(viewport.safe_left),
                        f64::from(viewport.safe_right),
                    ),
                    f64::from(viewport.safe_bottom.max(viewport.view_bottom)),
                );
                let available = safe.width();
                let shell_width = self
                    .route
                    .desktop_max_width
                    .max(0.0)
                    .min((available - 2.0 * snapshot.shoulder_radius).max(0.0));
                let shell_left = safe.x0 + (available - shell_width) / 2.0;
                chrome = chrome.with_attached_recording_offset((shell_left - body.x0) as f32, 0.0);
                // The route and material form two translated layout nodes.
                // Pass on the part of the slide lost by the route's f32 offset.
                let slide = snapshot.translate_y;
                let remainder = (slide - f64::from(slide as f32)) as f32;
                if remainder != 0.0 {
                    chrome = chrome.with_translation(0.0, remainder);
                }
            }
            chrome = chrome.with_children([child]);
            let mut route_body = View::group(format!("{base}/route-body"), [chrome])
                .with_layout(positioned(body))
                .with_translation(0.0, snapshot.translate_y as f32);
            if !desktop {
                route_body = route_body.with_scale(
                    snapshot.scale as f32,
                    snapshot.scale as f32,
                    body.width() as f32 / 2.0,
                    body.height() as f32 / 2.0,
                );
            }
            if !self.reduce_motion {
                let opacity = flutter_fade_opacity(snapshot.opacity);
                if opacity < 1.0 {
                    route_body = route_body.with_opacity(opacity);
                    if !desktop {
                        route_body = route_body.with_opacity_layer_bounds(Bounds::new(
                            0.0,
                            0.0,
                            body.width() as f32,
                            body.height() as f32,
                        ));
                    }
                }
                if opacity == 0.0 && self.route.opening {
                    route_body = route_body.with_semantics_excluded();
                }
            }
            if !self.route.opening {
                route_body = route_body.with_input_excluded();
            }
            if desktop {
                let safe = desktop_safe_bounds(
                    screen,
                    (
                        f64::from(viewport.safe_left),
                        f64::from(viewport.safe_right),
                    ),
                    f64::from(viewport.safe_bottom.max(viewport.view_bottom)),
                );
                route_body.layout = positioned(Rect::new(
                    body.x0 - safe.x0,
                    body.y0 - safe.y0,
                    body.x1 - safe.x0,
                    body.y1 - safe.y0,
                ));
                let left = body.x0 - safe.x0;
                route_body = route_body.with_translation(
                    (left - f64::from(left as f32)) as f32,
                    snapshot.translate_y as f32,
                );
                layers.push(
                    View::group(format!("{base}/safe-clip"), [route_body])
                        .with_layout(positioned(safe))
                        .with_hard_clip_rect(),
                );
            } else {
                layers.push(route_body);
            }
        }
        View::group(format!("{base}/route-root"), layers)
            .with_layout(Layout {
                width: Some(viewport.size.width),
                height: Some(viewport.size.height),
                ..Layout::default()
            })
            .with_hard_clip_rect()
    }

    /// Compatibility hook for callers that override the surface color in
    /// `ui_material3::paint_with`. Mounted chrome paints its physical shadow
    /// through the normal painter, so the hook does not draw it a second time.
    pub fn paint_chrome(
        &self,
        base: &str,
        scene: &mut Scene,
        node: &NodeSnapshot,
        snapshot: &DialogSnapshot,
        colors: DialogColors,
    ) -> bool {
        if node.key != format!("{base}/chrome") {
            return false;
        }
        let b = node.bounds;
        let rect = Rect::new(
            f64::from(b.x),
            f64::from(b.y),
            f64::from(b.right()),
            f64::from(b.bottom()),
        );
        let path = if self.route.presentation == DialogPresentation::Desktop {
            AppAttachedCardShape {
                connection_radius: snapshot.shoulder_radius,
                bottom_radius: 28.0,
                connect_left: true,
                connect_right: true,
            }
            .path(rect)
        } else {
            super::super::geometry::rounded_rect(rect, self.route.mobile_radius.max(0.0))
        };
        if node.physical_shadow.is_none() {
            scene.shadow(
                rect,
                self.route.mobile_radius.max(0.0) as f32,
                6.0,
                colors.shadow,
            );
        }
        scene.fill_path(path, colors.surface);
        true
    }

    /// Call once after the mounted tree has been reconciled and laid out.
    pub fn focus_initial(
        &self,
        tree: &mut UiTree,
        base: &str,
        preferred: Option<&str>,
    ) -> Result<(), UiError> {
        let snapshot = tree.snapshot(0);
        let root = dialog_root(&snapshot, base)
            .ok_or_else(|| UiError::InactiveNode(format!("{base}/dialog")))?;
        let target = if let Some(key) = preferred {
            Some(
                snapshot
                    .nodes
                    .iter()
                    .find(|node| {
                        node.key == key
                            && descendant(&snapshot, node, root)
                            && !node.disabled
                            && node.widget.interactive()
                    })
                    .ok_or_else(|| UiError::InactiveNode(key.to_owned()))?,
            )
        } else {
            snapshot.nodes.iter().find(|node| {
                descendant(&snapshot, node, root) && !node.disabled && node.widget.interactive()
            })
        };
        if let Some(node) = target {
            tree.focus(&node.key)?;
        }
        Ok(())
    }

    pub fn has_modal_focus(&self, tree: &UiTree, base: &str) -> bool {
        let snapshot = tree.snapshot(0);
        dialog_root(&snapshot, base).is_some_and(|root| {
            snapshot
                .nodes
                .iter()
                .any(|node| node.focused && descendant(&snapshot, node, root))
        })
    }

    /// Keep the background out of accessibility while the route is mounted.
    /// During exit, expose its interactive nodes as disabled.
    pub fn semantic_snapshot(&self, base: &str, snapshot: &Snapshot) -> Snapshot {
        if !self.route.is_mounted() {
            return snapshot.clone();
        }
        let mut filtered = snapshot.clone();
        if let Some(root) = dialog_root(snapshot, base) {
            filtered
                .nodes
                .retain(|node| descendant(snapshot, node, root));
            if let Some(node) = filtered.nodes.first_mut() {
                node.parent = None;
            }
            if !self.blocks_host_input() {
                for node in &mut filtered.nodes {
                    if node.widget.interactive()
                        || node.semantic_expanded.is_some()
                        || matches!(
                            node.role,
                            Role::Tab
                                | Role::Button
                                | Role::Switch
                                | Role::CheckBox
                                | Role::Radio
                                | Role::TextInput
                                | Role::Slider
                                | Role::ScrollView
                        )
                    {
                        node.disabled = true;
                    }
                }
            }
        } else {
            filtered.nodes.clear();
        }
        filtered
    }

    /// After `DismissStarted`, reconcile the exiting route before restoring
    /// focus. For an already closed route, first reconcile the host without it.
    pub fn restore_focus(&self, tree: &mut UiTree) -> Result<(), UiError> {
        if let Some(key) = &self.previous_focus {
            tree.focus(key)?;
        }
        Ok(())
    }

    pub fn dismiss(&mut self) -> Vec<AppMaterialModalEvent> {
        if !self.route.mounted || !self.route.opening {
            return Vec::new();
        }
        let result = self.route.dismiss(self.reduce_motion);
        let mut events = vec![AppMaterialModalEvent::DismissStarted];
        if result == Some(DialogEvent::Dismissed) {
            events.push(AppMaterialModalEvent::Closed);
        }
        events
    }

    pub fn advance(&mut self, seconds: f64) -> Vec<AppMaterialModalEvent> {
        match self.route.advance(seconds, self.reduce_motion) {
            Some(DialogEvent::Opened) => vec![AppMaterialModalEvent::Opened],
            Some(DialogEvent::Dismissed) => vec![AppMaterialModalEvent::Closed],
            None => Vec::new(),
        }
    }

    /// A platform back action pops the route regardless of barrier settings.
    pub fn system_back(&mut self) -> Vec<AppMaterialModalEvent> {
        self.dismiss()
    }

    /// Trap input while opening or open, and route it to the host during exit.
    /// Reconcile the exiting route before dispatching input after dismissal.
    pub fn dispatch_input(
        &mut self,
        tree: &mut UiTree,
        base: &str,
        input: Input,
    ) -> Result<Vec<AppMaterialModalEvent>, UiError> {
        if !self.blocks_host_input() {
            return Ok(tree
                .input(input)
                .map(AppMaterialModalEvent::Command)
                .into_iter()
                .collect());
        }
        let mut snapshot = tree.snapshot(0);
        let Some(root) = dialog_root(&snapshot, base) else {
            return Ok(Vec::new());
        };
        let is_tab = matches!(
            &input,
            Input::Key {
                key: KeyInput::Tab,
                ..
            }
        );
        if !is_tab
            && !snapshot
                .nodes
                .iter()
                .any(|node| node.focused && descendant(&snapshot, node, root))
        {
            self.focus_initial(tree, base, None)?;
            snapshot = tree.snapshot(0);
        }
        let modal_focused = snapshot
            .nodes
            .iter()
            .any(|node| node.focused && descendant(&snapshot, node, root));
        let modal_pressed = snapshot
            .nodes
            .iter()
            .any(|node| node.pressed && descendant(&snapshot, node, root));
        let body_key = format!("{base}/dialog");
        let body_radii = if self.route.presentation == DialogPresentation::Mobile {
            let radius = self.route.mobile_radius as f32;
            Some(CornerRadii {
                top_left: radius,
                top_right: radius,
                bottom_right: radius,
                bottom_left: radius,
            })
        } else {
            None
        };
        match &input {
            Input::PointerButton {
                x,
                y,
                phase: Phase::Down,
            } if !contains_dialog(tree, &body_key, body_radii, *x, *y) => {
                self.barrier_pressed = true;
                return Ok(Vec::new());
            }
            Input::PointerButton {
                x,
                y,
                phase: Phase::Up,
            } if self.barrier_pressed => {
                self.barrier_pressed = false;
                return Ok(
                    if !contains_dialog(tree, &body_key, body_radii, *x, *y)
                        && self.route.barrier_dismissible
                    {
                        self.dismiss()
                    } else {
                        Vec::new()
                    },
                );
            }
            Input::PointerButton {
                x,
                y,
                phase: Phase::Down,
            } => {
                self.barrier_pressed = false;
                if !interactive_at(tree, &snapshot, root, *x, *y) {
                    return Ok(Vec::new());
                }
            }
            Input::PointerCancel => self.barrier_pressed = false,
            Input::Pointer { x, y }
                if !modal_pressed
                    && (!contains_dialog(tree, &body_key, body_radii, *x, *y)
                        || !interactive_at(tree, &snapshot, root, *x, *y)) =>
            {
                tree.input(Input::PointerLeft);
                return Ok(Vec::new());
            }
            _ => {}
        }
        if let Input::Key {
            key: KeyInput::Escape,
            ..
        } = &input
        {
            return Ok(if self.route.barrier_dismissible {
                self.dismiss()
            } else {
                Vec::new()
            });
        }
        if let Input::Key {
            key: KeyInput::Tab,
            shift,
            ..
        } = &input
        {
            let focusable: Vec<_> = snapshot
                .nodes
                .iter()
                .filter(|node| {
                    descendant(&snapshot, node, root) && !node.disabled && node.widget.interactive()
                })
                .collect();
            if !focusable.is_empty() {
                let current = focusable.iter().position(|node| node.focused);
                let index = match (current, *shift) {
                    (None, false) => 0,
                    (None, true) | (Some(0), true) => focusable.len() - 1,
                    (Some(index), true) => index - 1,
                    (Some(index), false) => (index + 1) % focusable.len(),
                };
                tree.focus(&focusable[index].key)?;
            }
            return Ok(Vec::new());
        }
        if !modal_focused
            && matches!(
                &input,
                Input::Key { .. } | Input::Text(_) | Input::Composition(_)
            )
        {
            return Ok(Vec::new());
        }
        if let Input::Scroll { x, y, delta } = &input {
            let scroll = snapshot.nodes.iter().rev().find(|node| {
                descendant(&snapshot, node, root)
                    && !node.disabled
                    && matches!(node.widget, Widget::Scroll)
                    && tree.node_contains(&node.key, *x, *y)
                    && if delta.is_sign_positive() {
                        node.scroll_dp < node.max_scroll_dp
                    } else {
                        node.scroll_dp > 0.0
                    }
            });
            if let Some(node) = scroll {
                tree.scroll_node(&node.key, *delta)?;
            }
            return Ok(Vec::new());
        }
        if let Some(command) = tree.input(input) {
            return Ok(vec![AppMaterialModalEvent::Command(command)]);
        }
        Ok(Vec::new())
    }
}

fn dialog_root(snapshot: &Snapshot, base: &str) -> Option<NodeId> {
    snapshot
        .nodes
        .iter()
        .find(|node| node.key == format!("{base}/dialog"))
        .map(|node| node.id)
}

fn descendant(snapshot: &Snapshot, node: &NodeSnapshot, root: NodeId) -> bool {
    let mut current = Some(node.id);
    while let Some(id) = current {
        if id == root {
            return true;
        }
        current = snapshot
            .nodes
            .iter()
            .find(|node| node.id == id)
            .and_then(|node| node.parent);
    }
    false
}

fn contains_dialog(tree: &UiTree, key: &str, radii: Option<CornerRadii>, x: f32, y: f32) -> bool {
    match radii {
        Some(radii) => tree.node_contains_rounded(key, radii, x, y),
        None => tree.node_contains(key, x, y),
    }
}

fn interactive_at(tree: &UiTree, snapshot: &Snapshot, root: NodeId, x: f32, y: f32) -> bool {
    snapshot.nodes.iter().rev().any(|node| {
        !node.disabled
            && node.widget.interactive()
            && descendant(snapshot, node, root)
            && tree.node_contains(&node.key, x, y)
    })
}

pub(super) fn positioned(rect: Rect) -> Layout {
    Layout {
        absolute: Some(AbsolutePosition {
            left: rect.x0 as f32,
            top: rect.y0 as f32,
        }),
        width: Some(rect.width().max(0.0) as f32),
        height: Some(rect.height().max(0.0) as f32),
        ..Layout::default()
    }
}

/// An action supplies its intended width, subject to the dialog's inner width.
/// An explicit view height takes precedence over the dialog's default action height.
#[derive(Clone, Debug)]
pub struct AppDialogAction {
    pub view: View,
    pub width: f32,
}

struct ActionBar {
    available: f64,
    default_height: f64,
    row_width: f64,
    height: f64,
    stacked: bool,
}

impl ActionBar {
    const ROW_GAP: f64 = 8.0;

    fn measure(body_width: f32, default_height: f64, actions: &[AppDialogAction]) -> Self {
        let mut bar = Self {
            available: (f64::from(body_width) - 2.0 * DIALOG_INSET).max(0.0),
            default_height,
            row_width: Self::ROW_GAP * actions.len().saturating_sub(1) as f64,
            height: 0.0,
            stacked: false,
        };
        let mut stacked_height = 0.0;
        for action in actions {
            let (width, height) = bar.action_size(action);
            bar.row_width += width;
            bar.height = bar.height.max(height);
            stacked_height += height;
        }
        if bar.row_width > bar.available {
            bar.stacked = true;
            bar.height = stacked_height;
        }
        bar
    }

    fn action_size(&self, action: &AppDialogAction) -> (f64, f64) {
        let width = f64::from(action.width).max(0.0).min(self.available);
        let height = action
            .view
            .layout
            .height
            .map_or(self.default_height, f64::from)
            .max(0.0);
        (width, height)
    }

    fn place(
        &self,
        bounds: Rect,
        actions: Vec<AppDialogAction>,
        rtl: bool,
    ) -> impl Iterator<Item = View> {
        let mut x = if rtl {
            bounds.x0 + self.row_width
        } else {
            bounds.x1 - self.row_width
        };
        let mut y = bounds.y0;
        actions.into_iter().map(move |action| {
            let (width, height) = self.action_size(&action);
            let (left, top) = if self.stacked {
                let left = if rtl { bounds.x0 } else { bounds.x1 - width };
                let top = y;
                y += height;
                (left, top)
            } else {
                let left = if rtl { x - width } else { x };
                x += if rtl {
                    -(width + Self::ROW_GAP)
                } else {
                    width + Self::ROW_GAP
                };
                (left, bounds.y0 + (self.height - height) / 2.0)
            };
            let mut view = action.view;
            view.layout.absolute = Some(AbsolutePosition {
                left: left as f32,
                top: top as f32,
            });
            view.layout.width = Some(width as f32);
            view.layout.height = Some(height as f32);
            view
        })
    }
}

impl AppMaterialDialog {
    /// Measure the desired body height after the route resolves the body width.
    /// Pass the original slot metrics to `view` when mounting the body.
    pub fn intrinsic_height(
        body_width: f32,
        metrics: DialogChildMetrics,
        actions: &[AppDialogAction],
    ) -> f64 {
        dialog_scroll_height(metrics)
            + ActionBar::measure(body_width, metrics.actions_height, actions).height
            + DIALOG_INSET
    }

    /// Compose caller-provided slots; UiTree owns the content scroll position.
    pub fn view(
        &self,
        base: &str,
        size: UiSize,
        metrics: DialogChildMetrics,
        icon: Option<View>,
        title: View,
        content: View,
        actions: Vec<AppDialogAction>,
    ) -> View {
        self.view_with_action_direction(base, size, metrics, icon, title, content, actions, false)
    }

    /// The default Material action bar is trailing-aligned in either text direction.
    pub fn view_with_action_direction(
        &self,
        base: &str,
        size: UiSize,
        mut metrics: DialogChildMetrics,
        icon: Option<View>,
        title: View,
        content: View,
        actions: Vec<AppDialogAction>,
        rtl: bool,
    ) -> View {
        let bounds = Rect::new(0.0, 0.0, f64::from(size.width), f64::from(size.height));
        let action_bar = ActionBar::measure(size.width, metrics.actions_height, &actions);
        metrics.actions_height = action_bar.height;
        let layout = self.layout(bounds, metrics);
        let mut items = Vec::new();
        if let Some(mut icon) = icon {
            icon.layout.height = metrics.icon_height.map(|height| height.max(0.0) as f32);
            items.push(icon);
        }
        let mut title = title;
        title.layout.height = Some(metrics.title_height.max(0.0) as f32);
        let mut content = content;
        content.layout.height = Some(metrics.content_height.max(0.0) as f32);
        items.extend([title, content]);
        let scroll = View::new(format!("{base}/content-scroll"), Widget::Scroll)
            .with_layout(Layout {
                padding: DIALOG_INSET as f32,
                gap: 16.0,
                ..positioned(layout.scroll_viewport)
            })
            .with_children(items);
        View::new(
            format!("{base}/dialog"),
            Widget::Dialog {
                title: self.semantic_title.clone(),
            },
        )
        .with_layout(Layout {
            width: Some(size.width),
            height: Some(size.height),
            ..Layout::default()
        })
        .with_children(std::iter::once(scroll).chain(action_bar.place(
            layout.actions,
            actions,
            rtl,
        )))
    }
}
