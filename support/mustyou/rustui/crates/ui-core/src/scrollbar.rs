//! Flutter desktop vertical scrollbar state and geometry.
//!
//! Reference: Flutter 3.47.8 `material/scrollbar.dart` and
//! `widgets/scrollbar.dart`, flutter/flutter 737ba8f885 (BSD-3-Clause).

use crate::Bounds;
use serde::Serialize;
use std::time::Duration;

const FADE: Duration = Duration::from_millis(300);
const HOLD: Duration = Duration::from_millis(600);
const HOVER: Duration = Duration::from_millis(200);
const TRACK_PAGE: Duration = Duration::from_millis(100);
const THICKNESS: f32 = 8.0;
const MARGIN: f32 = 2.0;
const MINIMUM_THUMB: f32 = 48.0;
const MINIMUM_TOUCH: f32 = 48.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollbarProfile {
    #[default]
    None,
    FlutterDesktopReference,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerDevice {
    #[default]
    Mouse,
    Touch,
    Trackpad,
    Stylus,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct ScrollbarSnapshot {
    pub thumb: Bounds,
    pub opacity: f64,
    pub hover: f64,
    pub dragging: bool,
}

#[derive(Clone, Copy, Debug)]
struct Tween {
    value: f64,
    from: f64,
    target: f64,
    elapsed: Duration,
    duration: Duration,
}
impl Default for Tween {
    fn default() -> Self {
        Self {
            value: 0.0,
            from: 0.0,
            target: 0.0,
            elapsed: Duration::ZERO,
            duration: Duration::ZERO,
        }
    }
}
impl Tween {
    fn to(&mut self, target: f64, full_duration: Duration) {
        if self.target == target && self.active() {
            return;
        }
        self.from = self.value;
        self.target = target;
        self.elapsed = Duration::ZERO;
        self.duration = full_duration.mul_f64((self.target - self.from).abs());
        if self.duration.is_zero() {
            self.value = target;
        }
    }
    fn active(self) -> bool {
        self.value != self.target
    }
    fn advance(&mut self, delta: Duration) {
        if !self.active() {
            return;
        }
        self.elapsed = self.elapsed.saturating_add(delta);
        let t = (self.elapsed.as_secs_f64() / self.duration.as_secs_f64()).clamp(0.0, 1.0);
        self.value = self.from + (self.target - self.from) * t;
    }
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    start_y: f32,
    start_scroll: f32,
}

#[derive(Clone, Copy, Debug)]
struct PageMove {
    from: f32,
    to: f32,
    elapsed: Duration,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ScrollbarState {
    fade: Tween,
    hover: Tween,
    hold: Option<Duration>,
    hovered: bool,
    drag: Option<Drag>,
    page: Option<PageMove>,
    reduced_motion: bool,
    start_on_next_frame: bool,
}
impl ScrollbarState {
    pub(crate) fn new(reduced_motion: bool) -> Self {
        Self {
            reduced_motion,
            ..Self::default()
        }
    }
    pub(crate) fn set_reduced_motion(&mut self, value: bool) {
        self.reduced_motion = value;
    }
    fn animation_duration(&self, duration: Duration) -> Duration {
        if self.reduced_motion {
            duration.mul_f64(0.05)
        } else {
            duration
        }
    }
    pub(crate) fn changed(&mut self) {
        if !self.fade.active() || self.fade.target != 1.0 {
            self.start_on_next_frame = true;
        }
        let duration = self.animation_duration(FADE);
        self.fade.to(1.0, duration);
        if !self.hovered && self.drag.is_none() {
            self.hold = Some(HOLD);
        }
    }
    pub(crate) fn set_hovered(&mut self, value: bool) {
        if self.hovered == value {
            return;
        }
        self.hovered = value;
        self.start_on_next_frame = true;
        let hover_duration = self.animation_duration(HOVER);
        self.hover.to(if value { 1.0 } else { 0.0 }, hover_duration);
        if value {
            let fade_duration = self.animation_duration(FADE);
            self.fade.to(1.0, fade_duration);
            self.hold = None;
        } else if self.drag.is_none() {
            self.hold = Some(HOLD);
        }
    }
    pub(crate) fn begin_drag(&mut self, y: f32, scroll: f32) {
        self.drag = Some(Drag {
            start_y: y,
            start_scroll: scroll,
        });
        self.page = None;
        self.hold = None;
        if self.fade.target != 1.0 {
            self.start_on_next_frame = true;
        }
        let duration = self.animation_duration(FADE);
        self.fade.to(1.0, duration);
    }
    pub(crate) fn drag_to(&self, y: f32, bounds: Bounds, max_scroll: f32) -> Option<f32> {
        let drag = self.drag?;
        let thumb = geometry(bounds, drag.start_scroll, max_scroll, false)?.thumb;
        let movable = (bounds.height - thumb.height).max(f32::EPSILON);
        Some((drag.start_scroll + (y - drag.start_y) * max_scroll / movable).clamp(0.0, max_scroll))
    }
    pub(crate) fn end_drag(&mut self) {
        self.drag = None;
        if !self.hovered {
            self.start_on_next_frame = true;
            self.hold = Some(HOLD);
        }
    }
    pub(crate) fn dragging(&self) -> bool {
        self.drag.is_some()
    }
    pub(crate) fn page_by(&mut self, scroll: f32, viewport: f32, max_scroll: f32, down: bool) {
        let delta = viewport * 0.8 * if down { 1.0 } else { -1.0 };
        self.page = Some(PageMove {
            from: scroll,
            to: (scroll + delta).clamp(0.0, max_scroll),
            elapsed: Duration::ZERO,
        });
        self.start_on_next_frame = true;
        self.hold = None;
        let duration = self.animation_duration(FADE);
        self.fade.to(1.0, duration);
    }
    pub(crate) fn advance(&mut self, elapsed: Duration, scroll: &mut f32) -> bool {
        let elapsed = if std::mem::take(&mut self.start_on_next_frame) {
            Duration::ZERO
        } else {
            elapsed
        };
        let old = *scroll;
        if let Some(page) = &mut self.page {
            let remaining = TRACK_PAGE.saturating_sub(page.elapsed);
            let during = elapsed.min(remaining);
            page.elapsed = page.elapsed.saturating_add(during);
            let t = (page.elapsed.as_secs_f64() / TRACK_PAGE.as_secs_f64()).clamp(0.0, 1.0);
            *scroll = page.from + (page.to - page.from) * cubic(t, 0.42, 0.0, 0.58, 1.0) as f32;
            self.advance_tweens(during);
            if during >= remaining {
                self.page = None;
                if !self.hovered && self.drag.is_none() {
                    self.hold = Some(HOLD);
                }
                self.advance_tweens(elapsed - during);
            }
        } else {
            self.advance_tweens(elapsed);
        }
        old != *scroll
    }
    fn advance_tweens(&mut self, elapsed: Duration) {
        self.hover.advance(elapsed);
        match self.hold {
            Some(remaining) if elapsed >= remaining && !self.hovered && self.drag.is_none() => {
                self.fade.advance(remaining);
                self.hold = None;
                let duration = self.animation_duration(FADE);
                self.fade.to(0.0, duration);
                self.fade.advance(elapsed - remaining);
            }
            Some(remaining) => {
                self.hold = Some(remaining.saturating_sub(elapsed));
                self.fade.advance(elapsed);
            }
            None => self.fade.advance(elapsed),
        }
    }
    pub(crate) fn next_frame(&self, frame_interval: Duration) -> Option<Duration> {
        if self.fade.active() || self.hover.active() || self.page.is_some() {
            Some(frame_interval)
        } else {
            self.hold
        }
    }
    pub(crate) fn snapshot(
        &self,
        bounds: Bounds,
        scroll: f32,
        max_scroll: f32,
        rtl: bool,
    ) -> Option<ScrollbarSnapshot> {
        let thumb = geometry(bounds, scroll, max_scroll, rtl)?.thumb;
        Some(ScrollbarSnapshot {
            thumb,
            opacity: cubic(self.fade.value, 0.4, 0.0, 0.2, 1.0),
            hover: self.hover.value,
            dragging: self.dragging(),
        })
    }
    pub(crate) fn visible(&self) -> bool {
        self.fade.value > 0.0
    }
}

pub(crate) struct ScrollbarGeometry {
    pub thumb: Bounds,
    pub track: Bounds,
}
pub(crate) fn geometry(
    bounds: Bounds,
    scroll: f32,
    max_scroll: f32,
    rtl: bool,
) -> Option<ScrollbarGeometry> {
    if max_scroll <= 0.0 || bounds.width <= 0.0 || bounds.height <= 0.0 {
        return None;
    }
    let height = (bounds.height * bounds.height / (bounds.height + max_scroll))
        .max(MINIMUM_THUMB.min(bounds.height))
        .min(bounds.height);
    let y = bounds.y + (scroll / max_scroll).clamp(0.0, 1.0) * (bounds.height - height);
    let x = if rtl {
        bounds.x + MARGIN
    } else {
        bounds.right() - THICKNESS - MARGIN
    };
    let track_x = if rtl {
        bounds.x
    } else {
        bounds.right() - THICKNESS - 2.0 * MARGIN
    };
    Some(ScrollbarGeometry {
        thumb: Bounds::new(x, y, THICKNESS, height),
        track: Bounds::new(track_x, bounds.y, THICKNESS + 2.0 * MARGIN, bounds.height),
    })
}

pub(crate) fn hit(
    bounds: Bounds,
    scroll: f32,
    max_scroll: f32,
    rtl: bool,
    x: f32,
    y: f32,
    device: PointerDevice,
    hover: bool,
) -> Option<bool> {
    let geometry = geometry(bounds, scroll, max_scroll, rtl)?;
    let expand = hover || matches!(device, PointerDevice::Touch | PointerDevice::Trackpad);
    let padded = |rect: Bounds| {
        if !expand {
            return rect;
        }
        let cx = geometry.thumb.x + geometry.thumb.width / 2.0;
        let cy = geometry.thumb.y + geometry.thumb.height / 2.0;
        let left = rect.x.min(cx - MINIMUM_TOUCH / 2.0);
        let top = rect.y.min(cy - MINIMUM_TOUCH / 2.0);
        let right = rect.right().max(cx + MINIMUM_TOUCH / 2.0);
        let bottom = rect.bottom().max(cy + MINIMUM_TOUCH / 2.0);
        Bounds::new(left, top, right - left, bottom - top)
    };
    if !padded(geometry.track).contains(x, y) {
        return None;
    }
    Some(padded(geometry.thumb).contains(x, y))
}

// Cubic uses Flutter's bounded x-error search, not an idealized Bézier root.
fn cubic(t: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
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
        if (x - t).abs() < 0.001 {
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
    use super::ScrollbarState;
    use std::time::Duration;

    #[test]
    fn active_scrollbar_uses_host_refresh_interval_and_keeps_hold() {
        let mut state = ScrollbarState::default();
        let interval = Duration::from_micros(4_167);
        assert_eq!(state.next_frame(interval), None);
        state.changed();
        assert_eq!(state.next_frame(interval), Some(interval));
        let mut scroll = 0.0;
        // The first frame after a change starts the animation at zero elapsed.
        state.advance(Duration::ZERO, &mut scroll);
        state.advance(Duration::from_millis(301), &mut scroll);
        let held = state
            .next_frame(interval)
            .expect("hold deadline after fade");
        assert!(
            held > interval,
            "hold must remain a delay, not a refresh tick"
        );
        state.advance(Duration::from_millis(601), &mut scroll);
        assert_eq!(state.next_frame(interval), None);
    }
}
