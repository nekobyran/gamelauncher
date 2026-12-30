use super::{AppMotionController, AppMotionCurve, AppMotionSpeed, AppMotionTokens};
use std::collections::VecDeque;
use std::time::Duration;
use ui_core::model::snap_to_device_pixel;
use ui_core::{AbsolutePosition, CornerRadii, Layout, Size, View};

pub(crate) const INDEPENDENT_PAGE_TRAVEL_FRACTION: f64 = 0.16;
/// Nominal window only. The default fade settles by position and velocity.
pub const APP_CONTENT_PAGE_TRANSITION_DURATION: Duration = AppMotionSpeed::Standard.fade_duration();
pub const APP_CONTENT_PAGE_REFERENCE_DURATION: Duration = Duration::from_millis(200);
pub const APP_INDEPENDENT_PAGE_TRANSITION_DURATION: Duration =
    AppMotionTokens::DEFAULT_SPATIAL_DURATION;
pub const APP_INDEPENDENT_PAGE_REVERSE_TRANSITION_DURATION: Duration =
    AppMotionTokens::DEFAULT_SPATIAL_DURATION;
pub const APP_INDEPENDENT_REFERENCE_PUSH: Duration = Duration::from_millis(260);
pub const APP_INDEPENDENT_REFERENCE_POP: Duration = Duration::from_millis(300);

/// Composes the incoming page and the delegated transition of the page below.
/// The same controller progress drives both halves, including a mid-push pop.
#[derive(Debug, Clone, Copy)]
pub struct AppIndependentPageTransitionsBuilder {
    pub width: f64,
    pub dpr: f64,
    pub reverse: bool,
    pub reduce_motion: bool,
}

impl AppIndependentPageTransitionsBuilder {
    pub fn duration(self) -> Duration {
        match (self.reduce_motion, self.reverse) {
            (true, _) => Duration::ZERO,
            (_, true) => APP_INDEPENDENT_PAGE_REVERSE_TRANSITION_DURATION,
            (_, false) => APP_INDEPENDENT_PAGE_TRANSITION_DURATION,
        }
    }

    pub fn incoming(self, progress: f64) -> PageTransitionFrame {
        independent_page_transition(
            progress,
            self.width,
            self.dpr,
            self.reverse,
            false,
            self.reduce_motion,
        )
    }

    pub fn outgoing(self, secondary_progress: f64) -> PageTransitionFrame {
        independent_page_transition(
            secondary_progress,
            self.width,
            self.dpr,
            self.reverse,
            true,
            self.reduce_motion,
        )
    }
}

pub struct AppFadeTransition;
impl AppFadeTransition {
    pub fn opacity(progress: f64, speed: AppMotionSpeed, reduce_motion: bool) -> f64 {
        if reduce_motion {
            1.0
        } else {
            AppMotionTokens::fade_for(speed).curve.transform(progress)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FadeExpandFrame {
    pub height_factor: f64,
    pub opacity: f64,
    pub ignores_pointer: bool,
    pub retain_child: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FadeExpandEvent {
    Completed,
    Dismissed,
}

/// Controls how geometry is redirected during a running transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FadeExpandRetarget {
    /// Continue from the currently visible height and opacity.
    #[default]
    Continuous,
    /// Match historical FlutterDesign direction changes and 8-bit opacity paint.
    /// Input and accessibility still follow the Rust component's exit rules.
    FlutterDesignReference,
}

#[derive(Debug, Clone, Copy)]
struct FadeExpandSegment {
    start_progress: f64,
    start_height: f64,
    start_opacity: f64,
    target_visible: bool,
}

/// A controlled inline reveal. The host advances the animation and mounts the
/// view with the child's measured full size on each frame.
#[derive(Debug, Clone)]
pub struct AppFadeExpandTransition {
    pub duration: Duration,
    pub reverse_duration: Duration,
    pub curve: AppMotionCurve,
    pub reverse_curve: AppMotionCurve,
    pub maintain_state: bool,
    /// Vertical alignment in Flutter's coordinate convention, with -1 at top.
    pub alignment_y: f32,
    /// Apply a rectangular clip to the current animated bounds.
    pub clip: bool,
    /// Select the redirection and opacity-paint behavior.
    pub retarget: FadeExpandRetarget,
    visible: bool,
    progress: f64,
    height: AppMotionController,
    fade: AppMotionController,
    height_delay: Duration,
    segment: Option<FadeExpandSegment>,
    events: VecDeque<FadeExpandEvent>,
}

impl AppFadeExpandTransition {
    pub(crate) fn collapse_delay() -> Duration {
        AppMotionSpeed::Fast.fade_duration().mul_f64(0.30)
    }

    pub fn new(visible: bool, animate_on_mount: bool) -> Self {
        let initial = if visible && !animate_on_mount {
            1.0
        } else {
            0.0
        };
        let mut transition = Self {
            duration: AppMotionTokens::DEFAULT_SPATIAL_DURATION,
            reverse_duration: AppMotionTokens::DEFAULT_SPATIAL_DURATION,
            curve: AppMotionTokens::DEFAULT_SPATIAL_CURVE,
            reverse_curve: AppMotionTokens::DEFAULT_SPATIAL_CURVE,
            maintain_state: true,
            alignment_y: -1.0,
            clip: true,
            retarget: FadeExpandRetarget::Continuous,
            visible,
            progress: initial,
            height: AppMotionController::new(
                AppMotionTokens::spatial_for(AppMotionSpeed::Standard),
                initial,
                false,
            ),
            fade: AppMotionController::new(
                AppMotionTokens::fade_for(AppMotionSpeed::Fast),
                initial,
                false,
            ),
            height_delay: Duration::ZERO,
            segment: None,
            events: VecDeque::new(),
        };
        if visible && animate_on_mount {
            transition.height.animate_to(1.0);
            transition.fade.animate_to(1.0);
        }
        transition
    }

    fn uses_springs(&self) -> bool {
        self.retarget == FadeExpandRetarget::Continuous
            && self.duration == AppMotionTokens::DEFAULT_SPATIAL_DURATION
            && self.reverse_duration == AppMotionTokens::DEFAULT_SPATIAL_DURATION
            && self.curve == AppMotionTokens::DEFAULT_SPATIAL_CURVE
            && self.reverse_curve == AppMotionTokens::DEFAULT_SPATIAL_CURVE
    }

    fn notify_endpoint(&mut self) {
        self.events.push_back(if self.visible {
            FadeExpandEvent::Completed
        } else {
            FadeExpandEvent::Dismissed
        });
    }

    pub fn set_visible(&mut self, visible: bool, reduce_motion: bool) {
        let changed = self.visible != visible;
        let target = if visible { 1.0 } else { 0.0 };
        if self.uses_springs() {
            let moving = self.is_animating();
            if !changed && !(moving && reduce_motion) {
                return;
            }
            self.visible = visible;
            self.height_delay = if !visible && !moving && !reduce_motion {
                Self::collapse_delay()
            } else {
                Duration::ZERO
            };
            if reduce_motion {
                self.height.jump_to(target);
                self.fade.jump_to(target);
            } else {
                self.height.animate_to(target);
                self.fade.animate_to(target);
            }
            self.progress = self.height.progress().value.clamp(0.0, 1.0);
            if !self.is_animating() {
                self.notify_endpoint();
            }
            return;
        }
        let duration = if visible {
            self.duration
        } else {
            self.reverse_duration
        };
        if changed {
            self.segment = if self.is_animating()
                && self.progress > 0.0
                && self.progress < 1.0
                && !reduce_motion
                && !duration.is_zero()
                && self.retarget == FadeExpandRetarget::Continuous
            {
                let frame = self.frame(false);
                Some(FadeExpandSegment {
                    start_progress: self.progress,
                    start_height: frame.height_factor,
                    start_opacity: frame.opacity,
                    target_visible: visible,
                })
            } else {
                None
            };
        }
        self.visible = visible;
        if reduce_motion || duration.is_zero() {
            let moved = self.progress != target;
            self.progress = target;
            self.segment = None;
            if changed || moved {
                self.events.push_back(if visible {
                    FadeExpandEvent::Completed
                } else {
                    FadeExpandEvent::Dismissed
                });
            }
        } else if changed && self.progress == target {
            self.events.push_back(if visible {
                FadeExpandEvent::Completed
            } else {
                FadeExpandEvent::Dismissed
            });
        }
    }
    pub fn progress(&self) -> f64 {
        self.progress
    }
    pub fn is_animating(&self) -> bool {
        if self.uses_springs() {
            return self.height.is_animating() || self.fade.is_animating();
        }
        self.progress != if self.visible { 1.0 } else { 0.0 }
    }
    /// Drain completion events in the order they occurred.
    pub fn take_event(&mut self) -> Option<FadeExpandEvent> {
        self.events.pop_front()
    }
    pub fn advance(&mut self, elapsed: Duration, reduce_motion: bool) -> FadeExpandFrame {
        let target = if self.visible { 1.0 } else { 0.0 };
        if self.uses_springs() {
            let moving = self.is_animating();
            if reduce_motion {
                self.set_visible(self.visible, true);
            } else if moving {
                let delay = self.height_delay.min(elapsed);
                self.height_delay -= delay;
                self.height.advance(elapsed - delay);
                self.fade.advance(elapsed);
                self.progress = self.height.progress().value.clamp(0.0, 1.0);
                if !self.is_animating() {
                    self.notify_endpoint();
                }
            }
            return self.frame(reduce_motion);
        }
        let previous = self.progress;
        let duration = if self.visible {
            self.duration
        } else {
            self.reverse_duration
        };
        if reduce_motion || duration.is_zero() {
            self.progress = target;
        } else {
            let delta = elapsed.as_secs_f64() / duration.as_secs_f64();
            self.progress = if self.visible {
                (self.progress + delta).min(1.0)
            } else {
                (self.progress - delta).max(0.0)
            };
            if (self.progress - target).abs() < 1e-12 {
                self.progress = target;
            }
        }
        if previous != target && self.progress == target {
            self.events.push_back(if self.visible {
                FadeExpandEvent::Completed
            } else {
                FadeExpandEvent::Dismissed
            });
        }
        if self.progress == target {
            self.segment = None;
        }
        self.frame(reduce_motion)
    }
    pub fn frame(&self, reduce_motion: bool) -> FadeExpandFrame {
        let (height, opacity) = if reduce_motion {
            let value = if self.visible { 1.0 } else { 0.0 };
            (value, value)
        } else if self.uses_springs() {
            (
                self.height.progress().value.max(0.0),
                self.fade.channels().effects.value,
            )
        } else if let Some(segment) = self.segment {
            let target = if segment.target_visible { 1.0 } else { 0.0 };
            let t = ((self.progress - segment.start_progress) / (target - segment.start_progress))
                .clamp(0.0, 1.0);
            let fade = AppMotionTokens::fade_for(AppMotionSpeed::Fast).curve;
            if segment.target_visible {
                (
                    segment.start_height + (1.0 - segment.start_height) * self.curve.transform(t),
                    segment.start_opacity + (1.0 - segment.start_opacity) * fade.transform(t),
                )
            } else {
                let remaining = 1.0 - t;
                (
                    segment.start_height
                        * self
                            .reverse_curve
                            .transform((remaining / 0.70).clamp(0.0, 1.0)),
                    segment.start_opacity
                        * fade.transform(((remaining - 0.40) / 0.60).clamp(0.0, 1.0)),
                )
            }
        } else if !self.visible && self.progress < 1.0 {
            (
                self.reverse_curve
                    .transform((self.progress / 0.70).clamp(0.0, 1.0)),
                AppMotionTokens::fade_for(AppMotionSpeed::Fast)
                    .curve
                    .transform(((self.progress - 0.40) / 0.60).clamp(0.0, 1.0)),
            )
        } else {
            (
                self.curve.transform(self.progress),
                AppMotionTokens::fade_for(AppMotionSpeed::Fast)
                    .curve
                    .transform(self.progress),
            )
        };
        FadeExpandFrame {
            height_factor: height,
            opacity,
            ignores_pointer: !self.visible || opacity <= 0.0 || height <= 0.0,
            retain_child: self.maintain_state
                || self.visible
                || (!reduce_motion && self.is_animating()),
        }
    }

    /// Mount the keyed child at its full measured size under an animated
    /// height and opacity. Dimensions are in logical pixels.
    pub fn view(
        &self,
        key: impl Into<String>,
        mut child: View,
        child_size: Size,
        reduce_motion: bool,
    ) -> View {
        let frame = self.frame(reduce_motion);
        let width = child_size.width.max(0.0);
        let height = child_size.height.max(0.0);
        let visible_height = height * frame.height_factor.max(0.0) as f32;
        let opacity = frame.opacity.clamp(0.0, 1.0);
        // Flutter Opacity paints an 8-bit alpha in both retarget modes.
        let view_opacity = ((opacity * 255.0).round() / 255.0) as f32;
        child.layout.width = Some(width);
        child.layout.height = Some(height);
        child.layout.grow = 0.0;
        child.layout.absolute = Some(AbsolutePosition {
            left: 0.0,
            top: (visible_height - height) * (self.alignment_y + 1.0) / 2.0,
        });
        let children = if frame.retain_child {
            vec![child]
        } else {
            Vec::new()
        };
        let mut view = View::group(key, children)
            .with_layout(Layout {
                width: Some(width),
                height: Some(visible_height),
                ..Layout::default()
            })
            .with_opacity(view_opacity);
        if self.clip {
            // Flutter ClipRect defaults to Clip.hardEdge, including fractional heights.
            view = view.with_hard_clip_rect();
        }
        if frame.ignores_pointer
            || (self.retarget == FadeExpandRetarget::FlutterDesignReference && view_opacity == 0.0)
            || visible_height == 0.0
        {
            view = view.with_input_excluded().with_semantics_excluded();
        }
        view
    }
}

#[cfg(test)]
mod fade_expand_view_tests {
    use super::*;
    use ui_core::{ButtonStyle, Command, Input, KeyInput, Phase, Size, UiTree, View};

    #[test]
    fn physical_fade_expand_redirects_both_channels_and_retains_until_settled() {
        let mut reveal = AppFadeExpandTransition::new(true, true);
        reveal.maintain_state = false;
        let first = reveal.advance(Duration::from_millis(30), false);
        reveal.set_visible(false, false);
        let second = reveal.advance(Duration::from_millis(1), false);
        assert!(second.height_factor > first.height_factor && second.opacity > first.opacity);
        assert!(second.ignores_pointer);
        let third = reveal.advance(Duration::from_millis(60), false);
        reveal.set_visible(true, false);
        let fourth = reveal.advance(Duration::from_millis(1), false);
        assert!(fourth.height_factor < third.height_factor && fourth.opacity < third.opacity);
        let peak = reveal.advance(Duration::from_millis(280), false);
        assert!(peak.height_factor > 1.0 && (0.0..=1.0).contains(&peak.opacity));
        reveal.advance(Duration::from_secs(1), false);
        assert_eq!(reveal.take_event(), Some(FadeExpandEvent::Completed));
        reveal.set_visible(false, false);
        let tail = reveal.advance(Duration::from_millis(330), false);
        assert_eq!(tail.height_factor, 0.0);
        assert!(tail.retain_child && reveal.is_animating());
        assert!(!reveal.advance(Duration::ZERO, true).retain_child);
        assert_eq!(reveal.take_event(), Some(FadeExpandEvent::Dismissed));
        assert_eq!(reveal.take_event(), None);
    }

    #[test]
    fn controlled_fade_expand_keeps_state_and_blocks_exiting_content() {
        let mut transition = AppFadeExpandTransition::new(false, false);
        let child = View::button("expand:child", "Action", ButtonStyle::Filled);
        let size = Size::new(120.0, 80.0);
        let mut tree = UiTree::default();
        let mount = |tree: &mut UiTree, transition: &AppFadeExpandTransition| {
            tree.reconcile(View::group(
                "host",
                [transition.view("expand", child.clone(), size, false)],
            ))
            .unwrap();
            tree.layout(Size::new(120.0, 100.0), |_, _, _| Size::new(30.0, 18.0))
                .unwrap();
            tree.snapshot(0)
        };
        let hidden = mount(&mut tree, &transition);
        let child_id = hidden
            .nodes
            .iter()
            .find(|node| node.key == "expand:child")
            .unwrap()
            .id;
        assert!(
            !hidden
                .semantic_nodes()
                .any(|node| node.key == "expand:child")
        );
        transition.set_visible(true, false);
        assert!(transition.is_animating());
        let opening = transition.advance(Duration::from_millis(100), false);
        assert!(opening.opacity > 0.0 && opening.opacity < 1.0);
        let shown = mount(&mut tree, &transition);
        assert!(
            (shown
                .nodes
                .iter()
                .find(|node| node.key == "expand")
                .unwrap()
                .bounds
                .height
                - opening.height_factor as f32 * size.height)
                .abs()
                < 0.001
        );
        assert_eq!(
            shown
                .nodes
                .iter()
                .find(|node| node.key == "expand:child")
                .unwrap()
                .id,
            child_id
        );
        assert!(
            shown
                .semantic_nodes()
                .any(|node| node.key == "expand:child")
        );
        assert!(
            tree.input(Input::PointerButton {
                x: 10.0,
                y: 10.0,
                phase: Phase::Down
            })
            .is_none()
        );
        assert_eq!(
            tree.input(Input::PointerButton {
                x: 10.0,
                y: 10.0,
                phase: Phase::Up
            }),
            Some(Command::Click {
                key: "expand:child".into()
            })
        );
        let progress = transition.progress();
        transition.set_visible(false, false);
        assert_eq!(transition.progress(), progress);
        let redirected = transition.frame(false);
        assert!((redirected.height_factor - opening.height_factor).abs() < 1e-12);
        assert!((redirected.opacity - opening.opacity).abs() < 1e-12);
        let exiting = mount(&mut tree, &transition);
        assert!(
            !exiting
                .semantic_nodes()
                .any(|node| node.key == "expand:child")
        );
        assert!(
            !exiting
                .nodes
                .iter()
                .find(|node| node.key == "expand:child")
                .unwrap()
                .disabled
        );
        assert!(
            tree.input(Input::PointerButton {
                x: 10.0,
                y: 10.0,
                phase: Phase::Down
            })
            .is_none()
        );
        assert!(
            tree.input(Input::PointerButton {
                x: 10.0,
                y: 10.0,
                phase: Phase::Up
            })
            .is_none()
        );
        assert!(
            tree.input(Input::Key {
                key: KeyInput::Enter,
                shift: false,
                shortcut: false,
            })
            .is_none()
        );
        let partially_closed = transition.advance(Duration::from_millis(20), false);
        transition.set_visible(true, false);
        let reopened = transition.frame(false);
        assert!((reopened.height_factor - partially_closed.height_factor).abs() < 1e-12);
        assert!((reopened.opacity - partially_closed.opacity).abs() < 1e-12);
        transition.set_visible(false, false);
        transition.advance(Duration::from_millis(180), false);
        assert!(transition.is_animating());
        assert_eq!(transition.take_event(), None);
        transition.advance(Duration::from_millis(800), false);
        assert_eq!(transition.take_event(), Some(FadeExpandEvent::Dismissed));
        assert_eq!(transition.take_event(), None);
        let closed = mount(&mut tree, &transition);
        assert_eq!(
            closed
                .nodes
                .iter()
                .find(|node| node.key == "expand:child")
                .unwrap()
                .id,
            child_id
        );
        transition.set_visible(true, true);
        assert_eq!(transition.take_event(), Some(FadeExpandEvent::Completed));
        assert_eq!(transition.frame(true).height_factor, 1.0);
        transition.maintain_state = false;
        transition.set_visible(false, true);
        assert_eq!(transition.take_event(), Some(FadeExpandEvent::Dismissed));
        assert!(
            !mount(&mut tree, &transition)
                .nodes
                .iter()
                .any(|node| node.key == "expand:child")
        );

        let mut reference = AppFadeExpandTransition::new(false, false);
        reference.retarget = FadeExpandRetarget::FlutterDesignReference;
        reference.duration = Duration::from_millis(200);
        reference.reverse_duration = Duration::from_millis(200);
        reference.curve = AppMotionCurve::Cubic(0.215, 0.61, 0.355, 1.0);
        reference.reverse_curve = reference.curve;
        reference.set_visible(true, false);
        let before = reference.advance(Duration::from_millis(80), false);
        reference.set_visible(false, false);
        let after = reference.frame(false);
        assert!((before.height_factor - 0.7956845442205668).abs() < 0.00001);
        assert!((after.height_factor - 0.9159969091415405).abs() < 0.00001);
        assert_eq!(after.opacity, 0.0);
        assert!(after.ignores_pointer);

        let mut ordered = AppFadeExpandTransition::new(true, false);
        ordered.set_visible(false, false);
        let early = ordered.advance(Duration::from_millis(40), false);
        assert_eq!(early.height_factor, 1.0);
        assert!(early.opacity > 0.0 && early.opacity < 1.0);
        let late = ordered.advance(Duration::from_millis(100), false);
        assert!(
            (0.0..1.0).contains(&late.height_factor) && late.opacity < early.opacity,
            "after the fade lead, height and opacity both decrease"
        );
        ordered.advance(Duration::from_secs(1), false);
        assert_eq!(ordered.progress(), 0.0);
        ordered.set_visible(true, true);
        assert_eq!(ordered.take_event(), Some(FadeExpandEvent::Dismissed));
        assert_eq!(ordered.take_event(), Some(FadeExpandEvent::Completed));
        assert_eq!(ordered.take_event(), None);
    }
}

/// Local page switching keeps the stable surface and existing keyed children.
pub struct AppContentPageSwitcher;
impl AppContentPageSwitcher {
    pub fn opacity(progress: f64, reduce_motion: bool) -> f64 {
        AppFadeTransition::opacity(progress, AppMotionSpeed::Standard, reduce_motion)
    }
    pub fn duration(reduce_motion: bool) -> Duration {
        if reduce_motion {
            Duration::ZERO
        } else {
            APP_CONTENT_PAGE_TRANSITION_DURATION
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LocalPageLayer {
    pub key: String,
    pub opacity: f64,
    pub interactive: bool,
    pub current: bool,
}

// FlutterDesign app_content_page_switcher.dart uses one CurvedAnimation for
// both the 12 dp slide and the fade. A reversal keeps its curve until rest.
const CONTENT_DURATION: Duration = Duration::from_millis(220);

#[derive(Clone, Copy, Debug, PartialEq)]
enum PageProfile {
    Effects,
    Reference,
    FlutterDesign,
    ContentFade,
    LinearFade(Duration),
}

#[derive(Clone, Debug)]
enum PageFade {
    Content {
        position: Duration,
        duration: Duration,
        linear: bool,
        entering: bool,
        forward_curve: bool,
    },
    Effects(AppMotionController),
    Reference {
        from: f64,
        entering: bool,
        elapsed: Duration,
    },
}

impl PageFade {
    fn settled(profile: PageProfile, value: f64) -> Self {
        if matches!(profile, PageProfile::FlutterDesign | PageProfile::ContentFade | PageProfile::LinearFade(_)) {
            let duration = match profile {
                PageProfile::LinearFade(duration) => duration,
                _ => CONTENT_DURATION,
            };
            Self::Content {
                position: duration.mul_f64(value),
                duration,
                linear: matches!(profile, PageProfile::LinearFade(_)),
                entering: value == 1.0,
                forward_curve: value == 1.0,
            }
        } else if profile == PageProfile::Reference {
            Self::Reference {
                from: value,
                entering: value == 1.0,
                elapsed: Duration::MAX,
            }
        } else {
            Self::Effects(AppMotionController::new(
                AppMotionTokens::fade_for(AppMotionSpeed::Standard),
                value,
                false,
            ))
        }
    }

    fn opacity(&self) -> f64 {
        match self {
            Self::Effects(controller) => controller.channels().effects.value,
            Self::Content {
                position, duration, linear, forward_curve, ..
            } => {
                let progress = position.as_secs_f64() / duration.as_secs_f64();
                if *linear {
                    return progress;
                }
                let curve = if *forward_curve {
                    AppMotionCurve::Cubic(0.215, 0.61, 0.355, 1.0)
                } else {
                    AppMotionCurve::Cubic(0.55, 0.055, 0.675, 0.19)
                };
                flutter_route_curve(progress, curve)
            }
            Self::Reference {
                from,
                entering,
                elapsed,
            } => {
                let t = (elapsed.as_secs_f64() / APP_CONTENT_PAGE_REFERENCE_DURATION.as_secs_f64())
                    .min(1.0);
                if *entering {
                    from + (1.0 - from) * AppContentPageSwitcher::opacity(t, false)
                } else {
                    from * AppContentPageSwitcher::opacity(1.0 - t, false)
                }
            }
        }
    }

    fn redirect(&mut self, entering: bool) {
        let from = self.opacity();
        match self {
            Self::Effects(controller) => controller.animate_to(if entering { 1.0 } else { 0.0 }),
            Self::Content {
                position,
                entering: direction,
                forward_curve,
                duration,
                ..
            } => {
                if position.is_zero() || position == duration {
                    *forward_curve = entering;
                }
                *direction = entering;
            }
            Self::Reference { .. } => {
                *self = Self::Reference {
                    from,
                    entering,
                    elapsed: Duration::ZERO,
                };
            }
        }
    }

    fn moving(&self) -> bool {
        match self {
            Self::Effects(controller) => controller.is_animating(),
            Self::Content {
                position, duration, entering, ..
            } => {
                if *entering {
                    *position < *duration
                } else {
                    !position.is_zero()
                }
            }
            // Flutter's _InterpolationSimulation reports done strictly after
            // its duration. The exact endpoint is still a mounted frame.
            Self::Reference { elapsed, .. } => *elapsed <= APP_CONTENT_PAGE_REFERENCE_DURATION,
        }
    }

    fn advance(&mut self, delta: Duration) {
        match self {
            Self::Effects(controller) => {
                controller.advance(delta);
            }
            Self::Content {
                position, duration, entering, ..
            } => {
                *position = if *entering {
                    position.saturating_add(delta).min(*duration)
                } else {
                    position.saturating_sub(delta)
                };
            }
            Self::Reference { elapsed, .. } => {
                *elapsed = elapsed.saturating_add(delta);
            }
        }
    }
}

/// Stateful page replacement inside one content slot. Only the current and
/// most recently replaced page can remain mounted during an interruption.
#[derive(Clone, Debug)]
pub struct AppLocalPageSwitcher {
    current: Option<String>,
    incoming: PageFade,
    outgoing: Option<(String, PageFade)>,
    profile: PageProfile,
}

impl AppLocalPageSwitcher {
    pub fn new(initial: Option<String>, reduce_motion: bool) -> Self {
        Self::with_profile(initial, reduce_motion, PageProfile::Effects, false)
    }

    /// The shared 220 ms slide and fade used by FlutterDesign content slots.
    pub fn flutter_design(initial: Option<String>, reduce_motion: bool) -> Self {
        Self::with_profile(initial, reduce_motion, PageProfile::FlutterDesign, false)
    }

    /// AnimatedSwitcher with matching cubic in/out curves and no spatial movement.
    pub fn content_fade() -> Self {
        Self::with_profile(None, false, PageProfile::ContentFade, false)
    }

    /// AnimatedSwitcher's default linear FadeTransition, with a caller-supplied duration.
    pub fn linear_fade(duration: Duration) -> Self {
        assert!(!duration.is_zero());
        Self::with_profile(None, false, PageProfile::LinearFade(duration), false)
    }

    /// The former 200 ms AnimatedSwitcher clock, for reference captures only.
    pub fn new_reference(initial: Option<String>, reduce_motion: bool) -> Self {
        Self::with_profile(initial, reduce_motion, PageProfile::Reference, false)
    }

    pub fn animated_initial(initial: impl Into<String>, reduce_motion: bool) -> Self {
        Self::with_profile(
            Some(initial.into()),
            reduce_motion,
            PageProfile::Effects,
            true,
        )
    }

    fn with_profile(
        initial: Option<String>,
        reduced: bool,
        profile: PageProfile,
        animate: bool,
    ) -> Self {
        let mut incoming = PageFade::settled(profile, 1.0);
        if animate && !reduced {
            incoming = PageFade::settled(profile, 0.0);
            incoming.redirect(true);
        }
        Self {
            current: initial,
            incoming,
            outgoing: None,
            profile,
        }
    }

    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    pub fn outgoing(&self) -> Option<&str> {
        self.outgoing.as_ref().map(|(key, _)| key.as_str())
    }

    pub fn is_animating(&self) -> bool {
        self.incoming.moving()
            || self
                .outgoing
                .as_ref()
                .is_some_and(|(_, fade)| fade.moving())
    }

    pub fn set_reduce_motion(&mut self, reduce_motion: bool) {
        if reduce_motion && self.is_animating() {
            self.incoming = PageFade::settled(self.profile, 1.0);
            self.outgoing = None;
        }
    }

    pub fn select(&mut self, next: impl Into<String>, reduce_motion: bool) -> bool {
        let next = next.into();
        if self.current.as_ref() == Some(&next) {
            self.set_reduce_motion(reduce_motion);
            return false;
        }
        let previous = self.current.replace(next);
        if let Some(previous) = previous
            && !reduce_motion
        {
            let mut incoming = self
                .outgoing
                .take()
                .filter(|(key, _)| Some(key) == self.current.as_ref())
                .map_or_else(|| PageFade::settled(self.profile, 0.0), |(_, fade)| fade);
            incoming.redirect(true);
            let mut leaving = std::mem::replace(&mut self.incoming, incoming);
            leaving.redirect(false);
            self.outgoing = leaving.moving().then_some((previous, leaving));
        } else {
            self.incoming = PageFade::settled(self.profile, 1.0);
            self.outgoing = None;
        }
        true
    }

    pub fn advance(&mut self, elapsed: Duration) -> bool {
        self.incoming.advance(elapsed);
        if let Some((_, leaving)) = &mut self.outgoing {
            leaving.advance(elapsed);
            if !leaving.moving() {
                self.outgoing = None;
            }
        }
        self.is_animating()
    }

    pub fn layers(&self) -> Vec<LocalPageLayer> {
        let Some(current) = &self.current else {
            return Vec::new();
        };
        let mut layers = Vec::with_capacity(2);
        if let Some((key, fade)) = &self.outgoing {
            layers.push(LocalPageLayer {
                key: key.clone(),
                opacity: fade.opacity(),
                interactive: false,
                current: false,
            });
        }
        layers.push(LocalPageLayer {
            key: current.clone(),
            opacity: self.incoming.opacity(),
            interactive: true,
            current: true,
        });
        layers
    }

    /// Stack the outgoing and current children in one cell so both participate
    /// in sizing. Flutter AnimatedSwitcher.defaultLayoutBuilder behaves this way.
    /// https://github.com/flutter/flutter/blob/master/packages/flutter/lib/src/widgets/animated_switcher.dart
    pub fn intrinsic_view(&self, key: &str, width: f32, mut page: impl FnMut(&str) -> View) -> View {
        let layers = self.layers().into_iter().map(|layer| {
            let mut child = page(&layer.key);
            child.layout.grid_cell = Some((1, 1));
            let alpha = (layer.opacity.clamp(0.0, 1.0) * 255.0).round() / 255.0;
            if alpha < 1.0 {
                child = child.with_opacity(alpha as f32);
            }
            if !layer.interactive {
                child = child.with_input_excluded().with_semantics_excluded();
            } else if alpha == 0.0 {
                child = child.with_semantics_excluded();
            }
            child
        });
        View::group(key, layers).with_layout(Layout {
            direction: ui_core::Direction::Grid,
            width: Some(width),
            ..Layout::default()
        })
    }

    /// Render both keys in a fixed slot without fading the parent shell.
    pub fn view(&self, key: &str, viewport: Size, mut page: impl FnMut(&str) -> View) -> View {
        let layers = self.layers().into_iter().map(|layer| {
            let mut content = page(&layer.key);
            content.layout.width = Some(viewport.width);
            content.layout.height = Some(viewport.height);
            content.layout.absolute = Some(AbsolutePosition::default());
            let opacity = (layer.opacity.clamp(0.0, 1.0) * 255.0).round() / 255.0;
            let mut view =
                View::group(format!("{key}.page.{}", layer.key), [content]).with_layout(Layout {
                    width: Some(viewport.width),
                    height: Some(viewport.height),
                    absolute: Some(AbsolutePosition::default()),
                    ..Layout::default()
                });
            if self.profile == PageProfile::FlutterDesign {
                view = view.with_visual_offset((12.0 * (1.0 - layer.opacity)) as f32, 0.0);
            }
            // RenderAnimatedOpacity paints the settled child directly. A redundant
            // layer introduces an additional rounding step on antialiased edges.
            if opacity < 1.0 {
                // The slot clips its children. The opacity layer itself uses
                // the painted content, which may occupy only part of the slot.
                view = view.with_opacity(opacity as f32);
            }
            if !layer.interactive {
                view = view.with_input_excluded().with_semantics_excluded();
            } else if opacity == 0.0 {
                view = view.with_semantics_excluded();
            }
            view
        });
        View::group(key, layers)
            .with_layout(Layout {
                width: Some(viewport.width),
                height: Some(viewport.height),
                ..Layout::default()
            })
            .with_clip_radii(CornerRadii::default())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageTransitionFrame {
    pub offset_x: f64,
    pub opacity: f64,
}

fn emphasized_with(t: f64, cubic: fn(f64, f64, f64, f64, f64) -> f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    let (mx, my) = (0.166666, 0.4);
    if t < mx {
        cubic(t / mx, 0.05 / mx, 0.0, 0.133333 / mx, 0.06 / my) * my
    } else {
        cubic(
            (t - mx) / (1.0 - mx),
            (0.208333 - mx) / (1.0 - mx),
            (0.82 - my) / (1.0 - my),
            (0.25 - mx) / (1.0 - mx),
            1.0,
        ) * (1.0 - my)
            + my
    }
}
pub(super) fn flutter_route_curve(t: f64, curve: AppMotionCurve) -> f64 {
    match curve {
        AppMotionCurve::Cubic(x1, y1, x2, y2) => {
            super::routes::flutter_route_cubic(t, x1, y1, x2, y2)
        }
        _ => curve.transform(t),
    }
}
fn flutter_route_interval(t: f64, begin: f64, end: f64, curve: AppMotionCurve) -> f64 {
    flutter_route_curve(((t - begin) / (end - begin)).clamp(0.0, 1.0), curve)
}
/// Stateful Expressive route. A change of direction retargets both channels
/// without sampling the opposite end of a second curve.
#[derive(Clone, Debug)]
pub struct AppRouteMotion(super::AppMotionEffectController);

impl AppRouteMotion {
    fn values(t: f64) -> super::AppMotionValues {
        super::AppMotionValues {
            offset: (t, 0.0),
            opacity: t,
            ..Default::default()
        }
    }

    pub fn new(initial: f64, target: f64) -> Self {
        let mut spring = Self(super::AppMotionEffectController::new(
            Self::values(initial),
            false,
        ));
        spring.retarget(target);
        spring
    }

    pub fn retarget(&mut self, target: f64) {
        self.0.animate_to(Self::values(target), None, None, None);
    }

    pub fn advance(&mut self, elapsed: Duration) {
        self.0.advance(elapsed);
    }

    pub fn frame(&self, travel: f64, outgoing: bool) -> PageTransitionFrame {
        let value = self.0.value();
        PageTransitionFrame {
            offset_x: travel
                * (if outgoing {
                    -value.offset.0
                } else {
                    1.0 - value.offset.0
                }),
            opacity: if outgoing {
                1.0 - value.paint_opacity()
            } else {
                value.paint_opacity()
            },
        }
    }

    pub fn is_animating(&self) -> bool {
        self.0.is_animating()
    }

    pub fn set_reduce_motion(&mut self, reduced: bool) {
        self.0.set_reduce_motion(reduced);
    }

    /// Build from the unbounded position and bounded opacity. The host owns
    /// route lifetime and forwards real elapsed time through `advance`.
    pub fn view(&self, child: View, builder: impl FnOnce(f64, f64, View) -> View) -> View {
        let value = self.0.value();
        builder(value.offset.0, value.paint_opacity(), child)
    }

    fn sample(progress: f64, reverse: bool, travel: f64, outgoing: bool) -> PageTransitionFrame {
        let t = progress.clamp(0.0, 1.0);
        let target = if reverse { 0.0 } else { 1.0 };
        let mut spring = Self::new(if t == target { target } else { 1.0 - target }, target);
        let elapsed = if reverse { 1.0 - t } else { t };
        spring.advance(AppMotionTokens::DEFAULT_SPATIAL_DURATION.mul_f64(elapsed));
        spring.frame(travel, outgoing)
    }
}

/// The input progress is the route animation's current value (decreasing on pop).
pub fn independent_page_transition(
    progress: f64,
    width: f64,
    dpr: f64,
    reverse: bool,
    outgoing: bool,
    reduce_motion: bool,
) -> PageTransitionFrame {
    independent_page_transition_mode(
        progress,
        width,
        dpr,
        reverse,
        outgoing,
        reduce_motion,
        false,
        reverse,
    )
}

/// Historical FlutterDesign route profile for reference captures.
pub fn independent_page_transition_reference(
    progress: f64,
    width: f64,
    dpr: f64,
    reverse: bool,
    outgoing: bool,
    reduce_motion: bool,
) -> PageTransitionFrame {
    independent_page_transition_mode(
        progress,
        width,
        dpr,
        reverse,
        outgoing,
        reduce_motion,
        true,
        reverse,
    )
}

#[doc(hidden)]
pub fn independent_page_transition_mode(
    progress: f64,
    width: f64,
    dpr: f64,
    _reverse: bool,
    outgoing: bool,
    reduce_motion: bool,
    reference: bool,
    motion_reverse: bool,
) -> PageTransitionFrame {
    if reduce_motion {
        return PageTransitionFrame {
            offset_x: 0.0,
            opacity: 1.0,
        };
    }
    if !reference {
        return AppRouteMotion::sample(
            progress,
            motion_reverse,
            width * INDEPENDENT_PAGE_TRAVEL_FRACTION,
            outgoing,
        );
    }
    let out_cubic = AppMotionCurve::Cubic(0.215, 0.61, 0.355, 1.0);
    let in_cubic = AppMotionCurve::Cubic(0.55, 0.055, 0.675, 0.19);
    let out_sine = AppMotionCurve::Cubic(0.39, 0.575, 0.565, 1.0);
    let t = progress.clamp(0.0, 1.0);
    let fade_reverse = motion_reverse;
    let (position, opacity) = if outgoing {
        let motion = if motion_reverse {
            flutter_route_curve(t, in_cubic)
        } else {
            emphasized_with(t, super::routes::flutter_route_cubic)
        };
        let fade = if fade_reverse {
            flutter_route_interval(t, 0.0, 0.85, in_cubic)
        } else {
            flutter_route_interval(t, 0.0, 0.58, out_cubic)
        };
        (-INDEPENDENT_PAGE_TRAVEL_FRACTION * motion, 1.0 - fade)
    } else {
        let motion = if motion_reverse {
            flutter_route_interval(t, 0.78, 1.0, out_sine)
        } else {
            emphasized_with(t, super::routes::flutter_route_cubic)
        };
        let fade = if fade_reverse {
            flutter_route_interval(t, 0.74, 1.0, out_sine)
        } else {
            flutter_route_interval(t, 0.0, 0.85, out_cubic)
        };
        (INDEPENDENT_PAGE_TRAVEL_FRACTION * (1.0 - motion), fade)
    };
    PageTransitionFrame {
        offset_x: if reference {
            snap_to_device_pixel(position * width, dpr)
        } else {
            position * width
        },
        opacity,
    }
}

/// `origin_left` is the pane's current global left edge, if migrating from/to wide.
pub fn master_detail_route_transition(
    progress: f64,
    width: f64,
    dpr: f64,
    origin_left: Option<f64>,
    reverse: bool,
    reduce_motion: bool,
) -> PageTransitionFrame {
    master_detail_route_transition_mode(
        progress,
        width,
        dpr,
        origin_left,
        reverse,
        reduce_motion,
        false,
    )
}

/// Historical master-detail route motion for reference captures.
pub fn master_detail_route_transition_reference(
    progress: f64,
    width: f64,
    dpr: f64,
    origin_left: Option<f64>,
    reverse: bool,
    reduce_motion: bool,
) -> PageTransitionFrame {
    master_detail_route_transition_mode(
        progress,
        width,
        dpr,
        origin_left,
        reverse,
        reduce_motion,
        true,
    )
}

#[doc(hidden)]
pub fn master_detail_route_transition_mode(
    progress: f64,
    width: f64,
    dpr: f64,
    origin_left: Option<f64>,
    reverse: bool,
    reduce_motion: bool,
    reference: bool,
) -> PageTransitionFrame {
    if reduce_motion {
        return PageTransitionFrame {
            offset_x: 0.0,
            opacity: 1.0,
        };
    }
    if !reference {
        let travel = origin_left.unwrap_or(if width.is_finite() {
            width * INDEPENDENT_PAGE_TRAVEL_FRACTION
        } else {
            0.0
        });
        return AppRouteMotion::sample(progress, reverse, travel, false);
    }
    let t = progress.clamp(0.0, 1.0);
    let out = AppMotionCurve::Cubic(0.215, 0.61, 0.355, 1.0);
    let motion = if reverse {
        flutter_route_curve(t, out)
    } else {
        emphasized_with(t, super::routes::flutter_route_cubic)
    };
    let opacity = if reverse {
        flutter_route_curve(t, AppMotionCurve::Cubic(0.55, 0.055, 0.675, 0.19))
    } else {
        flutter_route_interval(t, 0.0, 0.82, out)
    };
    let travel = origin_left.unwrap_or(if width.is_finite() {
        width * INDEPENDENT_PAGE_TRAVEL_FRACTION
    } else {
        0.0
    });
    PageTransitionFrame {
        offset_x: if reference {
            snap_to_device_pixel(travel * (1.0 - motion), dpr)
        } else {
            travel * (1.0 - motion)
        },
        opacity,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_page_switch_reverses_with_both_velocities_and_preserves_reference() {
        let mut pages = AppLocalPageSwitcher::new(Some("a".into()), false);
        pages.select("b", false);
        pages.advance(Duration::from_millis(70));
        let before = pages.layers();
        pages.select("a", false);
        let reversed = pages.layers();
        assert_eq!(reversed[0].opacity, before[1].opacity);
        assert_eq!(reversed[1].opacity, before[0].opacity);
        pages.advance(Duration::from_millis(1));
        let after = pages.layers();
        assert!(after[0].opacity > reversed[0].opacity);
        assert!(after[1].opacity < reversed[1].opacity);
        pages.advance(Duration::from_secs(1));
        assert_eq!(pages.layers().len(), 1);
        assert_eq!(pages.layers()[0].opacity, 1.0);
        let mut old = AppLocalPageSwitcher::new_reference(Some("a".into()), false);
        old.select("b", false);
        old.advance(Duration::from_millis(100));
        let midway = old.layers();
        assert_eq!(midway[0].opacity, midway[1].opacity);
        old.advance(Duration::from_millis(100));
        assert_eq!(old.layers()[0].opacity, 0.0);
        old.advance(Duration::from_millis(1));
        assert!(!old.is_animating());
        assert_eq!(old.layers().len(), 1);
    }

    #[test]
    fn local_page_switch_starts_from_the_visible_layer() {
        let mut pages = AppLocalPageSwitcher::new(Some("a".to_owned()), false);
        assert_eq!(pages.layers()[0].opacity, 1.0);
        assert!(pages.select("b", false));
        let start = pages.layers();
        assert_eq!(start.len(), 2);
        assert_eq!(start[0].key, "a");
        assert!(!start[0].interactive);
        assert_eq!((start[0].opacity, start[1].opacity), (1.0, 0.0));

        pages.advance(Duration::from_millis(100));
        let midway = pages.layers();
        assert!((midway[0].opacity + midway[1].opacity - 1.0).abs() < 1e-9);
        assert!(midway[1].opacity > 0.5);
        let visible_b = midway[1].opacity;

        assert!(pages.select("c", false));
        let switched = pages.layers();
        assert_eq!(switched[0].key, "b");
        assert!((switched[0].opacity - visible_b).abs() < 1e-9);
        assert!(!pages.select("c", false));
        pages.advance(Duration::from_millis(200));
        assert!(pages.is_animating());
        pages.advance(Duration::from_millis(300));
        assert!(!pages.is_animating());
        assert_eq!(pages.layers().len(), 1);
    }

    #[test]
    fn local_page_switch_mounts_layers_without_moving_or_leaking_input() {
        use ui_core::{ButtonStyle, Command, UiTree};
        let mut pages = AppLocalPageSwitcher::new(Some("a".into()), false);
        let mut tree = UiTree::default();
        let size = Size::new(180.0, 90.0);
        let reconcile = |tree: &mut UiTree, pages: &AppLocalPageSwitcher| {
            tree.reconcile(pages.view("slot", size, |key| {
                View::button(format!("action:{key}"), key, ButtonStyle::Filled)
            }))
            .unwrap();
            tree.layout(size, |_, _, _| Size::new(36.0, 20.0)).unwrap();
            tree.snapshot(0)
        };
        let initial = reconcile(&mut tree, &pages);
        let a = initial
            .nodes
            .iter()
            .find(|node| node.key == "action:a")
            .unwrap();
        tree.focus("action:a").unwrap();
        assert!(pages.select("b", false));
        pages.advance(Duration::from_millis(50));
        let transition = reconcile(&mut tree, &pages);
        let leaving = transition
            .nodes
            .iter()
            .find(|node| node.key == "action:a")
            .unwrap();
        let incoming = transition
            .nodes
            .iter()
            .find(|node| node.key == "action:b")
            .unwrap();
        assert_eq!(leaving.id, a.id);
        assert_eq!(leaving.bounds, a.bounds);
        assert_eq!(incoming.bounds, a.bounds);
        assert!(!leaving.disabled);
        assert!(!leaving.focused);
        assert!(tree.action_click("action:a").is_err());
        assert_eq!(
            tree.action_click("action:b").unwrap(),
            Some(Command::Click {
                key: "action:b".into()
            })
        );
        assert!(
            !transition
                .semantic_nodes()
                .any(|node| node.key == "action:a")
        );

        let before = pages.layers();
        assert!(pages.select("a", false));
        let reverse = reconcile(&mut tree, &pages);
        assert_eq!(
            reverse
                .nodes
                .iter()
                .find(|node| node.key == "action:a")
                .unwrap()
                .id,
            a.id,
        );
        assert!((pages.layers()[1].opacity - before[0].opacity).abs() < 1e-9);
        assert!((pages.layers()[0].opacity - before[1].opacity).abs() < 1e-9);
    }

    #[test]
    fn reduced_motion_and_first_mount_do_not_animate() {
        let mut pages = AppLocalPageSwitcher::new(None, false);
        assert!(pages.select("a", false));
        assert!(!pages.is_animating());
        assert!(pages.select("b", true));
        assert!(!pages.is_animating());
        assert_eq!(pages.layers().len(), 1);
        assert_eq!(pages.current(), Some("b"));

        let mut initial = AppLocalPageSwitcher::animated_initial("initial", false);
        assert!(initial.is_animating());
        assert_eq!(initial.layers()[0].opacity, 0.0);
        initial.advance(Duration::from_millis(50));
        assert!(initial.layers()[0].opacity > 0.0);
        initial.set_reduce_motion(true);
        assert!(!initial.is_animating());
        assert_eq!(initial.layers()[0].opacity, 1.0);
    }
}
