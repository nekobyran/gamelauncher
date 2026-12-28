use std::time::Duration;

use ui_render::{Color, Rect, Scene};

use crate::motion::{AppMotionController, AppMotionTokens};

/// Whether a host has actually verified that the window's rendering path can
/// show the native material. A successful DWM call alone is not verification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackdropPresentation {
    /// The renderer submits alpha to DWM. Independent of visual QA status.
    AlphaComposited,
    VerifiedVisible,
    OpaqueSurface,
    Unverified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackdropNativeAction {
    Configure { dark: bool },
    Release { dark: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackdropNativeRequest {
    pub id: u64,
    pub action: BackdropNativeAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackdropNativeReceipt {
    pub configured: bool,
    pub presentation: BackdropPresentation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackdropReplyMismatch;
impl std::fmt::Display for BackdropReplyMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("backdrop response does not match the pending request")
    }
}
impl std::error::Error for BackdropReplyMismatch {}

/// Host-driven state machine. `next_request` creates at most one in-flight
/// request; theme or enable changes during it are reconciled after the reply.
pub struct AppWindowsBackdropController {
    enabled: bool,
    dark: bool,
    reduced_motion: bool,
    available: bool,
    configured: bool,
    applied_dark: bool,
    invalidated: bool,
    native_active: bool,
    presentation: BackdropPresentation,
    reveal: AppMotionController,
    revealing: bool,
    pending: Option<BackdropNativeRequest>,
    pending_activity: Option<(bool, BackdropPresentation)>,
    next_id: u64,
    last_error: Option<String>,
}

impl AppWindowsBackdropController {
    pub const DURATION: Duration = AppMotionTokens::desktop_material().duration;

    pub fn new(enabled: bool, dark: bool, reduced_motion: bool) -> Self {
        Self {
            enabled,
            dark,
            reduced_motion,
            available: false,
            configured: false,
            applied_dark: false,
            invalidated: false,
            native_active: false,
            presentation: BackdropPresentation::Unverified,
            reveal: AppMotionController::new(
                AppMotionTokens::desktop_material(),
                0.0,
                reduced_motion,
            ),
            revealing: false,
            pending: None,
            pending_activity: None,
            next_id: 1,
            last_error: None,
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn available(&self) -> bool {
        self.available
    }
    pub fn configured(&self) -> bool {
        self.configured
    }
    pub fn native_active(&self) -> bool {
        self.native_active
    }
    pub fn presentation(&self) -> BackdropPresentation {
        self.presentation
    }
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }
    pub fn pending_request(&self) -> Option<BackdropNativeRequest> {
        self.pending
    }

    /// Zero while the material is inactive; follows Flutter's desktopMaterial curve.
    pub fn progress(&self) -> f64 {
        if self.native_active {
            self.reveal.channels().effects.value
        } else {
            0.0
        }
    }

    pub fn set_available(&mut self, available: bool) {
        if self.available != available {
            self.available = available;
            self.last_error = None;
            if !available {
                self.native_active = false;
                self.reset_reveal();
            }
            self.advance(Duration::ZERO);
        }
    }

    /// The compositor lost its brush. Keep the requested state, but never
    /// show transparent content until a new native receipt has arrived.
    pub fn invalidate_material(&mut self) {
        self.invalidated = true;
        self.last_error = None;
        self.native_active = false;
        self.reset_reveal();
        self.presentation = BackdropPresentation::Unverified;
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.last_error = None;
            self.advance(Duration::ZERO);
        }
    }

    pub fn set_dark(&mut self, dark: bool) {
        if self.dark != dark {
            self.dark = dark;
            self.last_error = None;
        }
    }

    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        self.advance(Duration::ZERO);
    }

    /// Explicitly retries after a platform rejection; there is no retry loop.
    pub fn retry(&mut self) {
        self.last_error = None;
    }

    /// The platform/renderer calls this when an established material actually
    /// becomes active or inactive; an inactive report immediately restores an
    /// opaque surface. Visibility cannot be inferred from DWM acceptance.
    pub fn report_activity(&mut self, active: bool, presentation: BackdropPresentation) {
        if self.pending.is_some() {
            self.pending_activity = Some((active, presentation));
            return;
        }
        if !self.configured {
            return;
        }
        self.presentation = presentation;
        self.native_active = self.available
            && self.configured
            && !self.invalidated
            && active
            && matches!(
                presentation,
                BackdropPresentation::AlphaComposited | BackdropPresentation::VerifiedVisible
            );
        if !self.native_active {
            self.reset_reveal();
        }
        self.advance(Duration::ZERO);
    }

    fn reset_reveal(&mut self) {
        self.revealing = false;
        self.reveal.jump_to(0.0);
    }

    pub fn needs_frame(&self) -> bool {
        self.pending.is_none()
            && self.native_active
            && self.reveal.is_animating()
            && (!self.enabled || self.applied_dark == self.dark)
    }

    pub fn advance(&mut self, elapsed: Duration) {
        if self.pending.is_some() {
            return;
        }
        let visible = self.enabled && self.available && self.native_active;
        if visible && self.applied_dark != self.dark {
            return;
        }
        self.reveal.set_reduce_motion(self.reduced_motion);
        if visible != self.revealing {
            self.revealing = visible;
            self.reveal.retarget(if visible { 1.0 } else { 0.0 });
        }
        self.reveal.advance(elapsed);
    }

    /// Call after a state change or frame. A release is emitted only after the
    /// reveal has faded to zero, and stale replies are rejected by ID.
    pub fn next_request(&mut self) -> Option<BackdropNativeRequest> {
        if self.pending.is_some() || self.last_error.is_some() {
            return None;
        }
        let wanted = self.enabled && self.available;
        let action =
            if wanted && (self.invalidated || !self.configured || self.applied_dark != self.dark) {
                self.invalidated = false;
                BackdropNativeAction::Configure { dark: self.dark }
            } else if !wanted
                && self.configured
                && !self.reveal.is_animating()
                && self.progress() == 0.0
            {
                BackdropNativeAction::Release { dark: self.dark }
            } else {
                return None;
            };
        let request = BackdropNativeRequest {
            id: self.next_id,
            action,
        };
        self.next_id += 1;
        self.pending = Some(request);
        Some(request)
    }

    pub fn respond(
        &mut self,
        id: u64,
        result: Result<BackdropNativeReceipt, String>,
    ) -> Result<(), BackdropReplyMismatch> {
        let Some(request) = self.pending.filter(|request| request.id == id) else {
            return Err(BackdropReplyMismatch);
        };
        self.pending = None;
        let activity = self.pending_activity.take();
        match result {
            Err(error) => {
                self.last_error = Some(error);
                // A tint change clears the old brush before applying the new
                // one. A failure cannot safely keep the old transparent frame.
                self.native_active = false;
                self.reset_reveal();
                self.presentation = BackdropPresentation::Unverified;
            }
            Ok(receipt) => match request.action {
                BackdropNativeAction::Configure { dark } if receipt.configured => {
                    self.configured = true;
                    self.applied_dark = dark;
                    let (active, presentation) = activity.unwrap_or((true, receipt.presentation));
                    self.presentation = presentation;
                    self.native_active = self.available
                        && !self.invalidated
                        && active
                        && matches!(
                            presentation,
                            BackdropPresentation::AlphaComposited
                                | BackdropPresentation::VerifiedVisible
                        );
                    if !self.native_active {
                        self.reset_reveal();
                    }
                }
                BackdropNativeAction::Release { .. } if !receipt.configured => {
                    self.configured = false;
                    self.native_active = false;
                    self.presentation = receipt.presentation;
                    self.reset_reveal();
                }
                _ => {
                    self.last_error =
                        Some("native backdrop response did not match the request".into())
                }
            },
        }
        self.advance(Duration::ZERO);
        Ok(())
    }
}

/// Resolves fills only for the window root, main page underlay and navigation.
/// Cards, menus and dialogs must keep their own opaque Material surfaces.
#[derive(Clone, Copy, Debug)]
pub struct AppAcrylicMaterial {
    pub visible: bool,
    pub progress: f64,
}

impl AppAcrylicMaterial {
    pub fn from_controller(controller: &AppWindowsBackdropController) -> Self {
        Self {
            visible: controller.native_active(),
            progress: controller.progress(),
        }
    }

    pub fn layer_fill(self, opaque: Color, acrylic: Color) -> Color {
        let visibility = if self.visible {
            self.progress.clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        if visibility == 0.0 {
            return opaque;
        }
        if visibility == 1.0 {
            return acrylic;
        }
        if acrylic.alpha() == 0.0 {
            return opaque.with_alpha(opaque.alpha() * (1.0 - visibility));
        }
        // Color.lerp on a tinted surface preserves fractional channels
        // until compositing. Color::lerp rounds each channel to a byte.
        let a = opaque.to_rgba8();
        let b = acrylic.to_rgba8();
        let t = self.progress.clamp(0., 1.);
        let channel = |i: usize| ((f64::from(a[i]) * (1. - t) + f64::from(b[i]) * t) / 255.) as f32;
        Color::from_srgba([
            channel(0),
            channel(1),
            channel(2),
            (f64::from(opaque.alpha()) * (1. - t) + f64::from(acrylic.alpha()) * t) as f32,
        ])
    }

    /// Create the inherited fill policy without changing the window's own
    /// transition. The desktop shell supplies its own root surface.
    pub fn scope(self, window_fill_provided: bool) -> AppAcrylicScope {
        AppAcrylicScope {
            material: Some(self),
            window_fill_provided,
        }
    }

    pub fn window_fill(self, opaque: Color) -> Color {
        self.layer_fill(opaque, Color::rgba(0, 0, 0, 0))
    }

    /// Use this for nested page underlays when the host paints the root.
    pub fn page_fill(self, opaque: Color) -> Color {
        self.scope(true).layer_fill(opaque)
    }

    pub fn navigation_fill(self, surface: Color) -> Color {
        let visibility = if self.visible {
            self.progress.clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        // Flutter Color.lerp keeps floating-point alpha until compositing.
        surface.with_alpha(1.0 + (surface.alpha() - 1.0) * visibility)
    }
}

/// A missing inherited scope is different from a mounted but inactive
/// one. Navigation outside a window keeps the caller's original alpha.
#[derive(Clone, Copy, Debug, Default)]
pub struct AppAcrylicScope {
    material: Option<AppAcrylicMaterial>,
    window_fill_provided: bool,
}

impl AppAcrylicScope {
    pub fn is_visible(self) -> bool {
        self.material.is_some_and(|m| m.visible)
    }

    pub fn layer_fill(self, opaque: Color) -> Color {
        match self.material {
            Some(m) if m.visible && self.window_fill_provided => Color::rgba(0, 0, 0, 0),
            Some(m) => m.window_fill(opaque),
            None => opaque,
        }
    }

    pub fn window_fill(self, opaque: Color) -> Color {
        self.layer_fill(opaque)
    }

    pub fn navigation_fill(self, surface: Color) -> Color {
        self.material
            .map_or(surface, |m| m.navigation_fill(surface))
    }

    /// Explicit surfaces, including tinted controls, participate even when
    /// the host already painted the root fill.
    pub fn surface_fill(self, surface: AppAcrylicSurface) -> Color {
        self.material.map_or(surface.opaque, |m| surface.fill(m))
    }
}

/// Shared window surface. Content is painted independently of the reveal.
#[derive(Clone, Copy, Debug)]
pub struct AppAcrylicSurface {
    pub opaque: Color,
    pub acrylic: Color,
}

impl AppAcrylicSurface {
    pub fn new(opaque: Color) -> Self {
        Self {
            opaque,
            acrylic: Color::rgba(0, 0, 0, 0),
        }
    }

    pub fn fill(self, material: AppAcrylicMaterial) -> Color {
        material.layer_fill(self.opaque, self.acrylic)
    }

    pub fn paint(self, scene: &mut Scene, bounds: Rect, material: AppAcrylicMaterial) {
        let fill = self.fill(material);
        if fill.alpha() > 0.0 {
            scene.fill_rect(bounds, 0.0, fill);
        }
    }
}

#[test]
fn expressive_backdrop_releases_only_after_fade_out() {
    let mut controller = AppWindowsBackdropController::new(true, false, false);
    controller.set_available(true);
    let configure = controller.next_request().unwrap();
    assert_eq!(controller.progress(), 0.0);
    controller
        .respond(
            configure.id,
            Ok(BackdropNativeReceipt {
                configured: true,
                presentation: BackdropPresentation::AlphaComposited,
            }),
        )
        .unwrap();
    controller.advance(Duration::from_millis(40));
    let initial = controller.progress();
    assert!((initial - (1.0 - 2.6 * (-1.6_f64).exp())).abs() < 1e-8);
    controller.set_enabled(false);
    assert_eq!(controller.progress(), initial);
    controller.advance(Duration::from_millis(4));
    assert!(controller.progress() > initial);
    assert!(controller.next_request().is_none());
    controller.advance(Duration::from_millis(500));
    assert_eq!(controller.progress(), 0.0);
    assert!(matches!(
        controller.next_request().unwrap().action,
        BackdropNativeAction::Release { .. }
    ));
}
