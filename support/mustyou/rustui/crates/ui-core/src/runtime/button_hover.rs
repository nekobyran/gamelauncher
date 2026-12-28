use crate::motion::{
    EFFECTS_DAMPING, FAST_EFFECTS_STIFFNESS, MOTION_DISTANCE_EPSILON, MOTION_VELOCITY_EPSILON,
    sample_spring,
};
use std::time::Duration;

pub(super) struct ButtonHover {
    start: f64,
    velocity: f64,
    target: f64,
    since: Duration,
    pub(super) expressive: bool,
}

impl ButtonHover {
    pub(super) fn new(now: Duration, target: f64, expressive: bool, reduced: bool) -> Self {
        Self {
            start: if reduced { target } else { 0.0 },
            velocity: 0.0,
            target,
            since: now,
            expressive,
        }
    }

    fn sample(&self, now: Duration) -> (f64, f64) {
        if self.start == self.target && self.velocity == 0.0 {
            return (self.target, 0.0);
        }
        let elapsed = now.saturating_sub(self.since);
        if !self.expressive {
            // Keep the existing reference switch and menu timings.
            let travel = elapsed.as_secs_f32() / 0.05;
            let start = self.start as f32;
            let target = self.target as f32;
            let value = if target > start {
                (start + travel).min(target)
            } else {
                (start - travel).max(target)
            };
            return (f64::from(value), 0.0);
        }
        let (value, velocity) = sample_spring(
            self.start,
            self.target,
            self.velocity,
            FAST_EFFECTS_STIFFNESS,
            EFFECTS_DAMPING,
            elapsed.as_secs_f64(),
        );
        if (value - self.target).abs() <= MOTION_DISTANCE_EPSILON
            && velocity.abs() <= MOTION_VELOCITY_EPSILON
        {
            (self.target, 0.0)
        } else {
            (value, velocity)
        }
    }

    pub(super) fn value(&self, now: Duration) -> f32 {
        self.sample(now).0.clamp(0.0, 1.0) as f32
    }

    pub(super) fn animating(&self, now: Duration) -> bool {
        self.sample(now) != (self.target, 0.0)
    }

    pub(super) fn settle(&mut self) {
        self.start = self.target;
        self.velocity = 0.0;
    }

    pub(super) fn retarget(&mut self, now: Duration, target: f64, reduced: bool) {
        if self.target != target {
            (self.start, self.velocity) = self.sample(now);
            self.target = target;
            self.since = now;
            if reduced {
                self.settle();
            }
        }
    }
}
