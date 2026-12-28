//! Drag and settling behavior from material_3_expressive 1.2.5, MIT
//! © 2026 Paa Developments. The owner retains the state across row recycling.
use super::surface::{at, sized};
use std::time::Duration;
use ui_core::motion::{STANDARD_SPATIAL_DAMPING, STANDARD_SPATIAL_STIFFNESS, sample_spring};
use ui_core::{Size, View};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AppDismissValue {
    #[default]
    Settled,
    StartToEnd,
    EndToStart,
}

use AppDismissValue::*;

#[derive(Debug, Clone, Copy)]
struct Flight {
    elapsed: Duration,
    from: f64,
    velocity: f64,
}

pub struct AppDismissController {
    pub positional_threshold: fn(f64) -> f64,
    extent: f64,
    offset: f64,
    start_to_end: bool,
    end_to_start: bool,
    current: AppDismissValue,
    settled: AppDismissValue,
    target: AppDismissValue,
    dragging: bool,
    flight: Option<Flight>,
    notification: Option<AppDismissValue>,
}
impl AppDismissController {
    pub fn new(extent: f64, initial: AppDismissValue) -> Self {
        let mut c = Self {
            positional_threshold: |_| 56.,
            extent,
            offset: 0.,
            start_to_end: true,
            end_to_start: true,
            current: initial,
            settled: initial,
            target: initial,
            dragging: false,
            flight: None,
            notification: (initial != Settled).then_some(initial),
        };
        c.offset = c.anchor(initial);
        c
    }
    pub fn current_value(&self) -> AppDismissValue {
        self.current
    }
    pub fn settled_value(&self) -> AppDismissValue {
        self.settled
    }
    pub fn target_value(&self) -> AppDismissValue {
        self.target
    }
    pub fn is_animating(&self) -> bool {
        self.flight.is_some()
    }
    pub fn offset(&self) -> f64 {
        self.offset
    }
    pub fn progress(&self) -> f64 {
        if self.extent <= 0. {
            0.
        } else {
            (self.offset.abs() / self.extent).min(1.)
        }
    }
    pub fn dismiss_direction(&self) -> AppDismissValue {
        if self.offset > 0. {
            StartToEnd
        } else if self.offset < 0. {
            EndToStart
        } else {
            Settled
        }
    }
    pub fn dismiss_threshold(&self) -> f64 {
        (self.positional_threshold)(self.extent)
    }
    /// Consume the initial or most recent completion once, after layout.
    pub fn take_dismissed(&mut self) -> Option<AppDismissValue> {
        self.notification.take()
    }
    pub fn configure(&mut self, extent: f64, start_to_end: bool, end_to_start: bool) {
        if extent > 0. {
            self.extent = extent;
        }
        self.start_to_end = start_to_end;
        self.end_to_start = end_to_start;
        if self.dragging || self.is_animating() {
            return;
        }
        if !self.enabled(self.settled) {
            self.finish(Settled);
        }
        self.offset = self.anchor(self.settled);
    }
    fn enabled(&self, value: AppDismissValue) -> bool {
        match value {
            Settled => true,
            StartToEnd => self.start_to_end,
            EndToStart => self.end_to_start,
        }
    }
    fn anchor(&self, value: AppDismissValue) -> f64 {
        match value {
            Settled => 0.,
            StartToEnd => self.extent,
            EndToStart => -self.extent,
        }
    }
    fn nearest(&self) -> AppDismissValue {
        if self.offset.abs() > self.extent / 2. && self.enabled(self.dismiss_direction()) {
            self.dismiss_direction()
        } else {
            Settled
        }
    }
    fn positional_target(&self) -> AppDismissValue {
        if self.extent <= 0. {
            return Settled;
        }
        let distance = self.dismiss_threshold();
        if self.start_to_end && self.offset >= distance {
            StartToEnd
        } else if self.end_to_start && self.offset <= -distance {
            EndToStart
        } else {
            Settled
        }
    }
    fn finish(&mut self, value: AppDismissValue) {
        if value != self.settled {
            self.notification = (value != Settled).then_some(value);
        }
        self.current = value;
        self.settled = value;
        self.target = value;
        self.offset = self.anchor(value);
        self.dragging = false;
        self.flight = None;
    }
    pub fn snap_to(&mut self, value: AppDismissValue) {
        if self.enabled(value) {
            self.finish(value);
        }
    }
    pub fn reset(&mut self) {
        self.animate_to(Settled, 0.);
    }
    pub fn dismiss(&mut self, value: AppDismissValue) {
        if self.enabled(value) {
            self.animate_to(value, 0.);
        }
    }
    fn animate_to(&mut self, value: AppDismissValue, velocity: f64) {
        let value = if self.enabled(value) { value } else { Settled };
        if self.offset == self.anchor(value) {
            self.finish(value);
            return;
        }
        self.dragging = false;
        self.current = self.nearest();
        self.target = value;
        self.flight = Some(Flight {
            elapsed: Duration::ZERO,
            from: self.offset,
            velocity,
        });
    }
    fn begin(&mut self) -> bool {
        if self.settled != Settled {
            return false;
        }
        self.flight = None;
        self.dragging = true;
        self.current = self.settled;
        self.target = self.settled;
        true
    }
    fn drag(&mut self, delta: f64) {
        if !self.dragging {
            return;
        }
        let left = if self.end_to_start { -self.extent } else { 0. };
        let right = if self.start_to_end { self.extent } else { 0. };
        self.offset = (self.offset + delta).clamp(left, right);
        self.current = self.nearest();
        self.target = self.positional_target();
    }
    fn release(&mut self, velocity: f64) {
        if !self.dragging {
            return;
        }
        let fling = if velocity > 0. {
            StartToEnd
        } else {
            EndToStart
        };
        let target = if velocity.abs() >= 125. && self.enabled(fling) {
            fling
        } else {
            self.positional_target()
        };
        self.animate_to(target, if target == Settled { 0. } else { velocity });
    }
    pub fn advance(&mut self, delta: Duration, reduced: bool) -> bool {
        let Some(mut flight) = self.flight else {
            return false;
        };
        flight.elapsed += delta;
        let goal = self.anchor(self.target);
        let (x, v) = sample_spring(
            flight.from,
            goal,
            flight.velocity,
            STANDARD_SPATIAL_STIFFNESS,
            STANDARD_SPATIAL_DAMPING,
            flight.elapsed.as_secs_f64(),
        );
        if reduced || ((x - goal).abs() < 0.001 && v.abs() < 0.001) {
            self.finish(self.target);
        } else {
            self.flight = Some(flight);
            self.offset = x;
            self.current = self.nearest();
        }
        true
    }
}

pub struct AppSwipeToDismiss {
    pub controller: AppDismissController,
    pub gestures_enabled: bool,
    pub rtl: bool,
    pub child: View,
    pub background: View,
    size: Size,
}
impl AppSwipeToDismiss {
    pub fn new(child: View, background: View, size: Size) -> Self {
        Self {
            controller: AppDismissController::new(f64::from(size.width), Settled),
            gestures_enabled: true,
            rtl: false,
            child,
            background,
            size,
        }
    }
    pub fn configure(&mut self, size: Size, start_to_end: bool, end_to_start: bool) {
        self.size = size;
        self.controller
            .configure(f64::from(size.width), start_to_end, end_to_start);
    }
    fn sign(&self) -> f64 {
        if self.rtl { -1. } else { 1. }
    }
    pub fn drag_start(&mut self) -> bool {
        self.gestures_enabled && self.controller.begin()
    }
    pub fn drag_update(&mut self, dx: f64) {
        self.controller.drag(dx * self.sign());
    }
    pub fn drag_end(&mut self, velocity: f64) {
        self.controller.release(velocity * self.sign());
    }
    pub fn cancel(&mut self) {
        if self.controller.dragging {
            self.controller.animate_to(self.controller.settled, 0.);
        }
    }
    pub fn view(&self, key: &str) -> View {
        let (w, h) = (self.size.width, self.size.height);
        let x = (self.controller.offset() * self.sign()) as f32;
        sized(
            View::group(
                key.to_owned(),
                [
                    at(self.background.clone(), 0., 0., w, h),
                    at(self.child.clone().with_visual_offset(x, 0.), 0., 0., w, h),
                ],
            ),
            w,
            h,
        )
    }
}
