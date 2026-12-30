//! Stateful independent page routes and their live view composition.
//!
//! Transition geometry and surface ordering follow FlutterDesign 1.5.10+4054
//! `lib/src/theme/app_page_transitions.dart` in `verification/nav-motion-rebased`.
//! The window backdrop belongs to the host and remains outside the route view.

use super::{AppMotionSpec, AppMotionTokens, AppRouteMotion};
use std::time::Duration;
use ui_core::{AbsolutePosition, ColorRole, CornerRadii, Layout, Size, View, Widget};

pub const APP_INDEPENDENT_PUSH: Duration = super::APP_INDEPENDENT_PAGE_TRANSITION_DURATION;
pub const APP_INDEPENDENT_POP: Duration = super::APP_INDEPENDENT_PAGE_REVERSE_TRANSITION_DURATION;

#[derive(Clone, Debug, PartialEq)]
pub struct RouteFrame {
    pub key: String,
    pub progress: f64,
    pub offset_x: f64,
    pub opacity: f64,
    pub interactive: bool,
    pub top: bool,
}

/// A fractional translation resolved against the host's measured viewport.
/// Position is not clamped, so an underdamped response can travel past either edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppPixelSnappedSlideTransition {
    pub position: (f64, f64),
    pub snap_to_pixels: bool,
    pub transform_hit_tests: bool,
}

impl AppPixelSnappedSlideTransition {
    pub const fn new(position: (f64, f64)) -> Self {
        Self {
            position,
            snap_to_pixels: true,
            transform_hit_tests: true,
        }
    }

    pub fn offset(&self, viewport: Size, dpr: f64) -> (f64, f64) {
        let resolve = |value| {
            if self.snap_to_pixels {
                ui_core::model::snap_to_device_pixel(value, dpr)
            } else {
                value
            }
        };
        (
            resolve(self.position.0 * f64::from(viewport.width)),
            resolve(self.position.1 * f64::from(viewport.height)),
        )
    }

    pub fn view(&self, key: &str, viewport: Size, dpr: f64, child: View) -> View {
        let (x, y) = self.offset(viewport, dpr);
        let mut layer = View::group(key, [child])
            .with_layout(Layout {
                width: Some(viewport.width),
                height: Some(viewport.height),
                ..Layout::default()
            })
            .with_visual_offset(x as f32, y as f32);
        layer.keep_hit_test_position = !self.transform_hit_tests;
        layer
    }
}

/// A single independent page. Push it with [AppIndependentPageRouteStack::push_route].
/// The stack owns focus, mounting and dismissal. A custom builder only composes
/// the moving surface and receives the same live frame as the default transition.
#[derive(Clone, Debug)]
pub struct AppIndependentPageRoute {
    pub key: String,
    pub reference_motion: Option<bool>,
    pub transition: Option<fn(&RouteFrame, View) -> View>,
}

impl AppIndependentPageRoute {
    pub fn new(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            reference_motion: None,
            transition: None,
        }
    }

    pub fn view(&self, frame: &RouteFrame, child: View) -> View {
        if let Some(build) = self.transition {
            return build(frame, child);
        }
        child
            .with_visual_offset(frame.offset_x as f32, 0.0)
            .with_opacity(flutter_opacity(frame.opacity))
    }
}

#[derive(Clone, Debug)]
struct RouteEntry {
    page: AppIndependentPageRoute,
    overlay: Option<AppMotionSpec>,
    instance: u64,
    progress: f64,
}

/// Independent pages keep their own back stack. A pop keeps the outgoing page
/// painted until the reverse animation finishes, while it immediately loses
/// interactivity and semantics ownership.
#[derive(Clone, Debug)]
pub struct AppIndependentPageRouteStack {
    routes: Vec<RouteEntry>,
    next_instance: u64,
    from: f64,
    target: f64,
    elapsed: Duration,
    duration: Duration,
    animating: bool,
    popping: bool,
    reduce_motion: bool,
    reference_motion: bool,
    motion_reverse: bool,
    spring: AppRouteMotion,
}

impl AppIndependentPageRouteStack {
    pub fn new(initial: impl Into<String>, reduce_motion: bool) -> Self {
        Self {
            routes: vec![RouteEntry {
                page: AppIndependentPageRoute::new(initial),
                overlay: None,
                instance: 0,
                progress: 1.0,
            }],
            next_instance: 1,
            from: 1.0,
            target: 1.0,
            elapsed: Duration::ZERO,
            duration: Duration::ZERO,
            animating: false,
            popping: false,
            reduce_motion,
            reference_motion: false,
            motion_reverse: false,
            spring: AppRouteMotion::new(1.0, 1.0),
        }
    }

    pub fn top(&self) -> &str {
        &self.routes[self.routes.len() - 1].page.key
    }

    pub fn top_is_overlay(&self) -> bool {
        self.routes
            .last()
            .is_some_and(|entry| entry.overlay.is_some())
    }

    pub fn depth(&self) -> usize {
        self.routes.len()
    }

    pub fn is_animating(&self) -> bool {
        self.animating
    }

    pub fn set_reduce_motion(&mut self, reduce_motion: bool) {
        self.reduce_motion = reduce_motion;
        if reduce_motion && self.animating {
            self.finish_transition();
        }
    }

    /// Reference mode may be changed between route transitions.
    pub fn set_reference_motion(&mut self, reference: bool) -> bool {
        if self.animating {
            return false;
        }
        self.reference_motion = reference;
        true
    }

    /// Push is ignored on the same logical page. A push during a pop retargets
    /// the visible top page back to fully open instead of stacking a new one.
    pub fn push(&mut self, key: impl Into<String>) -> bool {
        self.push_route(AppIndependentPageRoute::new(key))
    }

    fn reference(&self) -> bool {
        self.routes
            .last()
            .and_then(|entry| entry.page.reference_motion)
            .unwrap_or(self.reference_motion)
    }

    pub fn push_route(&mut self, page: AppIndependentPageRoute) -> bool {
        self.push_entry(page, None)
    }

    /// PageRouteBuilder-style transition. Only the incoming page animates.
    /// The stack still owns its lifetime, input, direction and reversal.
    pub fn push_overlay(&mut self, mut page: AppIndependentPageRoute, spec: AppMotionSpec) -> bool {
        page.reference_motion = Some(true);
        self.push_entry(page, Some(spec))
    }

    fn push_entry(
        &mut self,
        page: AppIndependentPageRoute,
        overlay: Option<AppMotionSpec>,
    ) -> bool {
        if self.top() == page.key {
            return false;
        }
        if self.animating && self.popping {
            self.retarget(
                1.0,
                if self.reference() {
                    super::APP_INDEPENDENT_REFERENCE_PUSH
                } else {
                    APP_INDEPENDENT_PUSH
                },
            );
            return true;
        }
        if self.animating {
            return false;
        }
        self.routes.push(RouteEntry {
            page,
            overlay,
            instance: self.next_instance,
            progress: 0.0,
        });
        self.next_instance += 1;
        self.retarget(
            1.0,
            if self.reference() {
                super::APP_INDEPENDENT_REFERENCE_PUSH
            } else {
                APP_INDEPENDENT_PUSH
            },
        );
        true
    }

    /// Pop exposes the page below immediately for input; the leaving page is
    /// removed only after the reverse animation reaches its end.
    pub fn pop(&mut self) -> bool {
        if self.routes.len() < 2 {
            return false;
        }
        if self.animating && !self.popping {
            self.retarget(
                0.0,
                if self.reference() {
                    super::APP_INDEPENDENT_REFERENCE_POP
                } else {
                    APP_INDEPENDENT_POP
                },
            );
            return true;
        }
        if self.animating {
            return false;
        }
        self.retarget(
            0.0,
            if self.reference() {
                super::APP_INDEPENDENT_REFERENCE_POP
            } else {
                APP_INDEPENDENT_POP
            },
        );
        true
    }

    fn retarget(&mut self, target: f64, full_duration: Duration) {
        let top = self.routes.last().map_or(1.0, |entry| entry.progress);
        if !self.reference() {
            if self.animating {
                self.spring.retarget(target);
            } else {
                self.spring = AppRouteMotion::new(top, target);
            }
        }
        let overlay = self.routes.last().and_then(|entry| entry.overlay);
        let full_duration =
            overlay.map_or(full_duration, |spec| spec.duration_for(target < top, false));
        // CurvedAnimation holds its active curve across a mid-flight reversal.
        if !self.animating || overlay.is_none() {
            self.motion_reverse = target < top;
        }
        self.from = top;
        self.target = target;
        self.elapsed = Duration::ZERO;
        self.popping = target == 0.0;
        let remaining = (target - top).abs();
        self.duration = if self.reference() {
            full_duration.mul_f64(remaining)
        } else {
            full_duration
        };
        self.animating = !self.reduce_motion
            && if self.reference() {
                !self.duration.is_zero()
            } else {
                self.spring.is_animating()
            };
        if !self.animating {
            self.finish_transition();
        }
    }

    fn finish_transition(&mut self) {
        let popped = self.target <= 0.0 && self.routes.len() > 1;
        if popped {
            self.routes.pop();
        }
        if let Some(top) = self.routes.last_mut() {
            top.progress = if popped {
                1.0
            } else {
                self.target.clamp(0.0, 1.0)
            };
        }
        let below = self.routes.len().saturating_sub(1);
        self.routes
            .iter_mut()
            .take(below)
            .for_each(|entry| entry.progress = 1.0);
        self.animating = false;
        self.elapsed = self.duration;
        self.popping = false;
    }

    pub fn advance(&mut self, elapsed: Duration) -> bool {
        if !self.animating {
            return false;
        }
        if !self.reference() {
            self.spring.advance(elapsed);
        }
        self.elapsed = self.elapsed.saturating_add(elapsed);
        // Only the reference route uses Flutter's fixed interpolation lifetime.
        // A short push may still carry substantial velocity when popped.
        let finished = if self.reference() {
            self.elapsed > self.duration
        } else {
            !self.spring.is_animating()
        };
        if finished {
            if let Some(top) = self.routes.last_mut() {
                top.progress = self.target;
            }
            self.finish_transition();
            return false;
        }
        let t = self.elapsed.as_secs_f64() / self.duration.as_secs_f64();
        if let Some(top) = self.routes.last_mut() {
            top.progress = self.from + (self.target - self.from) * t.clamp(0.0, 1.0);
        }
        true
    }

    fn transition_frame(&self, width: f64, dpr: f64, outgoing: bool) -> super::PageTransitionFrame {
        if self.reference() {
            let progress = self
                .routes
                .last()
                .expect("route stack is never empty")
                .progress;
            if let Some(spec) = self.routes.last().and_then(|entry| entry.overlay) {
                return super::PageTransitionFrame {
                    offset_x: 0.0,
                    opacity: if outgoing {
                        1.0
                    } else {
                        super::transitions::flutter_route_curve(
                            progress,
                            spec.curve_for(self.motion_reverse),
                        )
                    },
                };
            }
            super::transitions::independent_page_transition_mode(
                progress,
                width,
                dpr,
                self.popping,
                outgoing,
                self.reduce_motion,
                true,
                self.motion_reverse,
            )
        } else {
            self.spring
                .frame(width * super::INDEPENDENT_PAGE_TRAVEL_FRACTION, outgoing)
        }
    }

    /// Frames are ordered bottom to top. Offsets use logical pixels; the
    /// historical reference profile snaps them to physical pixels.
    pub fn frames(&self, width: f64, dpr: f64) -> Vec<RouteFrame> {
        let top = self.routes.last().expect("route stack is never empty");
        if self.routes.len() == 1 || !self.animating {
            return vec![RouteFrame {
                key: top.page.key.clone(),
                progress: 1.0,
                offset_x: 0.0,
                opacity: 1.0,
                interactive: true,
                top: true,
            }];
        }
        let top_index = self.routes.len() - 1;
        let progress = self.routes[top_index].progress;
        let reverse = self.popping;
        let mut frames = Vec::with_capacity(2);
        let under = &self.routes[top_index - 1];
        let under_frame = self.transition_frame(width, dpr, true);
        frames.push(RouteFrame {
            key: under.page.key.clone(),
            progress,
            offset_x: under_frame.offset_x,
            opacity: under_frame.opacity,
            interactive: reverse,
            top: false,
        });
        let top_frame = self.transition_frame(width, dpr, false);
        frames.push(RouteFrame {
            key: self.routes[top_index].page.key.clone(),
            progress,
            offset_x: top_frame.offset_x,
            opacity: top_frame.opacity,
            interactive: !reverse || !self.animating,
            top: true,
        });
        frames
    }

    /// Builds the live route layers inside `viewport`.
    ///
    /// `surface` is the scaffold background, or `None` when the host's live
    /// window material is visible. The host keeps that material beneath this
    /// view. Each page builder receives a stable per-route instance number so
    /// its descendant keys can remain unique even for repeated page names.
    /// Covered pages remain mounted to retain their state.
    pub fn view(
        &self,
        key: &str,
        viewport: Size,
        dpr: f64,
        surface: Option<[u8; 4]>,
        mut page: impl FnMut(&str, u64) -> View,
    ) -> View {
        let fill = || Layout {
            width: Some(viewport.width),
            height: Some(viewport.height),
            absolute: Some(AbsolutePosition::default()),
            ..Layout::default()
        };
        let last = self.routes.len() - 1;
        let frames = self.frames(f64::from(viewport.width), dpr);
        let mut layers = Vec::with_capacity(self.routes.len());
        for (index, route) in self.routes.iter().enumerate() {
            let visible = index == last || (self.animating && index + 1 == last);
            let frame = if visible {
                frames.iter().find(|frame| frame.top == (index == last))
            } else {
                None
            };
            let identity = format!("{key}.route.{}", route.instance);
            let mut content = page(&route.page.key, route.instance);
            content.layout.width = Some(viewport.width);
            content.layout.height = Some(viewport.height);
            content.layout.absolute = Some(AbsolutePosition::default());
            let mut moving_page =
                View::group(format!("{identity}.page"), [content]).with_layout(fill());
            if frame.is_none_or(|frame| !frame.interactive) {
                moving_page = moving_page.with_input_excluded();
            }
            let surface_view = |name: String, rgba: [u8; 4]| {
                View::new(
                    name,
                    Widget::Surface {
                        color: ColorRole::Surface,
                        radius: 0.0,
                    },
                )
                .with_surface_color(rgba)
                .with_layout(fill())
            };
            let outgoing = frame.filter(|frame| !frame.top);
            let mut shell_children = Vec::with_capacity(3);
            if let Some(rgba) = surface {
                shell_children.push(surface_view(format!("{identity}.surface"), rgba));
            }
            // ColoredBox in Flutter's route transition still participates in
            // hit testing while transparent, including during a reverse fade.
            shell_children.push(
                View::group(format!("{identity}.barrier"), [])
                    .with_layout(fill())
                    .with_pointer_barrier()
                    .with_semantics_excluded(),
            );
            if let Some(frame) = outgoing {
                let mut transition_children = Vec::with_capacity(2);
                if let Some(rgba) = surface {
                    transition_children
                        .push(surface_view(format!("{identity}.transition.surface"), rgba));
                }
                transition_children.push(moving_page);
                shell_children.push(
                    View::group(format!("{identity}.transition"), transition_children)
                        .with_layout(fill())
                        .with_visual_offset(frame.offset_x as f32, 0.0)
                        .with_opacity(flutter_opacity(frame.opacity)),
                );
            } else {
                shell_children.push(moving_page);
            }
            let mut shell = View::group(identity, shell_children).with_layout(fill());
            if let Some(frame) = frame.filter(|frame| frame.top && self.animating) {
                shell = route.page.view(frame, shell);
            }
            if !visible {
                shell = shell.with_opacity(0.0).with_input_excluded();
            }
            if frame.is_none_or(|frame| !frame.top || flutter_opacity(frame.opacity) == 0.0) {
                shell = shell.with_semantics_excluded();
            }
            layers.push(shell);
        }
        View::group(key, layers)
            .with_layout(Layout {
                width: Some(viewport.width),
                height: Some(viewport.height),
                ..Layout::default()
            })
            .with_clip_radii(CornerRadii::default())
    }

    /// Background layer that stays mounted under an independent route. The
    /// host paints its own scaffold or native material instead of recreating it.
    pub fn backdrop_opacity(&self, width: f64, dpr: f64) -> f64 {
        if self.routes.len() == 1 || !self.animating {
            return 0.0;
        }
        self.transition_frame(width, dpr, true).opacity
    }

    /// Deterministic curve used by the shared token for callers that need the
    /// same progression outside the frame model.
    pub fn standard_curve(progress: f64) -> f64 {
        AppMotionTokens::DEFAULT_SPATIAL_CURVE.transform(progress)
    }
}

// Flutter's RenderAnimatedOpacity sends the rounded 8-bit alpha to its layer.
// See packages/flutter/lib/src/rendering/proxy_box.dart (Flutter, BSD-3-Clause).
fn flutter_opacity(opacity: f64) -> f32 {
    ((opacity.clamp(0.0, 1.0) * 255.0).round() / 255.0) as f32
}

// Flutter's Cubic accepts an x error below 0.001 rather than evaluating an
// ideal cubic to machine precision. This affects route alpha quantization.
// Source: Flutter SDK packages/flutter/lib/src/animation/curves.dart (BSD-3-Clause).
pub(crate) fn flutter_route_cubic(t: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let axis = |m: f64, a: f64, b: f64| {
        3.0 * a * (1.0 - m) * (1.0 - m) * m + 3.0 * b * (1.0 - m) * m * m + m * m * m
    };
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..24 {
        let mid = (low + high) / 2.0;
        let x = axis(mid, x1, x2);
        if (t - x).abs() < 0.001 {
            return axis(mid, y1, y2);
        }
        if x < t {
            low = mid;
        } else {
            high = mid;
        }
    }
    axis((low + high) / 2.0, y1, y2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_route_profile_and_custom_layer_are_scoped_to_the_page() {
        let mut stack = AppIndependentPageRouteStack::new("home", false);
        let mut detail = AppIndependentPageRoute::new("detail");
        detail.reference_motion = Some(true);
        detail.transition = Some(|frame, child| {
            assert_eq!(frame.key, "detail");
            child.with_visual_offset(0.0, frame.offset_x as f32)
        });
        assert!(stack.push_route(detail));
        stack.advance(Duration::from_millis(65));
        let view = stack.view("host", Size::new(400.0, 300.0), 1.0, None, |key, _| {
            View::group(key, [])
        });
        let offset = view.children[1].visual_offset.unwrap();
        assert_eq!((offset.x, offset.y), (0.0, 15.0));
        stack.advance(Duration::from_secs(1));
        assert!(stack.pop());
        stack.advance(Duration::from_millis(301));
        assert_eq!(stack.top(), "home");
        assert!(stack.push("next"));
        stack.advance(Duration::from_millis(70));
        assert!((stack.frames(400.0, 1.0)[1].offset_x - 35.5934988).abs() < 1e-6);
    }

    #[test]
    fn public_slide_moves_paint_and_optionally_the_hit_target() {
        let mut slide = AppPixelSnappedSlideTransition::new((0.253, -0.125));
        let size = Size::new(100.0, 20.0);
        assert_eq!(slide.offset(size, 2.0), (25.5, -2.5));
        slide.snap_to_pixels = false;
        assert_eq!(slide.offset(size, 2.0), (25.3, -2.5));
        slide.position = (1.125, -0.125);
        assert_eq!(slide.offset(size, 2.0), (112.5, -2.5));
        slide.position = (0.253, 0.0);
        slide.snap_to_pixels = true;
        let mut tree = ui_core::UiTree::default();
        for follow in [true, false] {
            slide.transform_hit_tests = follow;
            let child = View::group("target", []).with_layout(Layout {
                width: Some(10.0),
                height: Some(10.0),
                ..Layout::default()
            });
            tree.reconcile(slide.view("slide", size, 2.0, child))
                .unwrap();
            tree.layout(size, |_, _, _| Size::new(0.0, 0.0)).unwrap();
            assert_eq!(tree.node_contains("target", 30.0, 5.0), follow);
            assert_eq!(tree.node_contains("target", 5.0, 5.0), !follow);
            assert_eq!(tree.snapshot(0).nodes[0].visual_offset.unwrap().x, 25.5);
        }
    }

    #[test]
    fn push_and_pop_keep_the_old_page_painted_until_completion() {
        let mut stack = AppIndependentPageRouteStack::new("list", false);
        assert!(stack.push("detail"));
        assert!(stack.is_animating());
        let step = APP_INDEPENDENT_PUSH / 3;
        stack.advance(step);
        let midway = stack.frames(1000.0, 1.0);
        assert_eq!(midway.len(), 2);
        assert!(midway[1].offset_x < 0.0);
        assert!(midway[0].offset_x < 0.0);
        stack.advance(APP_INDEPENDENT_PUSH - step);
        assert!(stack.is_animating());
        assert_eq!(stack.frames(1000.0, 1.0).len(), 2);
        stack.advance(Duration::from_secs(1));
        let settled = stack.frames(1000.0, 1.0);
        assert_eq!(settled.len(), 1);
        assert_eq!(settled[0].key, "detail");
        assert_eq!((settled[0].offset_x, settled[0].opacity), (0.0, 1.0));

        assert!(stack.pop());
        assert_eq!(stack.top(), "detail");
        let leaving = stack.frames(1000.0, 1.0);
        assert!(!leaving[1].interactive);
        let pop_step = APP_INDEPENDENT_POP / 5;
        stack.advance(pop_step);
        let midway = stack.frames(1000.0, 1.0);
        assert!(midway[1].offset_x > 0.0);
        assert!(midway[1].opacity < 1.0);
        assert!(midway[0].offset_x < 0.0);
        stack.advance(APP_INDEPENDENT_POP - pop_step);
        assert!(stack.is_animating());
        assert_eq!(stack.top(), "detail");
        stack.advance(Duration::from_secs(1));
        assert_eq!(stack.top(), "list");
        assert_eq!(stack.frames(1000.0, 1.0).len(), 1);
    }

    #[test]
    fn reversed_route_continues_and_reduced_motion_is_immediate() {
        let mut stack = AppIndependentPageRouteStack::new("a", false);
        stack.push("b");
        let step = APP_INDEPENDENT_PUSH / 3;
        stack.advance(step);
        let before = stack.frames(1000.0, 1.0)[1].progress;
        assert!(stack.pop());
        let after = stack.frames(1000.0, 1.0)[1].progress;
        assert!((before - after).abs() < 1e-9);
        let pop_duration = APP_INDEPENDENT_POP.mul_f64(after);
        stack.advance(pop_duration.saturating_sub(Duration::from_millis(1)));
        assert!(stack.is_animating());
        stack.advance(Duration::from_millis(2));
        assert!(stack.is_animating());
        assert_eq!(stack.depth(), 2);
        stack.advance(Duration::from_secs(1));
        assert_eq!(stack.frames(1000.0, 1.0).len(), 1);

        stack.push("c");
        stack.set_reduce_motion(true);
        assert!(!stack.is_animating());
        assert_eq!(stack.top(), "c");
        assert_eq!(stack.frames(1000.0, 1.0).len(), 1);
    }

    #[test]
    fn expressive_route_retarget_preserves_both_layers() {
        let mut stack = AppIndependentPageRouteStack::new("a", false);
        assert!(stack.push("b"));
        stack.advance(APP_INDEPENDENT_PUSH.mul_f64(0.4));
        let forward = stack.frames(400.0, 1.0);
        assert!(forward[1].offset_x < 0.0);

        assert!(stack.pop());
        let reverse = stack.frames(400.0, 1.0);
        for i in 0..2 {
            assert_eq!(reverse[i].offset_x, forward[i].offset_x);
            assert_eq!(reverse[i].opacity, forward[i].opacity);
        }
        assert_eq!(stack.backdrop_opacity(400.0, 1.0), forward[0].opacity);

        assert!(stack.push("c"));
        let reopened = stack.frames(400.0, 1.0);
        assert_eq!(reopened[1].offset_x, forward[1].offset_x);
        assert_eq!(reopened[0].opacity, forward[0].opacity);
        stack.advance(Duration::from_millis(2));
        assert!(stack.frames(400.0, 1.0)[1].offset_x < forward[1].offset_x);
    }

    #[test]
    fn outgoing_surface_and_content_share_the_fading_slide_layer() {
        let mut stack = AppIndependentPageRouteStack::new("a", false);
        assert!(stack.push("b"));
        stack.advance(APP_INDEPENDENT_PUSH.mul_f64(0.4));
        let viewport = Size::new(400.0, 300.0);
        let view = stack.view(
            "routes",
            viewport,
            1.0,
            Some([0xf8, 0xf5, 0xfa, 0xff]),
            |name, _| View::group(format!("page-{name}"), []),
        );
        let frames = stack.frames(400.0, 1.0);
        assert_eq!(view.children.len(), 2);

        let outgoing = &view.children[0];
        assert_eq!(outgoing.key, "routes.route.0");
        assert_eq!(outgoing.visual_offset, None);
        assert_eq!(outgoing.opacity, None);
        assert_eq!(outgoing.children[0].key, "routes.route.0.surface");
        let layer = &outgoing.children[2];
        assert_eq!(layer.key, "routes.route.0.transition");
        assert_eq!(
            layer.visual_offset,
            Some(ui_core::Translation {
                x: frames[0].offset_x as f32,
                y: 0.0,
            })
        );
        assert_eq!(layer.opacity, Some(flutter_opacity(frames[0].opacity)));
        assert_eq!(layer.children[0].key, "routes.route.0.transition.surface");
        assert_eq!(layer.children[1].key, "routes.route.0.page");

        let incoming = &view.children[1];
        assert_eq!(incoming.key, "routes.route.1");
        assert_eq!(
            incoming.visual_offset,
            Some(ui_core::Translation {
                x: frames[1].offset_x as f32,
                y: 0.0,
            })
        );
        assert_eq!(incoming.opacity, Some(flutter_opacity(frames[1].opacity)));
        assert_eq!(incoming.children[0].key, "routes.route.1.surface");
    }
}
