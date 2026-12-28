//! Live standard master/detail composition for the active FlutterDesign source.
//! Layout geometry comes from `AppAdaptiveMasterDetailLayout`; the route owns
//! the detail motion, and the shared split handle owns direct pane
//! resizing while one keyed detail subtree stays mounted.

use super::{
    AppAdaptiveMasterDetailLayout, AppMasterDetailContentViewport, AppMasterDetailGeometry,
    AppSplitRatioHandleColors, AppVerticalSplitRatioHandle, GridRect, SplitHandleKey,
};
use crate::motion::{
    APP_INDEPENDENT_POP, APP_INDEPENDENT_PUSH, APP_INDEPENDENT_REFERENCE_POP,
    APP_INDEPENDENT_REFERENCE_PUSH, AppMotionCurve, AppMotionSpec, AppMotionSpeed, AppMotionTokens,
    PageTransitionFrame, independent_page_transition_mode, master_detail_route_transition_mode,
};
use std::time::Duration;
use ui_core::{AbsolutePosition, ColorRole, Command, CornerRadii, Layout, Size, View, Widget};

/// Default programmatic master-width transition duration.
pub const APP_MASTER_DETAIL_WIDTH_DURATION: Duration = AppMotionTokens::DEFAULT_SPATIAL_DURATION;
/// Legacy reference profile width transition.
const REFERENCE_MASTER_WIDTH_DURATION: Duration = Duration::from_millis(180);
const MASTER_WIDTH_CURVE: AppMotionCurve = AppMotionCurve::Cubic(0.215, 0.61, 0.355, 1.0);
const REFERENCE_MASTER_WIDTH_SPEC: AppMotionSpec =
    AppMotionSpec::new(REFERENCE_MASTER_WIDTH_DURATION, MASTER_WIDTH_CURVE);
impl Default for AppSplitRatioHandleColors {
    fn default() -> Self {
        Self {
            outline_variant: [0xca, 0xc4, 0xd0, 0xff],
            primary: [0x67, 0x50, 0xa4, 0xff],
            on_surface_variant: [0x49, 0x45, 0x4f, 0xff],
            on_primary: [0xff, 0xff, 0xff, 0xff],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppMasterDetailViewport {
    pub window_width: f64,
    pub size: Size,
    pub desktop: bool,
    pub rtl: bool,
    pub device_pixel_ratio: f64,
    /// Global horizontal origin of this host, used for the source pane edge.
    pub global_left: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppMasterDetailSurface {
    pub role: ColorRole,
    pub rgba: Option<[u8; 4]>,
}
impl AppMasterDetailSurface {
    pub const fn role(role: ColorRole) -> Self {
        Self { role, rgba: None }
    }
    pub const fn rgba(rgba: [u8; 4]) -> Self {
        Self {
            role: ColorRole::Surface,
            rgba: Some(rgba),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppMasterDetailSurfaces {
    pub master: AppMasterDetailSurface,
    pub pane: AppMasterDetailSurface,
    pub route: AppMasterDetailSurface,
    /// Use `None` when the live window material must remain visible.
    pub scaffold: Option<AppMasterDetailSurface>,
}
impl Default for AppMasterDetailSurfaces {
    fn default() -> Self {
        Self {
            master: AppMasterDetailSurface::role(ColorRole::Surface),
            pane: AppMasterDetailSurface::role(ColorRole::SurfaceContainerLow),
            route: AppMasterDetailSurface::role(ColorRole::Surface),
            scaffold: Some(AppMasterDetailSurface::role(ColorRole::Surface)),
        }
    }
}

/// Animation of the compact detail route. A pane origin is used on resize;
/// ordinary back navigation uses the source's 16% viewport translation.
#[derive(Clone, Debug)]
pub struct AppMasterDetailPageRoute {
    progress: f64,
    from: f64,
    target: f64,
    elapsed: Duration,
    duration: Duration,
    entry_origin_left: Option<f64>,
    collapse_origin_left: Option<f64>,
    animating: bool,
    reverse: bool,
    reduce_motion: bool,
    reference_motion: bool,
    curve_reverse: bool,
    spring: crate::motion::AppRouteMotion,
    pop_foreground: Option<Box<crate::motion::AppRouteMotion>>,
    foreground_correction: PageTransitionFrame,
    background_correction: PageTransitionFrame,
}
impl AppMasterDetailPageRoute {
    pub(crate) const REFERENCE_DEFAULT: bool = false;

    pub fn new(entry_origin_left: Option<f64>, reduce_motion: bool) -> Self {
        Self::new_with_reference(entry_origin_left, reduce_motion, Self::REFERENCE_DEFAULT)
    }
    pub fn new_with_reference(
        entry_origin_left: Option<f64>,
        reduce_motion: bool,
        reference_motion: bool,
    ) -> Self {
        Self {
            progress: if reduce_motion { 1.0 } else { 0.0 },
            from: 0.0,
            target: 1.0,
            elapsed: Duration::ZERO,
            duration: if reference_motion {
                APP_INDEPENDENT_REFERENCE_PUSH
            } else {
                APP_INDEPENDENT_PUSH
            },
            entry_origin_left,
            collapse_origin_left: None,
            animating: !reduce_motion,
            reverse: false,
            reduce_motion,
            reference_motion,
            curve_reverse: false,
            spring: crate::motion::AppRouteMotion::new(0.0, 1.0),
            pop_foreground: None,
            foreground_correction: PageTransitionFrame {
                offset_x: 0.0,
                opacity: 0.0,
            },
            background_correction: PageTransitionFrame {
                offset_x: 0.0,
                opacity: 0.0,
            },
        }
    }
    pub fn progress(&self) -> f64 {
        self.progress
    }
    pub fn is_animating(&self) -> bool {
        self.animating
    }
    pub fn is_reverse(&self) -> bool {
        self.reverse
    }
    pub fn is_collapsing(&self) -> bool {
        self.collapse_origin_left.is_some()
    }
    fn retarget(
        &mut self,
        target: f64,
        collapse_origin_left: Option<f64>,
        width: f64,
        dpr: f64,
        previous: Option<(PageTransitionFrame, PageTransitionFrame)>,
    ) {
        let (foreground, background) =
            previous.unwrap_or_else(|| (self.frame(width, dpr), self.background_frame(width, dpr)));
        let reversing = target < self.progress;
        // On ordinary pop the pane-origin ValueListenableBuilder is removed.
        // Its replacement starts at the reverse endpoint and samples the
        // remaining route clock. The background keeps its existing velocity.
        self.pop_foreground = (!self.reference_motion
            && !self.reduce_motion
            && target == 0.0
            && self.entry_origin_left.is_some()
            && collapse_origin_left.is_none()
            && self.animating)
            .then(|| {
                let mut motion = crate::motion::AppRouteMotion::new(1.0, 0.0);
                motion.advance(APP_INDEPENDENT_POP.mul_f64(1.0 - self.progress));
                Box::new(motion)
            });
        if !self.reference_motion {
            if self.animating {
                self.spring.retarget(target);
            } else {
                self.spring = crate::motion::AppRouteMotion::new(self.progress, target);
            }
        }
        self.curve_reverse = reversing;
        self.from = self.progress;
        self.target = target;
        self.elapsed = Duration::ZERO;
        self.reverse = target == 0.0;
        self.collapse_origin_left = collapse_origin_left;
        let duration = if self.reference_motion && self.reverse {
            APP_INDEPENDENT_REFERENCE_POP
        } else if self.reference_motion {
            APP_INDEPENDENT_REFERENCE_PUSH
        } else if self.reverse {
            APP_INDEPENDENT_POP
        } else {
            APP_INDEPENDENT_PUSH
        };
        self.duration = if self.reference_motion {
            duration.mul_f64((target - self.progress).abs())
        } else {
            duration
        };
        self.animating = !self.reduce_motion
            && if self.reference_motion {
                !self.duration.is_zero()
            } else {
                self.spring.is_animating()
            };
        if !self.animating {
            self.progress = target;
            self.foreground_correction = PageTransitionFrame {
                offset_x: 0.0,
                opacity: 0.0,
            };
            self.background_correction = PageTransitionFrame {
                offset_x: 0.0,
                opacity: 0.0,
            };
        } else if reversing || !self.reference_motion {
            // Spring position is normalized. Resizing changes its travel
            // immediately without an extra pixel-space correction.
            // CurvedAnimation switches to the flipped reverse curve at the
            // current parent value. Flutter applies that jump immediately on
            // breakpoint collapse and back navigation instead of preserving
            // the forward travel through a correction.
            self.foreground_correction = PageTransitionFrame {
                offset_x: 0.0,
                opacity: 0.0,
            };
            self.background_correction = PageTransitionFrame {
                offset_x: 0.0,
                opacity: 0.0,
            };
        } else {
            let next = self.base_frame(width, dpr);
            let next_background = self.base_background_frame(width, dpr);
            self.foreground_correction = PageTransitionFrame {
                offset_x: foreground.offset_x - next.offset_x,
                opacity: foreground.opacity - next.opacity,
            };
            self.background_correction = PageTransitionFrame {
                offset_x: background.offset_x - next_background.offset_x,
                opacity: background.opacity - next_background.opacity,
            };
        }
    }
    fn base_frame(&self, width: f64, dpr: f64) -> PageTransitionFrame {
        let origin = if self.reverse {
            self.collapse_origin_left
        } else {
            self.entry_origin_left
        };
        if !self.reference_motion && self.animating {
            let motion = self.pop_foreground.as_deref().unwrap_or(&self.spring);
            return motion.frame(
                origin.unwrap_or(width * crate::motion::INDEPENDENT_PAGE_TRAVEL_FRACTION),
                false,
            );
        }
        master_detail_route_transition_mode(
            self.progress,
            width,
            dpr,
            origin,
            self.curve_reverse,
            self.reduce_motion,
            self.reference_motion,
        )
    }
    fn base_background_frame(&self, width: f64, dpr: f64) -> PageTransitionFrame {
        if !self.reference_motion && self.animating {
            return self.spring.frame(
                width * crate::motion::INDEPENDENT_PAGE_TRAVEL_FRACTION,
                true,
            );
        }
        independent_page_transition_mode(
            self.progress,
            width,
            dpr,
            self.reverse,
            true,
            self.reduce_motion,
            self.reference_motion,
            self.curve_reverse,
        )
    }
    fn corrected(
        &self,
        frame: PageTransitionFrame,
        correction: PageTransitionFrame,
    ) -> PageTransitionFrame {
        let remaining = if self.animating && !self.duration.is_zero() {
            (1.0 - self.elapsed.as_secs_f64() / self.duration.as_secs_f64()).clamp(0.0, 1.0)
        } else {
            0.0
        };
        PageTransitionFrame {
            offset_x: frame.offset_x + correction.offset_x * remaining,
            opacity: (frame.opacity + correction.opacity * remaining).clamp(0.0, 1.0),
        }
    }
    fn frame(&self, width: f64, dpr: f64) -> PageTransitionFrame {
        self.corrected(self.base_frame(width, dpr), self.foreground_correction)
    }
    fn background_frame(&self, width: f64, dpr: f64) -> PageTransitionFrame {
        self.corrected(
            self.base_background_frame(width, dpr),
            self.background_correction,
        )
    }
    pub fn advance(&mut self, elapsed: Duration) {
        if !self.animating {
            return;
        }
        if !self.reference_motion {
            self.spring.advance(elapsed);
            if let Some(motion) = &mut self.pop_foreground {
                motion.advance(elapsed);
            }
        }
        self.elapsed = self.elapsed.saturating_add(elapsed);
        let finished = if self.reference_motion {
            self.elapsed > self.duration
        } else {
            !self.spring.is_animating()
        };
        if finished {
            self.progress = self.target;
            self.animating = false;
        } else {
            let t = self.elapsed.as_secs_f64() / self.duration.as_secs_f64();
            self.progress = self.from + (self.target - self.from) * t.clamp(0.0, 1.0);
        }
    }
    fn dismissed(&self) -> bool {
        self.reverse && !self.animating && self.progress == 0.0
    }
}

/// A sampled foreground layer. The route owns direction, continuity
/// corrections, the pane origin and the optional historical reference profile.
#[derive(Clone, Copy, Debug)]
pub struct AppMasterDetailRouteTransition {
    pub frame: PageTransitionFrame,
    pub leaving: bool,
}

impl AppMasterDetailRouteTransition {
    pub fn new(route: &AppMasterDetailPageRoute, width: f64, dpr: f64) -> Self {
        Self {
            frame: route.frame(width, dpr),
            leaving: route.is_reverse() && !route.is_collapsing(),
        }
    }

    pub fn view(&self, key: &str, child: View) -> View {
        let layer = self.apply(View::group(key, [child]));
        if self.leaving {
            layer.with_input_excluded()
        } else {
            layer
        }
    }

    fn apply(&self, shell: View) -> View {
        let opacity = layer_opacity(self.frame.opacity);
        let mut layer = shell
            .with_translation(self.frame.offset_x as f32, 0.0)
            .with_opacity(opacity);
        if self.leaving || opacity == 0.0 {
            layer = layer.with_semantics_excluded();
        }
        layer
    }
}

/// Stateful route-style master/detail host. Call `update_viewport` after a
/// resize and reconcile the same detail keys with `view` on every frame.
///
/// `layout.resizable` enables the shared split handle in the wide layout.
/// Pointer input should call `begin_resize`, `resize_by`, `end_resize`; the
/// mounted Slider command can be passed to `handle_resize_command`.
pub struct AppAdaptiveMasterDetailController {
    pub layout: AppAdaptiveMasterDetailLayout,
    /// The host resolves theme colors because controller construction has no
    /// Theme context. These fall back to the Material light baseline palette.
    pub split_handle_colors: AppSplitRatioHandleColors,
    viewport: AppMasterDetailViewport,
    preview: String,
    explicit: Option<String>,
    route: Option<AppMasterDetailPageRoute>,
    reduce_motion: bool,
    reference_motion: bool,
    master_width_velocity: f64,
    master_width_from: f64,
    master_width_target: f64,
    master_width: f64,
    master_width_elapsed: Duration,
    master_width_moving: bool,
    master_width_spec: AppMotionSpec,
    resize_handle: Option<AppVerticalSplitRatioHandle>,
    master_viewport: AppMasterDetailContentViewport,
    detail_viewport: AppMasterDetailContentViewport,
}
impl AppAdaptiveMasterDetailController {
    pub fn new(
        layout: AppAdaptiveMasterDetailLayout,
        viewport: AppMasterDetailViewport,
        preview: impl Into<String>,
        reduce_motion: bool,
    ) -> Self {
        let geometry = layout.resolve(
            viewport.window_width,
            f64::from(viewport.size.width),
            f64::from(viewport.size.height),
            viewport.desktop,
            viewport.rtl,
        );
        let master_width = geometry.master.width;
        Self {
            layout,
            split_handle_colors: AppSplitRatioHandleColors::default(),
            viewport,
            preview: preview.into(),
            explicit: None,
            route: None,
            reduce_motion,
            reference_motion: AppMasterDetailPageRoute::REFERENCE_DEFAULT,
            master_width_velocity: 0.0,
            master_width_from: master_width,
            master_width_target: master_width,
            master_width,
            master_width_elapsed: Duration::ZERO,
            master_width_moving: false,
            master_width_spec: AppMotionTokens::spatial_for(AppMotionSpeed::Standard),
            resize_handle: None,
            master_viewport: AppMasterDetailContentViewport::new(
                layout.master_content_min_width.unwrap_or(0.0),
            ),
            detail_viewport: AppMasterDetailContentViewport::new(
                layout.detail_content_min_width.unwrap_or(0.0),
            ),
        }
    }

    pub fn with_split_handle_colors(mut self, colors: AppSplitRatioHandleColors) -> Self {
        self.split_handle_colors = colors;
        self
    }
    /// Switch profiles only while no detail route transition is active.
    pub fn set_reference_motion(&mut self, reference: bool) -> bool {
        if self
            .route
            .as_ref()
            .is_some_and(AppMasterDetailPageRoute::is_animating)
        {
            return false;
        }
        self.reference_motion = reference;
        if let Some(route) = self.route.as_mut() {
            route.reference_motion = reference;
        }
        true
    }
    pub fn is_wide(&self) -> bool {
        self.viewport.window_width
            >= AppAdaptiveMasterDetailLayout::breakpoint(self.viewport.desktop)
    }
    pub fn explicit_selection(&self) -> Option<&str> {
        self.explicit.as_deref()
    }
    pub fn visible_selection(&self) -> &str {
        self.explicit.as_deref().unwrap_or(&self.preview)
    }
    pub fn route(&self) -> Option<&AppMasterDetailPageRoute> {
        self.route.as_ref()
    }
    /// The currently visible geometry, including master-width animation.
    pub fn geometry(&self) -> AppMasterDetailGeometry {
        self.frame_geometry()
    }
    /// The stable geometry requested by the controlled layout inputs.
    pub fn target_geometry(&self) -> AppMasterDetailGeometry {
        self.layout.resolve(
            self.viewport.window_width,
            f64::from(self.viewport.size.width),
            f64::from(self.viewport.size.height),
            self.viewport.desktop,
            self.viewport.rtl,
        )
    }
    pub fn master_width(&self) -> f64 {
        self.master_width
    }
    pub fn is_resizable(&self) -> bool {
        self.is_wide() && self.layout.resizable
    }
    pub fn is_animating(&self) -> bool {
        self.master_width_moving
            || self
                .resize_handle
                .as_ref()
                .is_some_and(|handle| handle.is_animating())
            || self
                .route
                .as_ref()
                .is_some_and(|route| route.is_animating())
    }
    /// Replace controlled layout inputs after construction. Call this after
    /// mutating `layout` directly so width motion and pane constraints resync.
    pub fn update_layout(&mut self, layout: AppAdaptiveMasterDetailLayout) {
        let was_wide = self.is_wide();
        self.layout = layout;
        let target = self.target_master_width();
        if !was_wide || !self.is_wide() || self.layout.resizable {
            self.jump_master_width(target);
        } else {
            self.retarget_master_width(target);
        }
        self.sync_pane_viewports();
        self.sync_resize_handle();
    }
    /// Set a controlled master width. Direct dragging bypasses implicit motion;
    /// programmatic width changes use the shared Standard spatial spring, while
    /// reference motion keeps the source's 180 ms ease-out curve.
    pub fn set_master_width(&mut self, width: f64, animate: bool) -> f64 {
        self.layout.master_width = Some(width.max(0.0));
        let target = self.target_master_width();
        self.layout.master_width = Some(target);
        if animate && self.is_wide() && !self.layout.resizable {
            self.retarget_master_width(target);
        } else {
            self.jump_master_width(target);
        }
        self.sync_pane_viewports();
        self.sync_resize_handle();
        self.master_width
    }
    pub fn master_scroll_offset(&self) -> f64 {
        self.master_viewport.scroll_offset()
    }
    pub fn detail_scroll_offset(&self) -> f64 {
        self.detail_viewport.scroll_offset()
    }
    pub fn scroll_master_to(&mut self, offset: f64) {
        self.sync_pane_viewports();
        self.master_viewport.scroll_to(offset);
    }
    pub fn scroll_detail_to(&mut self, offset: f64) {
        self.sync_pane_viewports();
        self.detail_viewport.scroll_to(offset);
    }
    pub fn scroll_master_by(&mut self, delta: f64) -> f64 {
        self.sync_pane_viewports();
        self.master_viewport.scroll_by(delta);
        self.master_viewport.scroll_offset()
    }
    pub fn scroll_detail_by(&mut self, delta: f64) -> f64 {
        self.sync_pane_viewports();
        self.detail_viewport.scroll_by(delta);
        self.detail_viewport.scroll_offset()
    }
    pub fn pan_master_by(&mut self, delta_x: f64) -> f64 {
        self.sync_pane_viewports();
        self.master_viewport.pan_by(delta_x, self.viewport.rtl);
        self.master_viewport.scroll_offset()
    }
    pub fn pan_detail_by(&mut self, delta_x: f64) -> f64 {
        self.sync_pane_viewports();
        self.detail_viewport.pan_by(delta_x, self.viewport.rtl);
        self.detail_viewport.scroll_offset()
    }
    pub fn split_handle_control_key(root: &str) -> String {
        AppVerticalSplitRatioHandle::control_key(&format!("{root}.split"))
    }
    pub fn set_resize_hovered(&mut self, hovered: bool) {
        if !self.ensure_resize_handle() {
            return;
        }
        let reduce_motion = self.reduce_motion;
        if let Some(handle) = self.resize_handle.as_mut() {
            handle.set_hovered(hovered, reduce_motion);
        }
    }
    pub fn set_resize_keyboard_focused(&mut self, focused: bool) {
        if !self.ensure_resize_handle() {
            return;
        }
        let reduce_motion = self.reduce_motion;
        if let Some(handle) = self.resize_handle.as_mut() {
            handle.set_keyboard_focused(focused, reduce_motion);
        }
    }
    pub fn resize_pointer_moved(&mut self, delta_x: f64, delta_y: f64) {
        if !self.ensure_resize_handle() {
            return;
        }
        let reduce_motion = self.reduce_motion;
        if let Some(handle) = self.resize_handle.as_mut() {
            handle.pointer_moved(delta_x, delta_y, reduce_motion);
        }
    }
    pub fn set_resize_route_current(&mut self, current: bool) {
        let reduce_motion = self.reduce_motion;
        if let Some(handle) = self.resize_handle.as_mut() {
            handle.set_route_current(current, reduce_motion);
        }
    }
    pub fn begin_resize(&mut self) -> bool {
        if !self.is_resizable() {
            return false;
        }
        self.layout.master_width = Some(self.master_width);
        if !self.ensure_resize_handle() {
            return false;
        }
        if let Some(handle) = self.resize_handle.as_mut() {
            handle.start_drag();
        }
        true
    }
    pub fn resize_by(&mut self, delta_x: f64) -> Option<f64> {
        let extent = self.resize_extent();
        let directed = if self.viewport.rtl { -delta_x } else { delta_x };
        let ratio = {
            let handle = self.resize_handle.as_mut()?;
            if !handle.is_dragging() {
                return None;
            }
            handle.drag_by(directed)
        };
        self.set_dragged_master_width(ratio * extent)
    }
    pub fn end_resize(&mut self) -> Option<f64> {
        let reduce_motion = self.reduce_motion;
        let ended = self
            .resize_handle
            .as_mut()
            .is_some_and(|handle| handle.end_drag(reduce_motion));
        ended.then_some(self.master_width)
    }
    pub fn resize_key(&mut self, key: SplitHandleKey, shift: bool) -> Option<f64> {
        if !self.ensure_resize_handle() {
            return None;
        }
        let extent = self.resize_extent();
        let ratio = self.resize_handle.as_mut()?.key(key, shift);
        self.set_dragged_master_width(ratio * extent)
    }
    pub fn reset_width(&mut self) -> Option<f64> {
        if !self.ensure_resize_handle() {
            return None;
        }
        let extent = self.resize_extent();
        let ratio = self.resize_handle.as_mut()?.reset();
        self.set_dragged_master_width(ratio * extent)
    }
    /// Forward the mounted split Slider command to the shared handle.
    pub fn handle_resize_command(&mut self, root: &str, command: &Command) -> Option<f64> {
        if !self.ensure_resize_handle() {
            return None;
        }
        let extent = self.resize_extent();
        let ratio = self
            .resize_handle
            .as_mut()?
            .handle_command(&format!("{root}.split"), command)?;
        self.set_dragged_master_width(ratio * extent)
    }
    /// A preview is not an explicit selection and never causes a compact push.
    pub fn select(&mut self, key: impl Into<String>) -> bool {
        let key = key.into();
        if !self.is_wide() && self.route.is_some() {
            return false;
        }
        self.preview = key.clone();
        self.explicit = Some(key);
        if !self.is_wide() {
            self.route = Some(AppMasterDetailPageRoute::new_with_reference(
                None,
                self.reduce_motion,
                self.reference_motion,
            ));
            self.reset_resize_feedback();
            self.sync_pane_viewports();
        }
        true
    }
    pub fn update_viewport(&mut self, viewport: AppMasterDetailViewport) {
        let was_wide = self.is_wide();
        let old_origin = self.frame_geometry().detail.left + self.viewport.global_left;
        let previous = self.route.as_ref().map(|route| {
            let width = f64::from(self.viewport.size.width);
            let dpr = self.viewport.device_pixel_ratio;
            (route.frame(width, dpr), route.background_frame(width, dpr))
        });
        self.viewport = viewport;
        let width = f64::from(viewport.size.width);
        let dpr = viewport.device_pixel_ratio;
        let wide = self.is_wide();
        if was_wide && !wide && self.explicit.is_some() {
            if let Some(route) = self.route.as_mut() {
                route.entry_origin_left = Some(old_origin);
                route.retarget(1.0, None, width, dpr, previous);
            } else {
                self.route = Some(AppMasterDetailPageRoute::new_with_reference(
                    Some(old_origin),
                    self.reduce_motion,
                    self.reference_motion,
                ));
            }
        } else if !was_wide && wide && self.route.is_some() {
            let left = self.target_geometry().detail.left + self.viewport.global_left;
            self.route.as_mut().expect("active route").retarget(
                0.0,
                Some(left),
                width,
                dpr,
                previous,
            );
            self.remove_dismissed_route();
        }
        if was_wide && !wide {
            let reduce_motion = self.reduce_motion;
            if let Some(handle) = self.resize_handle.as_mut() {
                handle.end_drag(reduce_motion);
            }
            self.reset_resize_feedback();
        } else if was_wide != wide {
            self.reset_resize_feedback();
        }
        let target = self.target_master_width();
        if was_wide && wide && !self.layout.resizable {
            self.retarget_master_width(target);
        } else {
            self.jump_master_width(target);
        }
        self.sync_pane_viewports();
        self.sync_resize_handle();
    }
    /// Returns false when there is no compact detail route to pop.
    pub fn back(&mut self) -> bool {
        if self.is_wide() {
            return false;
        }
        let Some(route) = self.route.as_mut() else {
            return false;
        };
        if route.reverse {
            return false;
        }
        route.retarget(
            0.0,
            None,
            f64::from(self.viewport.size.width),
            self.viewport.device_pixel_ratio,
            None,
        );
        self.remove_dismissed_route();
        true
    }
    pub fn advance(&mut self, elapsed: Duration) -> bool {
        if let Some(route) = self.route.as_mut() {
            route.advance(elapsed);
        }
        self.advance_master_width(elapsed);
        if let Some(handle) = self.resize_handle.as_mut() {
            handle.advance(elapsed);
        }
        self.remove_dismissed_route();
        self.sync_pane_viewports();
        self.sync_resize_handle();
        self.is_animating()
    }
    fn remove_dismissed_route(&mut self) {
        if self
            .route
            .as_ref()
            .is_some_and(AppMasterDetailPageRoute::dismissed)
        {
            self.route = None;
        }
    }

    fn frame_geometry(&self) -> AppMasterDetailGeometry {
        let mut layout = self.layout;
        layout.master_width = Some(self.master_width);
        layout.resolve_frame(
            self.viewport.window_width,
            f64::from(self.viewport.size.width),
            f64::from(self.viewport.size.height),
            self.viewport.desktop,
            self.viewport.rtl,
            (self.master_width_moving && !self.reference_motion).then_some(self.master_width),
        )
    }
    fn target_master_width(&self) -> f64 {
        self.target_geometry().master.width
    }
    fn jump_master_width(&mut self, width: f64) {
        self.master_width_velocity = 0.0;
        self.master_width_from = width;
        self.master_width_target = width;
        self.master_width = width;
        self.master_width_elapsed = Duration::ZERO;
        self.master_width_moving = false;
    }
    fn retarget_master_width(&mut self, width: f64) {
        if self.reduce_motion || (width == self.master_width && self.master_width_velocity == 0.0) {
            self.jump_master_width(width);
            return;
        }
        self.master_width_spec = if self.reference_motion {
            REFERENCE_MASTER_WIDTH_SPEC
        } else {
            AppMotionTokens::spatial_for(AppMotionSpeed::Standard)
        };
        self.master_width_from = self.master_width;
        self.master_width_target = width;
        self.master_width_elapsed = Duration::ZERO;
        self.master_width_moving = true;
    }
    fn advance_master_width(&mut self, elapsed: Duration) {
        if !self.master_width_moving {
            return;
        }
        if let AppMotionCurve::Spring {
            stiffness,
            damping_ratio,
            ..
        } = self.master_width_spec.curve
        {
            (self.master_width, self.master_width_velocity) = crate::motion::sample_spring(
                self.master_width,
                self.master_width_target,
                self.master_width_velocity,
                stiffness,
                damping_ratio,
                elapsed.as_secs_f64(),
            );
            if (self.master_width - self.master_width_target).abs()
                <= crate::motion::MOTION_DISTANCE_EPSILON
                && self.master_width_velocity.abs() <= crate::motion::MOTION_VELOCITY_EPSILON
            {
                self.jump_master_width(self.master_width_target);
            }
            return;
        }
        self.master_width_velocity = 0.0;
        self.master_width_elapsed = self.master_width_elapsed.saturating_add(elapsed);
        let duration = self.master_width_spec.duration.as_secs_f64();
        let progress = (self.master_width_elapsed.as_secs_f64() / duration).clamp(0.0, 1.0);
        let eased = self.master_width_spec.curve.transform(progress);
        self.master_width =
            self.master_width_from + (self.master_width_target - self.master_width_from) * eased;
        if progress >= 1.0 {
            self.master_width = self.master_width_target;
            self.master_width_moving = false;
        }
    }
    fn pane_rects(&self) -> (GridRect, GridRect) {
        let width = f64::from(self.viewport.size.width);
        let height = f64::from(self.viewport.size.height);
        let full = GridRect::new(0.0, 0.0, width, height);
        if !self.is_wide() {
            return (full, full);
        }
        let geometry = self.frame_geometry();
        let detail = if self.route.is_some() {
            full
        } else {
            geometry.detail
        };
        (geometry.master, detail)
    }
    fn sync_pane_viewports(&mut self) {
        let (master, detail) = self.pane_rects();
        self.master_viewport
            .set_min_content_width(self.layout.master_content_min_width.unwrap_or(0.0));
        self.master_viewport
            .update_viewport(master.width, master.height);
        self.detail_viewport
            .set_min_content_width(self.layout.detail_content_min_width.unwrap_or(0.0));
        self.detail_viewport
            .update_viewport(detail.width, detail.height);
    }
    fn resize_extent(&self) -> f64 {
        let content_width =
            (f64::from(self.viewport.size.width) - self.layout.outer_padding.horizontal()).max(0.0);
        (content_width - super::APP_VERTICAL_SPLIT_RATIO_HANDLE_HIT_WIDTH).max(1.0)
    }
    fn new_resize_handle(&self, geometry: AppMasterDetailGeometry) -> AppVerticalSplitRatioHandle {
        let mut handle = AppVerticalSplitRatioHandle::new(geometry.ratio, self.resize_extent());
        handle.min_ratio = geometry.min_ratio;
        handle.max_ratio = geometry.max_ratio;
        handle.reset_ratio = geometry.reset_ratio;
        handle
    }
    fn ensure_resize_handle(&mut self) -> bool {
        if !self.is_resizable() {
            self.resize_handle = None;
            return false;
        }
        let geometry = self.frame_geometry();
        let mut handle = match self.resize_handle.take() {
            Some(handle) => handle,
            None => self.new_resize_handle(geometry),
        };
        handle.available_extent = self.resize_extent();
        handle.min_ratio = geometry.min_ratio;
        handle.max_ratio = geometry.max_ratio;
        handle.reset_ratio = geometry.reset_ratio;
        handle.ratio = geometry.ratio.clamp(handle.min_ratio, handle.max_ratio);
        self.resize_handle = Some(handle);
        true
    }
    fn sync_resize_handle(&mut self) {
        if !self.is_resizable() {
            self.resize_handle = None;
            return;
        }
        let _ = self.ensure_resize_handle();
    }
    fn set_dragged_master_width(&mut self, width: f64) -> Option<f64> {
        if !self.is_wide() {
            return None;
        }
        self.layout.master_width = Some(width);
        let clamped = self.target_master_width();
        self.layout.master_width = Some(clamped);
        self.jump_master_width(clamped);
        self.sync_pane_viewports();
        let extent = self.resize_extent();
        if let Some(handle) = self.resize_handle.as_mut() {
            handle.ratio = clamped / extent;
        }
        Some(clamped)
    }
    fn reset_resize_feedback(&mut self) {
        if let Some(handle) = self.resize_handle.as_mut() {
            handle.route_changed();
        }
    }
    fn content_view(
        &self,
        viewport: &AppMasterDetailContentViewport,
        key: String,
        child: View,
        rect: GridRect,
        min_content_width: Option<f64>,
    ) -> View {
        let Some(min_content_width) = min_content_width else {
            return sized_page(child, rect.width, rect.height);
        };
        let mut viewport = viewport.clone();
        viewport.set_min_content_width(min_content_width);
        viewport.update_viewport(rect.width, rect.height);
        viewport.view(&key, child, self.viewport.rtl)
    }
    fn split_handle_view(&self, key: &str, geometry: &AppMasterDetailGeometry) -> Option<View> {
        let rect = geometry.handle?;
        let mut handle = self
            .resize_handle
            .clone()
            .unwrap_or_else(|| self.new_resize_handle(*geometry));
        handle.available_extent = self.resize_extent();
        handle.min_ratio = geometry.min_ratio;
        handle.max_ratio = geometry.max_ratio;
        handle.reset_ratio = geometry.reset_ratio;
        handle.ratio = geometry.ratio.clamp(handle.min_ratio, handle.max_ratio);
        let view = handle.view(
            &format!("{key}.split"),
            rect.height,
            "调整主列表与详情比例",
            self.split_handle_colors,
            self.reduce_motion,
        );
        Some(view.with_layout(rect_layout(rect)))
    }

    /// Composes the supplied master and detail exactly once. Their keys remain
    /// caller-owned and stable across route/pane reparenting. The host provides
    /// and schedules `advance`, forwards the split Slider command, routes
    /// pointer drags through the resize methods, and owns the window backdrop.
    pub fn view(
        &self,
        key: &str,
        master: View,
        detail: View,
        colors: AppMasterDetailSurfaces,
    ) -> View {
        let width = f64::from(self.viewport.size.width);
        let height = f64::from(self.viewport.size.height);
        let full = GridRect::new(0.0, 0.0, width, height);
        let wide = self.is_wide();
        let geometry = self.frame_geometry();
        let (master_rect, detail_rect) = self.pane_rects();
        let mut master = self.content_view(
            &self.master_viewport,
            format!("{key}.master.viewport"),
            master,
            master_rect,
            self.layout.master_content_min_width,
        );
        if self.route.as_ref().is_some_and(|r| !r.reverse) {
            master = master.with_input_excluded();
        }
        let master =
            surface(format!("{key}.master"), colors.master, master_rect).with_children([master]);
        let mut base_children = vec![master];
        let mut detail = Some(detail);
        if wide {
            let mut pane = surface(format!("{key}.pane"), colors.pane, geometry.detail)
                .with_scrollbar_owner(format!("{key}.pane"));
            if geometry.detail_radius > 0.0 {
                let r = geometry.detail_radius as f32;
                pane = pane.with_clip_radii(CornerRadii {
                    top_left: r,
                    bottom_left: r,
                    ..CornerRadii::default()
                });
            }
            if self.route.is_none() {
                let content = self.content_view(
                    &self.detail_viewport,
                    format!("{key}.detail.viewport"),
                    detail.take().expect("detail"),
                    detail_rect,
                    self.layout.detail_content_min_width,
                );
                pane = pane.with_children([content]);
            }
            base_children.push(pane);
            if let Some(handle) = self.split_handle_view(key, &geometry) {
                base_children.push(handle);
            }
        }
        // Flutter's route transition paints its background underlay inside the
        // fading old-page layer so the antialiased pane edges blend over the
        // background before the layer opacity is applied.
        if self.route.is_some()
            && let Some(scaffold) = colors.scaffold
        {
            base_children.insert(
                0,
                surface(format!("{key}.route.background"), scaffold, full),
            );
        }
        let mut base =
            View::group(format!("{key}.base"), base_children).with_layout(rect_layout(full));
        if let Some(route) = &self.route {
            let frame = route.background_frame(width, self.viewport.device_pixel_ratio);
            base = base
                .with_translation(frame.offset_x as f32, 0.0)
                .with_opacity(layer_opacity(frame.opacity))
                .with_semantics_excluded();
        }
        let mut children = Vec::with_capacity(3);
        if let Some(scaffold) = colors.scaffold {
            children.push(surface(format!("{key}.scaffold"), scaffold, full));
        }
        children.push(base);
        if let Some(detail) = detail {
            let mut content = self.content_view(
                &self.detail_viewport,
                format!("{key}.detail.viewport"),
                detail,
                detail_rect,
                self.layout.detail_content_min_width,
            );
            if let Some(route) = &self.route {
                // A popped Navigator route loses keyboard focus immediately.
                // During collapse its semantics still follow the surface fade.
                if route.reverse {
                    content = content.with_input_excluded();
                }
                let transition = AppMasterDetailRouteTransition::new(
                    route,
                    width,
                    self.viewport.device_pixel_ratio,
                );
                let shell = surface(format!("{key}.route.surface"), colors.route, full)
                    .with_scrollbar_owner(format!("{key}.route"));
                let barrier = View::group(format!("{key}.route.barrier"), [])
                    .with_layout(rect_layout(full))
                    .with_pointer_barrier()
                    .with_semantics_excluded();
                // The barrier must keep shielding the page underneath even
                // while the outgoing detail has already lost input ownership.
                let shell = shell.with_children([barrier, content]);
                children.push(transition.apply(shell));
            } else {
                children.push(
                    View::group(format!("{key}.hidden-detail"), [content])
                        .with_scrollbar_owner(format!("{key}.hidden-detail"))
                        .with_layout(rect_layout(full))
                        .with_opacity(0.0)
                        .with_input_excluded()
                        .with_semantics_excluded(),
                );
            }
        }
        View::group(key, children)
            .with_layout(Layout {
                width: Some(width as f32),
                height: Some(height as f32),
                ..Layout::default()
            })
            .with_clip_radii(CornerRadii::default())
    }
}

fn layer_opacity(value: f64) -> f32 {
    ((value.clamp(0.0, 1.0) * 255.0).round() / 255.0) as f32
}
fn rect_layout(rect: GridRect) -> Layout {
    Layout {
        width: Some(rect.width as f32),
        height: Some(rect.height as f32),
        absolute: Some(AbsolutePosition {
            left: rect.left as f32,
            top: rect.top as f32,
        }),
        ..Layout::default()
    }
}
fn sized_page(mut page: View, width: f64, height: f64) -> View {
    page.layout.width = Some(width as f32);
    page.layout.height = Some(height as f32);
    page.layout.absolute = Some(AbsolutePosition::default());
    page
}
fn surface(key: String, colors: AppMasterDetailSurface, rect: GridRect) -> View {
    let mut view = View::new(
        key,
        Widget::Surface {
            color: colors.role,
            radius: 0.0,
        },
    )
    .with_layout(rect_layout(rect));
    if let Some(rgba) = colors.rgba {
        view = view.with_surface_color(rgba);
    }
    view
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport(width: f64) -> AppMasterDetailViewport {
        AppMasterDetailViewport {
            window_width: width,
            size: Size::new(width as f32, 240.0),
            desktop: true,
            rtl: false,
            device_pixel_ratio: 1.0,
            global_left: 0.0,
        }
    }

    #[test]
    fn expressive_route_detail_preserves_velocity_and_fade() {
        let mut route = AppMasterDetailPageRoute::new(None, false);
        route.advance(Duration::from_millis(70));
        let before = route.frame(800.0, 1.0);
        let background = route.background_frame(800.0, 1.0);
        assert!((before.opacity - (1.0 - 3.8 * (-2.8_f64).exp())).abs() < 1e-8);
        assert_eq!(background.opacity, 1.0 - before.opacity);
        route.retarget(0.0, None, 800.0, 1.0, None);
        let layer = AppMasterDetailRouteTransition::new(&route, 800.0, 1.0);
        let start = layer.frame;
        let view = layer.view("route", View::group("detail", []));
        assert!(view.input_excluded && view.semantics_excluded);
        assert_eq!(view.opacity, Some(layer_opacity(before.opacity)));
        assert_eq!(start.offset_x, before.offset_x);
        assert_eq!(start.opacity, before.opacity);
        route.advance(Duration::from_millis(4));
        assert!(route.frame(800.0, 1.0).offset_x < start.offset_x);
        route.advance(Duration::from_millis(70));
        assert!(!route.dismissed());
        assert!(route.frame(800.0, 1.0).opacity > 0.0);
        route.advance(Duration::from_secs(1));
        assert!(route.dismissed());
    }

    #[test]
    fn retarget_switches_reverse_curve_at_the_current_progress() {
        let mut route = AppMasterDetailPageRoute::new_with_reference(Some(196.0), false, true);
        route.advance(Duration::from_millis(104));
        let progress = route.progress();
        assert!((progress - 0.4).abs() < 1e-9);
        let forward = master_detail_route_transition_mode(
            progress,
            719.0,
            1.0,
            Some(196.0),
            false,
            false,
            true,
        );
        let reverse =
            master_detail_route_transition_mode(progress, 719.0, 1.0, None, true, false, true);
        assert_ne!(forward.offset_x, reverse.offset_x);
        assert_ne!(forward.opacity, reverse.opacity);

        route.retarget(0.0, None, 719.0, 1.0, None);
        assert!(route.is_reverse());
        assert!(route.is_animating());
        let frame = route.frame(719.0, 1.0);
        assert_eq!(frame.offset_x, reverse.offset_x);
        assert_eq!(frame.opacity, reverse.opacity);
        let background =
            independent_page_transition_mode(progress, 719.0, 1.0, true, true, false, true, true);
        let actual_background = route.background_frame(719.0, 1.0);
        assert_eq!(actual_background.offset_x, background.offset_x);
        assert_eq!(actual_background.opacity, background.opacity);
        route.advance(Duration::from_millis(300));
        assert!(!route.is_animating());
        assert!(route.dismissed());
    }

    #[test]
    fn expressive_layout_master_reversal_keeps_geometry_and_velocity() {
        let layout = AppAdaptiveMasterDetailLayout {
            master_width: Some(200.0),
            master_min_width: Some(200.0),
            master_max_width: Some(400.0),
            ..Default::default()
        };
        let mut host =
            AppAdaptiveMasterDetailController::new(layout, viewport(800.0), "test", false);
        host.set_master_width(400.0, true);
        host.advance(Duration::from_millis(70));
        let rising = host.geometry().master.width;
        assert!((200.0..400.0).contains(&rising));
        let speed = host.master_width_velocity;
        host.set_master_width(200.0, true);
        assert_eq!(host.geometry().master.width, rising);
        assert_eq!(host.master_width_velocity, speed);
        host.advance(Duration::from_millis(4));
        assert!(host.geometry().master.width > rising);
        host.advance(Duration::from_millis(300));
        assert!(host.geometry().master.width < 200.0);
        assert_eq!(host.target_geometry().master.width, 200.0);
        host.advance(Duration::from_secs(1));
        assert_eq!(host.geometry(), host.target_geometry());
        host.set_master_width(400.0, true);
        host.advance(Duration::from_millis(270));
        let geometry = host.geometry();
        assert!(geometry.master.width > 400.0);
        assert_eq!(geometry.max_ratio, host.target_geometry().max_ratio);
        assert_eq!(geometry.detail.left, geometry.master.width);
        assert_eq!(host.set_master_width(260.0, false), 260.0);
        assert!(!host.is_animating());
        let mut reduced =
            AppAdaptiveMasterDetailController::new(layout, viewport(800.0), "test", true);
        assert_eq!(reduced.set_master_width(320.0, true), 320.0);
        assert!(!reduced.is_animating());
    }

    #[test]
    fn rapid_breakpoint_changes_retarget_without_losing_route_continuity() {
        let mut controller = AppAdaptiveMasterDetailController::new(
            AppAdaptiveMasterDetailLayout::default(),
            viewport(720.0),
            "detail",
            false,
        );
        assert!(controller.set_reference_motion(true));
        assert!(controller.is_wide());
        assert!(controller.select("detail"));
        assert!(controller.route().is_none());

        controller.update_viewport(viewport(719.0));
        assert!(!controller.is_wide());
        assert_eq!(controller.route().expect("compact route").progress(), 0.0);
        assert!(!controller.route().expect("compact route").is_reverse());
        assert!(controller.is_animating());
        controller.advance(Duration::from_millis(104));
        let progress = controller.route().expect("compact route").progress();
        assert!((progress - 0.4).abs() < 1e-9);

        controller.update_viewport(viewport(720.0));
        assert!(controller.is_wide());
        let route = controller.route().expect("collapsing route");
        assert!(route.is_reverse());
        assert!((route.progress() - progress).abs() < 1e-9);
        let expected = master_detail_route_transition_mode(
            progress,
            720.0,
            1.0,
            Some(196.0),
            true,
            false,
            true,
        );
        let collapsing = route.frame(720.0, 1.0);
        assert_eq!(collapsing.offset_x, expected.offset_x);
        assert_eq!(collapsing.opacity, expected.opacity);

        controller.update_viewport(viewport(719.0));
        let route = controller.route().expect("reopened route");
        assert!(!route.is_reverse());
        assert!((route.progress() - progress).abs() < 1e-9);
        let reopened = route.frame(719.0, 1.0);
        assert!((reopened.offset_x - collapsing.offset_x).abs() < 1e-9);
        assert!((reopened.opacity - collapsing.opacity).abs() < 1e-9);
        assert!(!controller.advance(Duration::from_millis(1000)));
        let route = controller.route().expect("compact detail remains open");
        assert_eq!(route.progress(), 1.0);
        assert!(!route.is_reverse());

        assert!(controller.back());
        assert!(controller.route().expect("popping route").is_reverse());
        assert!(!controller.advance(Duration::from_millis(1000)));
        assert!(controller.route().is_none());
    }
}
