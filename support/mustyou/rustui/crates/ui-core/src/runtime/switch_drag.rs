//! Horizontal switch gesture state.
//!
//! Gesture slop follows Flutter's pointer-device constants in
//! https://github.com/flutter/flutter/blob/737ba8f885dc774b53b442759999a312c9461e4e/packages/flutter/lib/src/gestures/constants.dart
//! (BSD-3-Clause). The switch's travel and release threshold follow
//! FlutterDesign's app_switch.dart.

use std::collections::VecDeque;
use std::time::Duration;

pub(super) struct SwitchDrag {
    pub key: String,
    pub active: bool,
    pub fraction: f64,
    pub checked: bool,
    start: (f32, f32),
    last_x: f32,
    rtl: bool,
    pub(super) track_hit: bool,
    scale: f32,
    slop: f32,
    samples: VecDeque<(Duration, f32)>,
}

impl SwitchDrag {
    pub fn new(
        key: String,
        x: f32,
        y: f32,
        checked: bool,
        rtl: bool,
        track_hit: bool,
        scale: f32,
        slop: f32,
        now: Duration,
    ) -> Self {
        Self {
            key,
            active: false,
            fraction: if checked { 1.0 } else { 0.0 },
            checked,
            start: (x, y),
            last_x: x,
            rtl,
            track_hit,
            scale,
            slop,
            samples: VecDeque::from([(now, x)]),
        }
    }

    /// Returns true when the gesture has been rejected in favour of scrolling.
    pub fn update(&mut self, x: f32, y: f32, now: Duration) -> bool {
        let dx = x - self.start.0;
        let dy = y - self.start.1;
        if !self.active {
            if dy.abs() > self.slop && dy.abs() > dx.abs() {
                return true;
            }
            if dx.abs() > self.slop && dx.abs() > dy.abs() {
                if !self.track_hit {
                    return true;
                }
                self.active = true;
                // Flutter starts the drag at the point where its recognizer wins.
                self.last_x = x;
            }
        } else {
            let direction = if self.rtl { -1.0 } else { 1.0 };
            self.fraction = (self.fraction
                + f64::from((x - self.last_x) * direction / (20.0 * self.scale)))
            .clamp(0.0, 1.0);
            self.last_x = x;
        }
        if self
            .samples
            .back()
            .is_none_or(|&(_, previous)| previous != x)
        {
            self.samples.push_back((now, x));
        }
        if self.samples.len() > 20 {
            self.samples.pop_front();
        }
        while self.samples.len() > 2
            && now.saturating_sub(self.samples[0].0) > Duration::from_millis(100)
        {
            self.samples.pop_front();
        }
        false
    }

    pub fn selected(&self, now: Duration) -> bool {
        let velocity = self.velocity(now) * if self.rtl { -1.0 } else { 1.0 };
        if velocity.abs() >= 50.0 {
            velocity > 0.0
        } else {
            self.fraction >= 0.5
        }
    }

    fn velocity(&self, now: Duration) -> f64 {
        let Some(&(end, end_x)) = self.samples.back() else {
            return 0.0;
        };
        if now.saturating_sub(end) > Duration::from_millis(40) {
            return 0.0;
        }
        let mut points = Vec::new();
        let mut previous = end;
        for &(time, x) in self.samples.iter().rev() {
            if end.saturating_sub(time) > Duration::from_millis(100)
                || previous.saturating_sub(time) > Duration::from_millis(40)
            {
                break;
            }
            previous = time;
            points.push((
                -(end.saturating_sub(time).as_secs_f64()),
                f64::from(x / self.scale),
            ));
        }
        if points.len() < 3
            || (f64::from(end_x / self.scale) - points.last().unwrap().1).abs()
                <= f64::from(self.slop)
        {
            return 0.0;
        }
        // Least-squares quadratic fit; its linear coefficient is velocity at
        // the newest sample, matching Flutter's velocity tracker convention.
        let mut matrix = [[0.0_f64; 4]; 3];
        for (t, x) in points {
            let powers = [1.0, t, t * t, t * t * t, t * t * t * t];
            for row in 0..3 {
                for column in 0..3 {
                    matrix[row][column] += powers[row + column];
                }
                matrix[row][3] += x * powers[row];
            }
        }
        for pivot in 0..3 {
            let best = (pivot..3)
                .max_by(|&a, &b| matrix[a][pivot].abs().total_cmp(&matrix[b][pivot].abs()))
                .unwrap();
            matrix.swap(pivot, best);
            let divisor = matrix[pivot][pivot];
            if divisor.abs() < 1e-18 {
                return 0.0;
            }
            for column in pivot..4 {
                matrix[pivot][column] /= divisor;
            }
            for row in 0..3 {
                if row == pivot {
                    continue;
                }
                let factor = matrix[row][pivot];
                for column in pivot..4 {
                    let pivot_value = matrix[pivot][column];
                    matrix[row][column] -= factor * pivot_value;
                }
            }
        }
        matrix[1][3]
    }
}
