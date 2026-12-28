//! Motion models adapted from FlutterDesign. Source: `lib/src/motion/` in
//! <https://github.com/nekobyran/flutter-design> (Apache-2.0), plus the newer
//! `verification/nav-motion-rebased` tree for speed and spring-curve APIs.
//! Models are independent of a renderer: the host owns the child identity,
//! schedules frames and paints the returned values.

mod animate;
mod effect_text;
pub use animate::{
    AppAnimate, AppAnimateAlignment, AppAnimateEffect, AppAnimateFrame, AppAnimateMode,
    AppAnimateSide, AppAnimateTiming, AppAnimateTrigger,
};
mod effects;
mod routes;
mod scene_demo;
pub use scene_demo::AppMotionSceneDemo;
mod transitions;

pub use effects::*;
pub(crate) use routes::flutter_route_cubic as flutter_cubic;
pub use routes::*;
pub use transitions::*;
pub(crate) use ui_core::motion::sample_spring;

use std::time::Duration;

/// A confirmed Material tap expands from the pointer toward the target center.
pub(crate) fn confirmed_ripple(
    position: ui_render::Point,
    elapsed: f64,
    width: f64,
    height: f64,
) -> Option<ui_core::model::InkRippleFrame> {
    use ui_core::model::InkRippleFrame;
    use ui_render::Point;

    if elapsed <= 0.0 {
        return None;
    }
    let center = Point::new(width / 2.0, height / 2.0);
    let t = flutter_cubic((elapsed / 0.225).min(1.0), 0.25, 0.1, 0.25, 1.0);
    let target = width.hypot(height) / 2.0;
    Some(InkRippleFrame {
        center: [
            position.x + (center.x - position.x) * t,
            position.y + (center.y - position.y) * t,
        ],
        radius: target * 0.3 + (target * 0.7 + 5.0) * t,
        opacity: (elapsed / 0.075).min(1.0) * (1.0 - ((elapsed - 0.225) / 0.15).max(0.0)),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppMotionSpeed {
    Fast,
    #[default]
    Standard,
    Slow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppMotionRole {
    #[default]
    Spatial,
    Effects,
}

impl AppMotionSpeed {
    /// Spatial stiffness from AndroidX ExpressiveMotionTokens 41.1.19.
    pub const fn spatial_stiffness(self) -> f64 {
        match self {
            Self::Fast => ui_core::motion::FAST_SPATIAL_STIFFNESS,
            Self::Standard => ui_core::motion::STANDARD_SPATIAL_STIFFNESS,
            Self::Slow => 200.0,
        }
    }
    /// Spatial damping ratio from AndroidX ExpressiveMotionTokens 41.1.19.
    pub const fn spatial_damping_ratio(self) -> f64 {
        match self {
            Self::Fast => ui_core::motion::FAST_SPATIAL_DAMPING,
            Self::Standard | Self::Slow => ui_core::motion::STANDARD_SPATIAL_DAMPING,
        }
    }
    /// Effects stiffness from AndroidX ExpressiveMotionTokens 41.1.19.
    pub const fn effects_stiffness(self) -> f64 {
        match self {
            Self::Fast => ui_core::motion::FAST_EFFECTS_STIFFNESS,
            Self::Standard => ui_core::motion::STANDARD_EFFECTS_STIFFNESS,
            Self::Slow => 800.0,
        }
    }
    /// Effects use critical damping so opacity and color never overshoot.
    pub const fn effects_damping_ratio(self) -> f64 {
        ui_core::motion::EFFECTS_DAMPING
    }
    pub const fn stiffness(self) -> f64 {
        self.spatial_stiffness()
    }
    pub const fn damping_ratio(self) -> f64 {
        self.spatial_damping_ratio()
    }
    /// Nominal physical convergence window for Effects at 1e-4 tolerance.
    pub const fn fade_duration(self) -> Duration {
        Duration::from_millis(match self {
            Self::Fast => 200,
            Self::Standard => 300,
            Self::Slow => 420,
        })
    }
    /// Nominal physical convergence window for Spatial at 1e-4 tolerance.
    /// The spring controller settles from its actual state instead of forcing
    /// completion at this duration.
    pub const fn spatial_duration(self) -> Duration {
        match self {
            Self::Fast => Duration::from_millis(580),
            Self::Standard => AppMotionTokens::DEFAULT_SPATIAL_DURATION,
            Self::Slow => Duration::from_millis(890),
        }
    }
    pub const fn stiffness_for(self, role: AppMotionRole) -> f64 {
        match role {
            AppMotionRole::Spatial => self.spatial_stiffness(),
            AppMotionRole::Effects => self.effects_stiffness(),
        }
    }
    pub const fn damping_ratio_for(self, role: AppMotionRole) -> f64 {
        match role {
            AppMotionRole::Spatial => self.spatial_damping_ratio(),
            AppMotionRole::Effects => self.effects_damping_ratio(),
        }
    }
    pub const fn duration_for(self, role: AppMotionRole) -> Duration {
        match role {
            AppMotionRole::Spatial => self.spatial_duration(),
            AppMotionRole::Effects => self.fade_duration(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AppMotionCurve {
    Spring {
        duration: Duration,
        stiffness: f64,
        damping_ratio: f64,
    },
    Cubic(f64, f64, f64, f64),
}

impl AppMotionCurve {
    pub fn transform(self, t: f64) -> f64 {
        let t = t.clamp(0.0, 1.0);
        if t == 0.0 || t == 1.0 {
            return t;
        }
        match self {
            Self::Spring {
                duration,
                stiffness,
                damping_ratio,
            } => {
                // Expressive tokens use a convergence window equal to the
                // analytic settle time. Historical reference specs may use a
                // shorter explicit window, which must still finish on time.
                let seconds = duration.as_secs_f64();
                let (position, _) =
                    sample_spring(0.0, 1.0, 0.0, stiffness, damping_ratio, t * seconds);
                position
            }
            // A linear timeline drives stagger intervals directly. Avoid
            // introducing a second cubic inversion tolerance into its clock.
            Self::Cubic(0., 0., 1., 1.) => t,
            Self::Cubic(x1, y1, x2, y2) => flutter_cubic(t, x1, y1, x2, y2),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppMotionSpec {
    pub duration: Duration,
    pub curve: AppMotionCurve,
    pub reverse_duration: Option<Duration>,
    pub reverse_curve: Option<AppMotionCurve>,
    pub max_frame_delta: Duration,
    pub fixed_step: Duration,
}

impl AppMotionSpec {
    pub const fn new(duration: Duration, curve: AppMotionCurve) -> Self {
        Self {
            duration,
            curve,
            reverse_duration: None,
            reverse_curve: None,
            max_frame_delta: Duration::from_millis(34),
            fixed_step: Duration::from_micros(8333),
        }
    }
    pub const fn duration_for(self, reverse: bool, reduce_motion: bool) -> Duration {
        if reduce_motion {
            Duration::ZERO
        } else if reverse {
            match self.reverse_duration {
                Some(duration) => duration,
                None => self.duration,
            }
        } else {
            self.duration
        }
    }
    pub const fn curve_for(self, reverse: bool) -> AppMotionCurve {
        if reverse {
            match self.reverse_curve {
                Some(curve) => curve,
                None => self.curve,
            }
        } else {
            self.curve
        }
    }
    pub const fn with_reverse(mut self, duration: Duration, curve: Option<AppMotionCurve>) -> Self {
        self.reverse_duration = Some(duration);
        self.reverse_curve = curve;
        self
    }
}

pub struct AppMotionTokens;

impl AppMotionTokens {
    /// Legacy FlutterDesign reference transition. Keep it for reference-mode
    /// parity; it is not the default physical spring.
    pub const REFERENCE_SPATIAL_DURATION: Duration = Duration::from_millis(420);
    pub const LEGACY_REFERENCE_SPATIAL_CURVE: AppMotionCurve =
        AppMotionCurve::Cubic(0.2, 0.85, 0.24, 1.08);

    /// Nominal convergence window for the default underdamped spatial spring.
    pub const DEFAULT_SPATIAL_DURATION: Duration = Duration::from_millis(650);
    /// Default spatial response: stiffness 380, damping ratio 0.8.
    pub const DEFAULT_SPATIAL_CURVE: AppMotionCurve = AppMotionCurve::Spring {
        duration: Self::DEFAULT_SPATIAL_DURATION,
        stiffness: ui_core::motion::STANDARD_SPATIAL_STIFFNESS,
        damping_ratio: ui_core::motion::STANDARD_SPATIAL_DAMPING,
    };
    pub const NAVIGATION_MOVE_CURVE: AppMotionCurve = Self::DEFAULT_SPATIAL_CURVE;
    pub const GRID_REFLOW_DURATION: Duration = Self::DEFAULT_SPATIAL_DURATION;
    pub fn for_role(role: AppMotionRole, speed: AppMotionSpeed) -> AppMotionSpec {
        match role {
            AppMotionRole::Spatial => Self::spatial_for(speed),
            AppMotionRole::Effects => Self::fade_for(speed),
        }
    }
    pub const fn fade_for(speed: AppMotionSpeed) -> AppMotionSpec {
        let duration = speed.fade_duration();
        AppMotionSpec::new(
            duration,
            AppMotionCurve::Spring {
                duration,
                stiffness: speed.effects_stiffness(),
                damping_ratio: speed.effects_damping_ratio(),
            },
        )
    }
    pub const fn spatial_for(speed: AppMotionSpeed) -> AppMotionSpec {
        let duration = speed.spatial_duration();
        AppMotionSpec::new(
            duration,
            AppMotionCurve::Spring {
                duration,
                stiffness: speed.spatial_stiffness(),
                damping_ratio: speed.spatial_damping_ratio(),
            },
        )
    }
    pub const fn grid_reflow() -> AppMotionSpec {
        Self::spatial_for(AppMotionSpeed::Standard)
    }
    pub const fn desktop_material() -> AppMotionSpec {
        Self::fade_for(AppMotionSpeed::Standard)
    }
    pub const fn reference_desktop_material() -> AppMotionSpec {
        AppMotionSpec::new(
            Duration::from_millis(240),
            AppMotionCurve::Cubic(0.2, 0.0, 0.0, 1.0),
        )
    }
    pub const fn navigation_indicator() -> AppMotionSpec {
        Self::spatial_for(AppMotionSpeed::Standard)
    }
    pub const fn navigation_content() -> AppMotionSpec {
        Self::spatial_for(AppMotionSpeed::Standard)
    }
    pub const fn navigation_sidebar() -> AppMotionSpec {
        Self::spatial_for(AppMotionSpeed::Standard)
    }
    pub const fn connected_modal() -> AppMotionSpec {
        Self::spatial_for(AppMotionSpeed::Standard)
    }
    pub const fn dock_launcher() -> AppMotionSpec {
        Self::spatial_for(AppMotionSpeed::Standard)
    }
    pub const fn workspace_morph() -> AppMotionSpec {
        Self::spatial_for(AppMotionSpeed::Standard)
    }
    pub const fn staggered_content() -> AppMotionSpec {
        Self::spatial_for(AppMotionSpeed::Standard)
    }
    pub const fn wallpaper_crossfade() -> AppMotionSpec {
        Self::spatial_for(AppMotionSpeed::Standard)
    }
    pub const fn detachable_transition() -> AppMotionSpec {
        Self::spatial_for(AppMotionSpeed::Standard)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MorphProgress {
    pub value: f64,
    pub velocity: f64,
}
impl MorphProgress {
    pub fn clamped(self) -> f64 {
        self.value.clamp(0.0, 1.0)
    }
    /// Spatial interpolation retains underdamped travel beyond either endpoint.
    pub fn lerp(self, begin: f64, end: f64) -> f64 {
        begin + (end - begin) * self.value
    }

    /// Paint-only interpolation for opacity, blur or other bounded values.
    pub fn lerp_bounded(self, begin: f64, end: f64) -> f64 {
        begin + (end - begin) * self.clamped()
    }

    pub fn lerp_offset(self, begin: (f64, f64), end: (f64, f64)) -> (f64, f64) {
        (self.lerp(begin.0, end.0), self.lerp(begin.1, end.1))
    }
    pub fn retarget(self, _target: f64) -> Self {
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppMotionChannels {
    pub spatial: MorphProgress,
    pub effects: MorphProgress,
}
impl AppMotionChannels {
    pub const fn linked(progress: MorphProgress) -> Self {
        Self {
            spatial: progress,
            effects: progress,
        }
    }
}

/// Transition controller with bounded targets and free spatial travel. Retargeting
/// starts from the visible value and retains velocity on physical spring paths.
#[derive(Debug, Clone)]
pub struct AppMotionController {
    pub spec: AppMotionSpec,
    start: f64,
    target: f64,
    value: f64,
    velocity: f64,
    elapsed: Duration,
    duration: Duration,
    reverse: bool,
    reduce_motion: bool,
    animating: bool,
}
impl AppMotionController {
    pub fn new(spec: AppMotionSpec, initial: f64, reduce_motion: bool) -> Self {
        let value = initial.clamp(0.0, 1.0);
        Self {
            spec,
            start: value,
            target: value,
            value,
            velocity: 0.0,
            elapsed: Duration::ZERO,
            duration: Duration::ZERO,
            reverse: false,
            reduce_motion,
            animating: false,
        }
    }
    pub fn progress(&self) -> MorphProgress {
        MorphProgress {
            value: self.value,
            velocity: self.velocity,
        }
    }
    pub fn channels(&self) -> AppMotionChannels {
        AppMotionChannels {
            spatial: self.progress(),
            effects: MorphProgress {
                value: self.value.clamp(0.0, 1.0),
                velocity: if self.value <= 0.0 && self.velocity < 0.0
                    || self.value >= 1.0 && self.velocity > 0.0
                {
                    0.0
                } else {
                    self.velocity
                },
            },
        }
    }
    pub fn is_animating(&self) -> bool {
        self.animating
    }
    /// Diagnostic state snapshot for convergence investigations.
    #[doc(hidden)]
    pub fn probe(&self) -> (f64, f64, Duration, Duration) {
        (self.value, self.velocity, self.elapsed, self.duration)
    }
    pub fn set_reduce_motion(&mut self, reduce_motion: bool) {
        self.reduce_motion = reduce_motion;
        if reduce_motion && self.animating {
            self.jump_position(self.target);
        }
    }
    pub fn animate_to(&mut self, target: f64) {
        self.animate_position(target.clamp(0.0, 1.0));
    }
    /// Physical coordinates keep velocity in logical pixels per second across retargets.
    pub(crate) fn animate_position(&mut self, target: f64) {
        if self.reduce_motion || (target == self.value && self.velocity == 0.0) {
            self.jump_position(target);
            return;
        }
        self.start = self.value;
        self.target = target;
        self.reverse = target < self.value;
        self.duration = self.spec.duration_for(self.reverse, false);
        self.elapsed = Duration::ZERO;
        self.animating = !self.duration.is_zero();
        if !self.animating {
            self.jump_position(target);
        }
    }
    pub fn retarget(&mut self, target: f64) {
        self.animate_to(target);
    }
    pub fn jump_to(&mut self, target: f64) {
        self.jump_position(target.clamp(0.0, 1.0));
    }
    pub(crate) fn jump_position(&mut self, target: f64) {
        self.target = target;
        self.value = self.target;
        self.start = self.target;
        self.velocity = 0.0;
        self.animating = false;
        self.elapsed = Duration::ZERO;
    }
    /// A reference AnimatedContainer / ColorTween drives a normalized
    /// curve with its own duration. Unlike animateWith, a retarget starts
    /// another tween at the displayed value without inheriting velocity.
    pub(crate) fn advance_reference_tween(&mut self, elapsed: Duration) {
        if !self.animating {
            return;
        }
        self.elapsed = self.elapsed.saturating_add(elapsed);
        if self.elapsed >= self.duration {
            self.jump_position(self.target);
            return;
        }
        let t = self.elapsed.as_secs_f64() / self.duration.as_secs_f64();
        let eased = self.spec.curve_for(self.reverse).transform(t);
        self.value = self.start + (self.target - self.start) * eased;
        self.velocity = 0.;
    }

    pub fn advance(&mut self, elapsed: Duration) -> MorphProgress {
        if !self.animating {
            return self.progress();
        }
        self.elapsed = self.elapsed.saturating_add(elapsed);
        match self.spec.curve_for(self.reverse) {
            AppMotionCurve::Spring {
                stiffness,
                damping_ratio,
                ..
            } if self.duration.as_secs_f64() + 1e-6 >= settle_seconds(stiffness, damping_ratio) => {
                let (position, velocity) = sample_spring(
                    self.value,
                    self.target,
                    self.velocity,
                    stiffness,
                    damping_ratio,
                    elapsed.as_secs_f64(),
                );
                if (self.target - position).abs() <= MOTION_DISTANCE_EPSILON
                    && velocity.abs() <= MOTION_VELOCITY_EPSILON
                {
                    self.value = self.target;
                    self.velocity = 0.0;
                    self.animating = false;
                } else {
                    self.value = position;
                    self.velocity = velocity;
                }
            }
            // Flutter animateTo maps a short window to the entire curve. A
            // reversal starts a new interpolation from the displayed value.
            curve => {
                let time = self.elapsed.as_secs_f64();
                let duration = self.duration.as_secs_f64();
                if time >= duration {
                    self.value = self.target;
                    self.velocity = 0.0;
                    self.animating = false;
                } else {
                    let start = self.start;
                    let distance = self.target - start;
                    let sample = |seconds: f64| {
                        start + distance * curve.transform((seconds / duration).clamp(0.0, 1.0))
                    };
                    self.value = sample(time);
                    self.velocity = (sample(time + 0.001) - sample(time - 0.001)) / 0.002;
                }
            }
        }
        self.progress()
    }
}

pub use ui_core::motion::{MOTION_DISTANCE_EPSILON, MOTION_VELOCITY_EPSILON};

/// Conservative physical settle time at 1e-4 displacement and velocity.
pub fn settle_seconds(stiffness: f64, damping_ratio: f64) -> f64 {
    if !(stiffness.is_finite()
        && stiffness > 0.0
        && damping_ratio.is_finite()
        && damping_ratio > 0.0)
    {
        return 0.0;
    }
    let omega = stiffness.sqrt();
    if damping_ratio < 1.0 {
        let alpha = damping_ratio * omega;
        let factor = 1.0 + damping_ratio / (1.0 - damping_ratio * damping_ratio).sqrt();
        (factor / MOTION_DISTANCE_EPSILON).ln() / alpha
    } else if damping_ratio == 1.0 {
        let mut low = 0.0;
        let mut high = 4.0 / omega;
        while (1.0 + omega * high) * (-omega * high).exp() > MOTION_DISTANCE_EPSILON {
            high *= 2.0;
        }
        for _ in 0..48 {
            let mid = (low + high) * 0.5;
            if (1.0 + omega * mid) * (-omega * mid).exp() > MOTION_DISTANCE_EPSILON {
                low = mid;
            } else {
                high = mid;
            }
        }
        high
    } else {
        let root = (damping_ratio * damping_ratio - 1.0).sqrt();
        let slower = omega * (damping_ratio - root);
        (4.0 / MOTION_DISTANCE_EPSILON).ln() / slower
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppMotionStepState {
    pub value: f64,
    pub velocity: f64,
    pub consumed: Duration,
    pub steps: usize,
}

pub fn advance_motion_step(
    spec: AppMotionSpec,
    mut value: f64,
    mut velocity: f64,
    target: f64,
    elapsed: Duration,
    stiffness: f64,
) -> AppMotionStepState {
    let consumed = elapsed.min(spec.max_frame_delta);
    let mut remaining = consumed;
    let mut steps = 0;
    while !remaining.is_zero() {
        let step = remaining.min(spec.fixed_step);
        if step.is_zero() {
            break;
        }
        let dt = step.as_secs_f64();
        velocity += (stiffness * (target - value) - 2.0 * stiffness.sqrt() * velocity) * dt;
        let next = value + velocity * dt;
        if target == value
            || target == next
            || (target - value).signum() != (target - next).signum()
        {
            value = target;
            velocity = 0.0;
        } else {
            value = next;
        }
        remaining -= step;
        steps += 1;
    }
    AppMotionStepState {
        value,
        velocity,
        consumed: consumed - remaining,
        steps,
    }
}

/// Generic semi-implicit spring step. Unlike the legacy critical-only helper,
/// this preserves spatial overshoot and uses the caller's damping ratio.
pub fn advance_spring_step(
    spec: AppMotionSpec,
    mut value: f64,
    mut velocity: f64,
    target: f64,
    elapsed: Duration,
    stiffness: f64,
    damping_ratio: f64,
) -> AppMotionStepState {
    let consumed = elapsed.min(spec.max_frame_delta);
    let mut remaining = consumed;
    let mut steps = 0;
    let damping = 2.0 * damping_ratio * stiffness.sqrt();
    while !remaining.is_zero() {
        let step = remaining.min(spec.fixed_step);
        if step.is_zero() {
            break;
        }
        let dt = step.as_secs_f64();
        velocity += (stiffness * (target - value) - damping * velocity) * dt;
        value += velocity * dt;
        if (target - value).abs() <= MOTION_DISTANCE_EPSILON
            && velocity.abs() <= MOTION_VELOCITY_EPSILON
        {
            value = target;
            velocity = 0.0;
        }
        remaining -= step;
        steps += 1;
    }
    AppMotionStepState {
        value,
        velocity,
        consumed: consumed - remaining,
        steps,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppMotionScene {
    ConnectedSurface,
    AdaptiveNavigation,
    DockLauncher,
    WindowWorkspace,
    ControlCenter,
    WallpaperCarousel,
    PageTab,
    DetachableSession,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppMotionSceneDefinition {
    pub scene: AppMotionScene,
    pub title: &'static str,
    pub spec: AppMotionSpec,
    pub enter_offset: (f64, f64),
    pub enter_scale: f64,
}

pub struct AppMotionScenes;
impl AppMotionScenes {
    pub const ALL: [AppMotionScene; 8] = [
        AppMotionScene::ConnectedSurface,
        AppMotionScene::AdaptiveNavigation,
        AppMotionScene::DockLauncher,
        AppMotionScene::WindowWorkspace,
        AppMotionScene::ControlCenter,
        AppMotionScene::WallpaperCarousel,
        AppMotionScene::PageTab,
        AppMotionScene::DetachableSession,
    ];

    pub fn of(scene: AppMotionScene) -> AppMotionSceneDefinition {
        use AppMotionScene::*;
        let (title, spec, offset, scale) = match scene {
            ConnectedSurface => (
                "Connected popup / menu / dialog",
                AppMotionTokens::connected_modal(),
                (0.0, 18.0),
                0.94,
            ),
            AdaptiveNavigation => (
                "Adaptive sidebar / bottom bar",
                AppMotionTokens::navigation_indicator(),
                (-18.0, 0.0),
                0.98,
            ),
            DockLauncher => (
                "Dock / launcher",
                AppMotionTokens::dock_launcher(),
                (0.0, 14.0),
                0.88,
            ),
            WindowWorkspace => (
                "Window / workspace",
                AppMotionTokens::workspace_morph(),
                (20.0, 12.0),
                0.92,
            ),
            ControlCenter => (
                "Settings / control center / OSD",
                AppMotionTokens::staggered_content(),
                (0.0, 20.0),
                0.96,
            ),
            WallpaperCarousel => (
                "Wallpaper / theme carousel",
                AppMotionTokens::wallpaper_crossfade(),
                (24.0, 0.0),
                1.03,
            ),
            PageTab => (
                "Page / tab / startup / loading",
                AppMotionTokens::navigation_content(),
                (18.0, 0.0),
                0.99,
            ),
            DetachableSession => (
                "Drag-out → reattach",
                AppMotionTokens::detachable_transition(),
                (30.0, -10.0),
                0.95,
            ),
        };
        AppMotionSceneDefinition {
            scene,
            title,
            spec,
            enter_offset: offset,
            enter_scale: scale,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn morph_progress_separates_spatial_overshoot_from_bounded_paint() {
        for (value, expected, paint) in [(1.25, 15.0, 14.0), (-0.25, 9.0, 10.0)] {
            let sample = MorphProgress {
                value,
                velocity: -2.0,
            };
            assert_eq!(sample.lerp(10.0, 14.0), expected);
            assert_eq!(sample.lerp_bounded(10.0, 14.0), paint);
            assert_eq!(
                sample.lerp_offset((10.0, 14.0), (14.0, 10.0)),
                (expected, 24.0 - expected)
            );
            assert_eq!(sample.retarget(0.0), sample);
        }
    }

    #[test]
    fn expressive_tokens_keep_role_parameters_and_reference_window() {
        assert_eq!(
            AppMotionSpeed::Fast.stiffness_for(AppMotionRole::Spatial),
            800.0
        );
        assert_eq!(
            AppMotionSpeed::Standard.stiffness_for(AppMotionRole::Spatial),
            380.0
        );
        assert_eq!(
            AppMotionSpeed::Slow.stiffness_for(AppMotionRole::Spatial),
            200.0
        );
        assert_eq!(
            AppMotionSpeed::Fast.stiffness_for(AppMotionRole::Effects),
            3800.0
        );
        assert_eq!(
            AppMotionSpeed::Standard.damping_ratio_for(AppMotionRole::Spatial),
            0.8
        );
        assert_eq!(
            AppMotionSpeed::Standard.damping_ratio_for(AppMotionRole::Effects),
            1.0
        );

        let spatial = AppMotionTokens::spatial_for(AppMotionSpeed::Standard);
        assert_eq!(spatial.duration, Duration::from_millis(650));
        assert!(spatial.curve.transform(0.4) > 1.0);
        let fade = AppMotionTokens::fade_for(AppMotionSpeed::Standard);
        let mut previous = 0.0;
        for step in 1..=100 {
            let value = fade.curve.transform(f64::from(step) / 100.0);
            assert!((0.0..=1.0).contains(&value) && value >= previous);
            previous = value;
        }
        let reference = AppMotionTokens::LEGACY_REFERENCE_SPATIAL_CURVE.transform(316.0 / 420.0);
        assert!((1.014..1.016).contains(&reference));
    }

    #[test]
    fn short_spatial_window_matches_flutter_reversal() {
        // Captured by test/longterm/short_spatial_window_test.dart against
        // FlutterDesign's active AppMotionController, with a 650 ms curve.
        let spec = AppMotionSpec::new(
            Duration::from_millis(200),
            AppMotionTokens::DEFAULT_SPATIAL_CURVE,
        )
        .with_reverse(Duration::from_millis(100), None);
        let mut controller = AppMotionController::new(spec, 0.0, false);
        controller.animate_to(1.0);
        for (index, (ms, value, velocity)) in [
            (40, 0.8180198464371542, 13.889351627562496),
            (40, 1.014931645176897, 0.1850864034499411),
            (20, 0.18469741664508343, -28.206541887163315),
            (20, -0.015154599204585839, -0.3830378292853931),
            (61, 0.0, 0.0),
        ]
        .into_iter()
        .enumerate()
        {
            if index == 2 {
                controller.retarget(0.0);
            }
            let spatial = controller.advance(Duration::from_millis(ms));
            let effects = controller.channels().effects;
            assert!(
                (spatial.value - value).abs() < 1e-12,
                "sample {index}: {spatial:?}"
            );
            assert!(
                (spatial.velocity - velocity).abs() < 1e-10,
                "sample {index}: {spatial:?}"
            );
            assert_eq!(effects.value, spatial.value.clamp(0.0, 1.0));
            assert_eq!(
                effects.velocity,
                if index == 1 || index == 3 {
                    0.0
                } else {
                    spatial.velocity
                }
            );
        }
        assert!(!controller.is_animating());
        controller.animate_to(1.0);
        controller.set_reduce_motion(true);
        assert_eq!(
            controller.progress(),
            MorphProgress {
                value: 1.0,
                velocity: 0.0
            }
        );
        assert!(!controller.is_animating());
    }

    #[test]
    fn short_spring_settles_and_same_frame_reversal_cancels() {
        let mut spatial = AppMotionController::new(
            AppMotionTokens::spatial_for(AppMotionSpeed::Standard),
            0.0,
            false,
        );
        spatial.animate_to(1.0);
        spatial.retarget(0.0);
        assert!(!spatial.is_animating());
        assert_eq!(spatial.progress(), MorphProgress::default());
        spatial.animate_to(0.000001);
        spatial.advance(Duration::from_millis(16));
        assert!(!spatial.is_animating());
        assert_eq!(spatial.progress().value, 0.000001);
    }

    #[test]
    fn spatial_controller_preserves_overshoot_and_retarget_velocity() {
        let mut spatial = AppMotionController::new(
            AppMotionTokens::spatial_for(AppMotionSpeed::Standard),
            0.0,
            false,
        );
        spatial.animate_to(1.0);
        let peak = spatial.advance(Duration::from_millis(280));
        assert!(peak.value > 1.0);
        assert!(peak.velocity.abs() > 0.0);
        spatial.retarget(0.0);
        assert_eq!(spatial.progress(), peak);
        let next = spatial.advance(Duration::from_millis(16));
        assert!(next.value < peak.value && next.value > 0.0);
        spatial.set_reduce_motion(true);
        assert_eq!(spatial.progress(), MorphProgress::default());
        assert!(!spatial.is_animating());

        let mut effects =
            AppMotionController::new(AppMotionTokens::fade_for(AppMotionSpeed::Fast), 1.0, false);
        effects.animate_to(0.0);
        for _ in 0..60 {
            effects.advance(Duration::from_millis(16));
            let bounded = effects.channels().effects;
            assert!((0.0..=1.0).contains(&bounded.value));
        }
        assert!(!effects.is_animating());
        assert_eq!(effects.progress().value, 0.0);
    }
}
