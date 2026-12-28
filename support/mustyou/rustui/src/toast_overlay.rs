//! Shared Toast overlay, independent of the platform window and clipboard.
//!
//! The host paints it over the application scene, forwards input in viewport
//! coordinates, and handles copy requests and custom actions on the platform.

use std::{cell::RefCell, collections::VecDeque, rc::Rc, time::Duration};

#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

use ui_core::{ColorRole, Input};
use ui_flutterdesign::controls::{
    AppToastController, AppToastHost, AppToastScope, BackdropStatus, ToastColors, ViewportInsets,
};
use ui_material3::Theme;
use ui_render::{CpuRenderer, Rect, Scene};

mod detail;
mod input;

const TOAST_BIT: u64 = 1 << 47;

/// The roles exposed by the Toast overlay to platform accessibility adapters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastOverlayRole {
    Dialog,
    Button,
    Text,
}

/// A platform-independent accessibility node in viewport coordinates.
#[derive(Clone, Debug)]
pub struct ToastOverlayNode {
    pub id: u64,
    pub parent: Option<u64>,
    pub role: ToastOverlayRole,
    pub name: String,
    pub bounds: Rect,
    pub disabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastOverlayAction {
    Focus,
    Click,
}

/// A user-requested operation for the host clipboard adapter.
pub struct ToastCopyRequest {
    pub text: String,
    pub notify_on_success: bool,
}

/// The retained state of a root Toast host and its optional modal detail.
pub struct ToastOverlay {
    toasts: AppToastScope,
    toast_host: AppToastHost,
    toast_semantics: Vec<(u64, String, Rect)>,
    toast_pointer: Option<input::ToastPointer>,
    toast_detail: Option<detail::ToastDetail>,
    toast_copy_requests: VecDeque<ToastCopyRequest>,
    toast_custom_actions: VecDeque<u64>,
    toast_focused: Option<u64>,
    viewport: Rect,
    desktop_layout: bool,
}

impl ToastOverlay {
    pub fn new(desktop_layout: bool) -> Self {
        Self {
            toasts: AppToastScope::new(Rc::new(RefCell::new(AppToastController::new()))),
            toast_host: AppToastHost::new().with_desktop_layout(desktop_layout),
            toast_semantics: Vec::new(),
            toast_pointer: None,
            toast_detail: None,
            toast_copy_requests: VecDeque::new(),
            toast_custom_actions: VecDeque::new(),
            toast_focused: None,
            viewport: Rect::new(0.0, 0.0, 0.0, 0.0),
            desktop_layout,
        }
    }

    pub fn scope(&self) -> AppToastScope {
        self.toasts.clone()
    }

    pub fn set_desktop_layout(&mut self, desktop_layout: bool) {
        if self.desktop_layout != desktop_layout {
            self.desktop_layout = desktop_layout;
            self.toast_host =
                std::mem::take(&mut self.toast_host).with_desktop_layout(desktop_layout);
        }
    }

    /// Release focus from an ordinary Toast when another host control gains it.
    pub fn clear_focus(&mut self) {
        self.toast_focused = None;
    }

    pub fn is_modal(&self) -> bool {
        self.toast_detail.is_some()
    }

    pub fn captures_pointer(&self) -> bool {
        self.is_modal() || self.toast_pointer.is_some()
    }

    /// True while another frame is needed for lifetime, animation or long press.
    pub fn is_active(&self) -> bool {
        !self.toasts.controller().borrow().items().is_empty()
            || self
                .toast_detail
                .as_ref()
                .is_some_and(detail::ToastDetail::is_animating)
    }

    pub fn take_copy_request(&mut self) -> Option<ToastCopyRequest> {
        self.toast_copy_requests.pop_front()
    }

    pub fn finish_copy_request(&mut self) {
        self.finish_toast_copy_request();
    }

    pub fn take_custom_action(&mut self) -> Option<u64> {
        self.toast_custom_actions.pop_front()
    }

    pub fn resume_custom_action(&mut self, id: u64) {
        self.toast_host.resume(id);
    }

    pub fn backdrop_status(&self) -> Option<BackdropStatus> {
        self.toast_detail
            .as_ref()
            .map(detail::ToastDetail::backdrop_status)
    }

    pub fn input(
        &mut self,
        input: &Input,
        touch: bool,
        theme: &Theme,
        text: &mut CpuRenderer,
    ) -> bool {
        self.toast_detail_input(input, touch, theme) || self.toast_input(input, theme, text)
    }

    pub fn semantic_nodes(&self) -> Vec<ToastOverlayNode> {
        let mut nodes = self
            .toast_semantics
            .iter()
            .map(|(id, name, bounds)| ToastOverlayNode {
                id: TOAST_BIT | *id,
                parent: None,
                role: ToastOverlayRole::Button,
                name: name.clone(),
                bounds: *bounds,
                disabled: self.is_modal(),
            })
            .collect::<Vec<_>>();
        if let Some(detail) = &self.toast_detail {
            detail.append_semantics(&mut nodes);
        }
        nodes
    }

    pub fn focus_id(&self) -> Option<u64> {
        self.toast_detail
            .as_ref()
            .map(detail::ToastDetail::focus_id)
            .or_else(|| {
                self.toast_focused
                    .filter(|id| self.toast_semantics.iter().any(|(item, _, _)| item == id))
                    .map(|id| TOAST_BIT | id)
            })
    }

    pub fn semantic_action(
        &mut self,
        id: u64,
        action: ToastOverlayAction,
        theme: &Theme,
        text: &mut CpuRenderer,
    ) -> bool {
        if self.is_modal() {
            return self.toast_detail_semantic_action(id, action, theme);
        }
        let Some((item, _, bounds)) = self
            .toast_semantics
            .iter()
            .find(|(item, _, _)| TOAST_BIT | *item == id)
        else {
            return false;
        };
        let (item, bounds) = (*item, *bounds);
        self.toast_focused = Some(item);
        if action == ToastOverlayAction::Click {
            self.open_toast_detail(item, bounds, theme, text);
        }
        true
    }

    pub fn paint(
        &mut self,
        scene: &mut Scene,
        viewport: Rect,
        theme: &Theme,
        text: &mut CpuRenderer,
        elapsed: Duration,
    ) {
        self.paint_toasts(scene, viewport, theme, text, elapsed);
        self.paint_detail(scene, viewport, theme, text, elapsed);
    }

    pub fn paint_toasts(
        &mut self,
        scene: &mut Scene,
        viewport: Rect,
        theme: &Theme,
        text: &mut CpuRenderer,
        elapsed: Duration,
    ) {
        self.update_toasts(Some(scene), viewport, theme, text, elapsed);
    }

    /// DOM needs the same deadlines, hit boxes and focus as the canvas host.
    pub(crate) fn layout_only(
        &mut self,
        viewport: Rect,
        theme: &Theme,
        text: &mut CpuRenderer,
        elapsed: Duration,
    ) {
        self.update_toasts(None, viewport, theme, text, elapsed);
        self.update_detail(None, viewport, theme, text, elapsed);
    }

    fn update_toasts(
        &mut self,
        mut scene: Option<&mut Scene>,
        viewport: Rect,
        theme: &Theme,
        text: &mut CpuRenderer,
        elapsed: Duration,
    ) {
        self.viewport = viewport;
        let controller = self.toasts.controller();
        self.toast_host.advance(
            &mut controller.borrow_mut(),
            elapsed.as_secs_f64(),
            theme.config.reduce_motion,
        );
        self.toast_semantics.clear();
        let controller = controller.borrow();
        if controller.items().is_empty() {
            return;
        }
        let text_scale = theme.text_dp(14.0) / 14.0;
        self.toast_host.measure_extents_styled(
            &controller,
            viewport,
            text_scale,
            &mut |content, style| {
                let metrics = text.measure_styled_text(content, style);
                ui_render::Size::new(f64::from(metrics.width), f64::from(metrics.height.ceil()))
            },
        );
        let layouts = self
            .toast_host
            .layout(&controller, viewport, ViewportInsets::default());
        let colors = toast_colors(theme);
        for layout in layouts {
            if let Some(item) = controller.items().iter().find(|item| item.id == layout.id) {
                if self.toast_host.is_interactive(item.id)
                    && !self
                        .toast_detail
                        .as_ref()
                        .is_some_and(|detail| detail.id() == item.id)
                {
                    self.toast_semantics.push((
                        item.id,
                        format!("{}：{}", item.title, item.message),
                        layout.rect.intersect(layout.clip),
                    ));
                }
            }
            let Some(scene) = scene.as_deref_mut() else {
                continue;
            };
            let mut measure = |content: &str, style| {
                let metrics = text.measure_styled_text(content, style);
                ui_render::Size::new(f64::from(metrics.width), f64::from(metrics.height.ceil()))
            };
            self.toast_host.paint_styled(
                scene,
                &controller,
                layout,
                colors,
                false,
                text_scale,
                &mut measure,
                &mut ui_flutterdesign::controls::paint_toast_icon,
            );
        }
    }
}

fn toast_colors(theme: &Theme) -> ToastColors {
    ToastColors {
        inverse_surface: theme.from_scheme(|scheme| scheme.inverse_surface),
        on_inverse_surface: theme.from_scheme(|scheme| scheme.inverse_on_surface),
        inverse_primary: theme.from_scheme(|scheme| scheme.inverse_primary),
        shadow: theme.color(ColorRole::Shadow),
    }
}
