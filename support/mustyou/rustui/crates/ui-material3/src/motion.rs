//! Native Material interaction timelines shared by the desktop showcase and
//! custom painters. Durations and curves follow Flutter 3.47.8 Material:
//! `input_decorator.dart`, `widgets/toggleable.dart`, `ink_well.dart`,
//! `ink_ripple.dart`, and `segmented_button.dart`.

use std::{collections::BTreeMap, time::Duration};

use ui_core::model::InkRippleFrame;

const FAST_OUT_SLOW_IN: (f32, f32, f32, f32) = (0.4, 0.0, 0.2, 1.0);
const EASE_IN: (f32, f32, f32, f32) = (0.42, 0.0, 1.0, 1.0);
const EASE_OUT: (f32, f32, f32, f32) = (0.0, 0.0, 0.58, 1.0);
const EASE: (f32, f32, f32, f32) = (0.25, 0.1, 0.25, 1.0);

/// Curves used by Material's built-in control transitions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionCurve {
    Linear,
    FastOutSlowIn,
    EaseIn,
    EaseOut,
    Ease,
}

impl MotionCurve {
    fn sample(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::FastOutSlowIn => cubic_bezier(t, FAST_OUT_SLOW_IN),
            Self::EaseIn => cubic_bezier(t, EASE_IN),
            Self::EaseOut => cubic_bezier(t, EASE_OUT),
            Self::Ease => cubic_bezier(t, EASE),
        }
    }
}

/// Evaluate a CSS/Flutter cubic Bézier curve at `t`.
pub fn cubic_bezier(t: f32, control: (f32, f32, f32, f32)) -> f32 {
    let (x1, y1, x2, y2) = control;
    let t = t.clamp(0.0, 1.0);
    if t == 0.0 || t == 1.0 {
        return t;
    }
    let cx = 3.0 * x1;
    let bx = 3.0 * (x2 - x1) - cx;
    let ax = 1.0 - cx - bx;
    let cy = 3.0 * y1;
    let by = 3.0 * (y2 - y1) - cy;
    let ay = 1.0 - cy - by;
    let curve_x = |u: f32| ((ax * u + bx) * u + cx) * u;
    let curve_dx = |u: f32| (3.0 * ax * u + 2.0 * bx) * u + cx;
    let mut u = t;
    for _ in 0..8 {
        let x = curve_x(u);
        let derivative = curve_dx(u);
        if (x - t).abs() < 1e-5 || derivative.abs() < 1e-5 {
            break;
        }
        let next = u - (x - t) / derivative;
        if !(0.0..=1.0).contains(&next) {
            break;
        }
        u = next;
    }
    if (curve_x(u) - t).abs() > 1e-4 {
        let (mut low, mut high) = (0.0_f32, 1.0_f32);
        u = t;
        for _ in 0..18 {
            let x = curve_x(u);
            if (x - t).abs() < 1e-5 {
                break;
            }
            if x < t {
                low = u;
            } else {
                high = u;
            }
            u = (low + high) * 0.5;
        }
    }
    ((ay * u + by) * u + cy) * u
}

/// A retargetable scalar. Interruptions continue from the visible value.
#[derive(Clone, Copy, Debug)]
pub struct MotionValue {
    value: f32,
    from: f32,
    target: f32,
    elapsed: Duration,
    duration: Duration,
    curve: MotionCurve,
}

impl MotionValue {
    pub const fn new(value: f32) -> Self {
        Self {
            value,
            from: value,
            target: value,
            elapsed: Duration::ZERO,
            duration: Duration::ZERO,
            curve: MotionCurve::Linear,
        }
    }

    pub fn value(self) -> f32 {
        self.value
    }

    pub fn target(self) -> f32 {
        self.target
    }

    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.from = value;
        self.target = value;
        self.elapsed = self.duration;
    }

    pub fn is_animating(self) -> bool {
        self.value != self.target || self.elapsed < self.duration
    }

    /// Retarget from the current visible value. Reduced motion snaps.
    pub fn retarget(&mut self, target: f32, duration: Duration, curve: MotionCurve, reduced: bool) {
        let target = target.clamp(0.0, 1.0);
        if reduced {
            self.snap(target);
            return;
        }
        if self.target == target {
            return;
        }
        if (self.value - target).abs() < 1e-6 {
            self.snap(target);
            return;
        }
        self.from = self.value;
        self.target = target;
        self.elapsed = Duration::ZERO;
        self.duration = duration;
        self.curve = curve;
    }

    /// Advance one frame. Returns whether any visible motion was active.
    pub fn advance(&mut self, elapsed: Duration) -> bool {
        let was_animating = self.is_animating();
        if !was_animating {
            return false;
        }
        self.elapsed = self.elapsed.saturating_add(elapsed);
        let t = if self.duration.is_zero() {
            1.0
        } else {
            (self.elapsed.as_secs_f32() / self.duration.as_secs_f32()).clamp(0.0, 1.0)
        };
        if t >= 1.0 {
            self.value = self.target;
            self.from = self.target;
            self.elapsed = self.duration;
        } else {
            let eased = self.curve.sample(t);
            self.value = self.from + (self.target - self.from) * eased;
        }
        was_animating
    }
}

/// `ToggleableStateMixin.position`: a linear controller sampled through
/// `Curves.easeIn` forward and `Curves.easeOut` in reverse. Flutter keeps the
/// curve direction while an interrupted animation reverses.
#[derive(Clone, Debug)]
pub struct ToggleMotion {
    raw: f32,
    from: f32,
    target: f32,
    elapsed: Duration,
    duration: Duration,
    forward_curve: bool,
    animating: bool,
}

impl ToggleMotion {
    pub fn new(selected: bool) -> Self {
        let value = if selected { 1.0 } else { 0.0 };
        Self {
            raw: value,
            from: value,
            target: value,
            elapsed: Duration::ZERO,
            duration: Duration::ZERO,
            forward_curve: selected,
            animating: false,
        }
    }

    pub fn snap(&mut self, selected: bool) {
        let target = if selected { 1.0 } else { 0.0 };
        self.raw = target;
        self.from = target;
        self.target = target;
        self.elapsed = Duration::ZERO;
        self.duration = Duration::ZERO;
        self.animating = false;
    }

    pub fn animate_to(&mut self, selected: bool, reduced: bool) {
        if reduced {
            self.snap(selected);
            return;
        }
        let target = if selected { 1.0 } else { 0.0 };
        if (self.target - target).abs() < 1e-6 {
            return;
        }
        let interrupted = self.animating && self.raw > 0.0001 && self.raw < 0.9999;
        let forward_curve = if interrupted {
            self.forward_curve
        } else {
            target > self.raw
        };
        self.from = self.raw;
        self.target = target;
        self.elapsed = Duration::ZERO;
        self.duration = Duration::from_secs_f64(0.2 * f64::from((target - self.raw).abs()));
        self.forward_curve = forward_curve;
        self.animating = self.duration > Duration::ZERO;
    }

    pub fn advance(&mut self, elapsed: Duration) -> bool {
        let was_animating = self.animating;
        if !was_animating {
            return false;
        }
        self.elapsed = self.elapsed.saturating_add(elapsed);
        let t = if self.duration.is_zero() {
            1.0
        } else {
            (self.elapsed.as_secs_f32() / self.duration.as_secs_f32()).clamp(0.0, 1.0)
        };
        self.raw = self.from + (self.target - self.from) * t;
        if t >= 1.0 {
            self.raw = self.target;
            self.from = self.target;
            self.animating = false;
        }
        was_animating
    }

    pub fn is_animating(&self) -> bool {
        self.animating
    }

    /// Visible checkbox/radio transition progress in `0..=1`.
    pub fn position(&self) -> f32 {
        if self.raw <= 0.0 || self.raw >= 1.0 {
            return self.raw.clamp(0.0, 1.0);
        }
        let curve = if self.forward_curve {
            EASE_IN
        } else {
            EASE_OUT
        };
        cubic_bezier(self.raw, curve)
    }
}

/// Values consumed by the filled `InputDecorator` painter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilledInputMotion {
    /// Label vertical travel and 1.0→0.75 scale.
    pub float_progress: f32,
    /// Inactive/active label color blend driven by focus.
    pub label_focus_progress: f32,
    /// Hint opacity.
    pub hint_opacity: f32,
}

impl Default for FilledInputMotion {
    fn default() -> Self {
        Self {
            float_progress: 0.0,
            label_focus_progress: 0.0,
            hint_opacity: 0.0,
        }
    }
}

/// `InputDecorator` label (167 ms) and hint (20 ms) controllers.
#[derive(Clone, Debug)]
pub struct InputMotionController {
    floating: MotionValue,
    label_focus: MotionValue,
    hint: MotionValue,
}

impl InputMotionController {
    pub fn new(focused: bool, has_value: bool) -> Self {
        Self {
            floating: MotionValue::new(f32::from(focused || has_value)),
            label_focus: MotionValue::new(f32::from(focused)),
            hint: MotionValue::new(f32::from(focused && !has_value)),
        }
    }

    pub fn sync(&mut self, focused: bool, has_value: bool, reduced: bool) {
        self.floating.retarget(
            f32::from(focused || has_value),
            Duration::from_millis(167),
            MotionCurve::FastOutSlowIn,
            reduced,
        );
        self.label_focus.retarget(
            f32::from(focused),
            Duration::from_millis(167),
            MotionCurve::FastOutSlowIn,
            reduced,
        );
        self.hint.retarget(
            f32::from(focused && !has_value),
            Duration::from_millis(20),
            MotionCurve::FastOutSlowIn,
            reduced,
        );
    }

    pub fn advance(&mut self, elapsed: Duration) -> bool {
        let mut changed = self.floating.advance(elapsed);
        changed |= self.label_focus.advance(elapsed);
        changed |= self.hint.advance(elapsed);
        changed
    }

    pub fn is_animating(&self) -> bool {
        self.floating.is_animating() || self.label_focus.is_animating() || self.hint.is_animating()
    }

    pub fn frame(&self) -> FilledInputMotion {
        FilledInputMotion {
            float_progress: self.floating.value(),
            label_focus_progress: self.label_focus.value(),
            hint_opacity: self.hint.value(),
        }
    }
}

/// One frame of Material ink state layers and the active ripple.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InkFrame {
    pub hover: f32,
    pub focus: f32,
    pub press: f32,
    pub ripple: Option<InkRippleFrame>,
}

impl InkFrame {
    pub fn is_settled(&self) -> bool {
        self.hover == 0.0 && self.focus == 0.0 && self.press == 0.0 && self.ripple.is_none()
    }
}

#[derive(Clone, Debug)]
struct RippleClock {
    origin: Option<[f64; 2]>,
    age: Duration,
    confirm_age: Option<Duration>,
    cancel_age: Option<Duration>,
    frozen_progress: f64,
}

impl RippleClock {
    fn new(origin: Option<[f64; 2]>) -> Self {
        Self {
            origin,
            age: Duration::ZERO,
            confirm_age: None,
            cancel_age: None,
            frozen_progress: 0.0,
        }
    }

    fn confirm(&mut self) {
        if self.confirm_age.is_none() {
            self.confirm_age = Some(Duration::ZERO);
            self.cancel_age = None;
        }
    }

    fn cancel(&mut self) {
        if self.confirm_age.is_none() && self.cancel_age.is_none() {
            self.cancel_age = Some(Duration::ZERO);
            self.frozen_progress = (self.age.as_secs_f64()).min(1.0);
        }
    }

    fn advance(&mut self, elapsed: Duration) -> bool {
        self.age = self.age.saturating_add(elapsed);
        if let Some(age) = self.confirm_age.as_mut() {
            *age = age.saturating_add(elapsed);
        } else if let Some(age) = self.cancel_age.as_mut() {
            *age = age.saturating_add(elapsed);
        }
        self.expired() == false
    }

    fn expired(&self) -> bool {
        self.confirm_age
            .is_some_and(|age| age >= Duration::from_millis(375))
            || self
                .cancel_age
                .is_some_and(|age| age >= Duration::from_millis(75))
    }

    fn frame(&self, width: f64, height: f64) -> Option<InkRippleFrame> {
        if self.expired() || width <= 0.0 || height <= 0.0 {
            return None;
        }
        let center = [width * 0.5, height * 0.5];
        let origin = self.origin.unwrap_or(center);
        let progress = if let Some(confirm) = self.confirm_age {
            (confirm.as_secs_f64() / 0.225).min(1.0)
        } else if self.cancel_age.is_some() {
            self.frozen_progress
        } else {
            self.age.as_secs_f64().min(1.0)
        };
        let eased = curves::sample(progress, EASE);
        let target_radius = width.hypot(height) * 0.5;
        let fade_in = (self.age.as_secs_f64() / 0.075).min(1.0);
        let fade_out = if let Some(confirm_age) = self.confirm_age {
            1.0 - ((confirm_age.as_secs_f64() - 0.225) / 0.15).clamp(0.0, 1.0)
        } else if let Some(cancel_age) = self.cancel_age {
            1.0 - (cancel_age.as_secs_f64() / 0.075).min(1.0)
        } else {
            1.0
        };
        Some(InkRippleFrame {
            center: [
                origin[0] + (center[0] - origin[0]) * eased,
                origin[1] + (center[1] - origin[1]) * eased,
            ],
            radius: target_radius * 0.3 + (target_radius * 0.7 + 5.0) * eased,
            opacity: fade_in * fade_out,
        })
    }
}

mod curves {
    pub fn sample(t: f64, control: (f32, f32, f32, f32)) -> f64 {
        // Keep ripple math in f32 to share the same curve evaluator.
        f64::from(super::cubic_bezier(t as f32, control))
    }
}

#[derive(Clone, Debug)]
struct InkState {
    hover: MotionValue,
    focus: MotionValue,
    press: MotionValue,
    was_pressed: bool,
    ripple: Option<RippleClock>,
}

impl InkState {
    fn new() -> Self {
        Self {
            hover: MotionValue::new(0.0),
            focus: MotionValue::new(0.0),
            press: MotionValue::new(0.0),
            was_pressed: false,
            ripple: None,
        }
    }
}

/// Per-control Material InkWell timelines. Hosts feed pointer/press/focus
/// state from their retained tree and paint each returned frame with
/// `paint_button_with_motion`, `paint_hit_target_with_motion`, or a custom
/// control painter.
#[derive(Clone, Debug, Default)]
pub struct InkMotionSet {
    states: BTreeMap<String, InkState>,
}

impl InkMotionSet {
    pub fn pointer_down(&mut self, key: &str, local_x: f64, local_y: f64) {
        let state = self
            .states
            .entry(key.to_owned())
            .or_insert_with(InkState::new);
        state.was_pressed = true;
        state
            .press
            .retarget(1.0, Duration::from_millis(200), MotionCurve::Linear, false);
        state.ripple = Some(RippleClock::new(Some([local_x, local_y])));
    }

    /// Confirm a completed pointer or keyboard activation.
    pub fn confirm(&mut self, key: &str, reduced: bool) {
        if reduced {
            if let Some(state) = self.states.get_mut(key) {
                state.press.snap(0.0);
                state.ripple = None;
                state.was_pressed = false;
            }
            return;
        }
        let state = self
            .states
            .entry(key.to_owned())
            .or_insert_with(InkState::new);
        if state.ripple.is_none() {
            // Keyboard activation has no pointer position; start and fade the
            // highlight from the center of the target.
            state.press.snap(1.0);
            state.ripple = Some(RippleClock::new(None));
        }
        if let Some(ripple) = state.ripple.as_mut() {
            ripple.confirm();
        }
        state.was_pressed = false;
        state
            .press
            .retarget(0.0, Duration::from_millis(200), MotionCurve::Linear, false);
    }

    pub fn sync(&mut self, key: &str, hovered: bool, pressed: bool, focused: bool, reduced: bool) {
        if !self.states.contains_key(key) && !hovered && !pressed && !focused {
            return;
        }
        let state = self
            .states
            .entry(key.to_owned())
            .or_insert_with(InkState::new);
        if reduced {
            state.hover.snap(f32::from(hovered));
            state.focus.snap(f32::from(focused));
            state.press.snap(f32::from(pressed));
            state.was_pressed = pressed;
            state.ripple = None;
            return;
        }
        state.hover.retarget(
            f32::from(hovered),
            Duration::from_millis(50),
            MotionCurve::Linear,
            false,
        );
        state.focus.retarget(
            f32::from(focused),
            Duration::from_millis(50),
            MotionCurve::Linear,
            false,
        );
        if pressed && !state.was_pressed {
            if state.ripple.is_none() {
                state.ripple = Some(RippleClock::new(None));
            }
            state
                .press
                .retarget(1.0, Duration::from_millis(200), MotionCurve::Linear, false);
        } else if !pressed && state.was_pressed {
            state
                .press
                .retarget(0.0, Duration::from_millis(200), MotionCurve::Linear, false);
            if let Some(ripple) = state.ripple.as_mut() {
                ripple.cancel();
            }
        }
        state.was_pressed = pressed;
    }

    pub fn advance(&mut self, elapsed: Duration) -> bool {
        let mut changed = false;
        for state in self.states.values_mut() {
            changed |= state.hover.advance(elapsed);
            changed |= state.focus.advance(elapsed);
            changed |= state.press.advance(elapsed);
            if let Some(ripple) = state.ripple.as_mut() {
                changed |= ripple.advance(elapsed);
                if ripple.expired() {
                    state.ripple = None;
                }
            }
        }
        changed
    }

    pub fn is_animating(&self) -> bool {
        self.states.values().any(|state| {
            state.hover.is_animating()
                || state.focus.is_animating()
                || state.press.is_animating()
                || state.ripple.is_some()
        })
    }

    pub fn frame(&self, key: &str, width: f64, height: f64) -> InkFrame {
        let Some(state) = self.states.get(key) else {
            return InkFrame::default();
        };
        InkFrame {
            hover: state.hover.value(),
            focus: state.focus.value(),
            press: state.press.value(),
            ripple: state
                .ripple
                .as_ref()
                .and_then(|ripple| ripple.frame(width, height)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_uses_forward_and_reverse_curves_and_retargets_continuously() {
        let mut motion = ToggleMotion::new(false);
        motion.animate_to(true, false);
        assert!(motion.advance(Duration::from_millis(100)));
        let midpoint = motion.position();
        assert!(midpoint > 0.0 && midpoint < 0.5);
        motion.animate_to(false, false);
        assert!(motion.advance(Duration::from_millis(16)));
        assert!((motion.position() - midpoint).abs() < 0.2);
        assert!(motion.position() < midpoint);
        assert!(motion.advance(Duration::from_millis(240)));
        assert!(!motion.advance(Duration::from_millis(16)));
        assert_eq!(motion.position(), 0.0);
    }

    #[test]
    fn input_label_and_hint_animate_and_snap_for_reduced_motion() {
        let mut input = InputMotionController::new(false, false);
        input.sync(true, false, false);
        assert!(input.advance(Duration::from_millis(20)));
        let frame = input.frame();
        assert!(frame.hint_opacity > 0.9);
        assert!(frame.float_progress > 0.0 && frame.float_progress < 1.0);
        input.sync(false, false, true);
        assert_eq!(
            input.frame(),
            FilledInputMotion {
                float_progress: 0.0,
                label_focus_progress: 0.0,
                hint_opacity: 0.0,
            }
        );
    }

    #[test]
    fn ink_ripple_starts_on_pointer_down_confirms_and_expires() {
        let mut ink = InkMotionSet::default();
        ink.pointer_down("button", 4.0, 5.0);
        ink.sync("button", true, true, false, false);
        assert!(ink.advance(Duration::from_millis(40)));
        ink.confirm("button", false);
        ink.sync("button", true, false, false, false);
        assert!(ink.advance(Duration::from_millis(100)));
        let frame = ink.frame("button", 120.0, 32.0);
        assert!(frame.ripple.is_some());
        assert!(frame.hover > 0.9 && frame.press < 0.8);
        assert!(ink.advance(Duration::from_millis(300)));
        assert!(!ink.advance(Duration::from_millis(100)));
        assert!(ink.frame("button", 120.0, 32.0).ripple.is_none());
    }
}
