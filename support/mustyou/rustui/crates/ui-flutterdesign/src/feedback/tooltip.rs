//! Material Plus 1.14 MPTooltip, MPTooltipProvider and MPPopupArrow.
//! MIT © 2026 CDGet. Trigger and plate use independent hit regions.
use super::{
    AppSurfaceAlign, AppSurfaceColor, FeedbackSize,
    surface::{at, sized},
};
use crate::motion::{AppMotionController, AppMotionCurve, AppMotionSpec};
use std::{cell::RefCell, rc::Rc, time::Duration};
use ui_core::{Bounds, ColorRole, Size, View, Widget, model::VectorIcon};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppTooltipSide {
    #[default]
    Top,
    Right,
    Bottom,
    Left,
}
impl AppTooltipSide {
    fn opposite(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Right => Self::Left,
            Self::Bottom => Self::Top,
            Self::Left => Self::Right,
        }
    }
    fn vertical(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }
}
#[derive(Default)]
struct GroupState {
    count: usize,
    last_close: Option<Duration>,
}
/// Feed the provider and all of its children the same monotonic host time.
#[derive(Clone)]
pub struct AppTooltipProvider {
    pub delay: Option<Duration>,
    pub close_delay: Option<Duration>,
    pub timeout: Duration,
    state: Rc<RefCell<GroupState>>,
}
impl Default for AppTooltipProvider {
    fn default() -> Self {
        Self {
            delay: None,
            close_delay: None,
            timeout: Duration::from_millis(400),
            state: Rc::default(),
        }
    }
}
impl AppTooltipProvider {
    pub fn warm(&self, now: Duration) -> bool {
        let state = self.state.borrow();
        state.count > 0
            || state
                .last_close
                .is_some_and(|then| now.saturating_sub(then) < self.timeout)
    }
    fn update(&self, open: bool, now: Duration) {
        let mut state = self.state.borrow_mut();
        if open {
            state.count += 1;
        } else {
            state.count -= 1;
            state.last_close = Some(now);
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct AppTooltipPlacement {
    pub side: AppTooltipSide,
    pub plate: Bounds,
    pub arrow: Option<Bounds>,
}
#[derive(Clone, Copy, Debug)]
pub enum AppTooltipInput {
    Hover(bool),
    Focus(bool),
    Plate(bool),
    Press,
    Release,
    LongPress,
    LongPressEnd,
    Escape,
}
pub struct AppTooltip {
    pub child: (View, Size),
    pub content: (View, Size),
    pub side: AppTooltipSide,
    pub align: AppSurfaceAlign,
    pub side_offset: f32,
    pub arrow: bool,
    pub delay: Option<Duration>,
    pub close_delay: Option<Duration>,
    pub size: FeedbackSize,
    pub color: Option<AppSurfaceColor>,
    pub rtl: bool,
    pub semantic_label: Option<String>,
    hovered: bool,
    focused: bool,
    on_plate: bool,
    pressing: bool,
    open: bool,
    disabled: bool,
    controlled: bool,
    pending: Option<(bool, Duration)>,
    group: Option<AppTooltipProvider>,
    now: Duration,
    fade: AppMotionController,
}
impl Drop for AppTooltip {
    fn drop(&mut self) {
        if self.open
            && let Some(group) = &self.group
        {
            group.update(false, self.now);
        }
    }
}
impl AppTooltip {
    pub fn new(child: (View, Size), content: (View, Size)) -> Self {
        Self {
            child,
            content,
            side: AppTooltipSide::Top,
            align: AppSurfaceAlign::Center,
            side_offset: 6.,
            arrow: true,
            delay: None,
            close_delay: None,
            size: FeedbackSize::Sm,
            color: None,
            rtl: false,
            semantic_label: None,
            hovered: false,
            focused: false,
            on_plate: false,
            pressing: false,
            open: false,
            disabled: false,
            controlled: false,
            pending: None,
            group: None,
            now: Duration::ZERO,
            fade: AppMotionController::new(
                AppMotionSpec::new(
                    Duration::from_millis(200),
                    AppMotionCurve::Cubic(0.2, 0., 0., 1.),
                )
                .with_reverse(
                    Duration::from_millis(200),
                    Some(AppMotionCurve::Cubic(1., 0., 0.8, 1.)),
                ),
                0.,
                false,
            ),
        }
    }
    pub fn set_group(&mut self, group: Option<AppTooltipProvider>) {
        if self.open {
            if let Some(old) = &self.group {
                old.update(false, self.now);
            }
            if let Some(new) = &group {
                new.update(true, self.now);
            }
        }
        self.group = group;
    }
    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn is_animating(&self) -> bool {
        self.fade.is_animating() || self.pending.is_some()
    }
    fn commit(&mut self, value: bool, reduced: bool) {
        self.pending = None;
        self.fade.set_reduce_motion(reduced);
        if self.open == value {
            return;
        }
        self.open = value;
        if let Some(group) = &self.group {
            group.update(value, self.now);
        }
        self.fade.animate_to(if value { 1. } else { 0. });
    }
    /// Use Some for controlled state. None gives ownership back to the trigger.
    pub fn set_open(&mut self, open: Option<bool>, now: Duration, reduced: bool) {
        self.now = now;
        self.controlled = open.is_some();
        if let Some(value) = open {
            self.commit(value && !self.disabled, reduced);
        }
    }
    pub fn set_disabled(&mut self, disabled: bool, now: Duration, reduced: bool) -> Option<bool> {
        self.now = now;
        self.disabled = disabled;
        if disabled {
            let notify = self.open;
            self.commit(false, reduced);
            return notify.then_some(false);
        }
        None
    }
    fn request(&mut self, value: bool, reduced: bool) -> Option<bool> {
        self.pending = None;
        if self.open == value || self.disabled {
            return None;
        }
        if !self.controlled {
            self.commit(value, reduced);
        }
        Some(value)
    }
    pub fn input(&mut self, input: AppTooltipInput, now: Duration, reduced: bool) -> Option<bool> {
        use AppTooltipInput::*;
        self.now = now;
        if self.disabled {
            return None;
        }
        match input {
            Hover(value) => self.hovered = value,
            Plate(value) => self.on_plate = value,
            Focus(true) if self.pressing => return None,
            Focus(value) => self.focused = value,
            Press => {
                self.pressing = true;
                self.hovered = false;
                self.focused = false;
                return self.request(false, reduced);
            }
            Release => {
                self.pressing = false;
                return None;
            }
            LongPress => return self.request(true, reduced),
            LongPressEnd => {
                self.pending = Some((false, now + Duration::from_millis(1500)));
                return None;
            }
            Escape => {
                self.hovered = false;
                self.focused = false;
                self.on_plate = false;
                return self.request(false, reduced);
            }
        }
        let hold = self.hovered || self.focused || self.on_plate;
        if hold == self.open {
            self.pending = None;
            return None;
        }
        if hold && self.pending.is_some_and(|(target, _)| target) {
            return None;
        }
        let group = self.group.as_ref();
        let delay = if hold {
            if group.is_some_and(|g| g.warm(now)) {
                Duration::ZERO
            } else {
                self.delay
                    .or_else(|| group.and_then(|g| g.delay))
                    .unwrap_or(Duration::from_millis(600))
            }
        } else {
            self.close_delay
                .or_else(|| group.and_then(|g| g.close_delay))
                .unwrap_or_default()
        };
        if hold && delay.is_zero() {
            return self.request(true, reduced);
        }
        // Zero-delay closes are deferred until all events in this batch have
        // run, so a pointer can move from the trigger straight into the plate.
        self.pending = Some((hold, now + delay));
        None
    }
    pub fn tick(&mut self, now: Duration, reduced: bool) -> Option<bool> {
        let then = self.now;
        self.now = now;
        self.fade.set_reduce_motion(reduced);
        if let Some((value, due)) = self.pending
            && now >= due
        {
            self.fade.advance_reference_tween(due.saturating_sub(then));
            let change = self.request(value, reduced);
            self.fade.advance_reference_tween(now - due);
            change
        } else {
            self.fade.advance_reference_tween(now.saturating_sub(then));
            None
        }
    }
    fn padding(&self) -> (f32, f32) {
        let i = self.size as usize;
        ([6., 8., 8., 12., 16.][i], [2., 4., 4., 6., 8.][i])
    }
    pub fn placement(&self, anchor: Bounds, room: Bounds) -> AppTooltipPlacement {
        use AppTooltipSide::*;
        let (px, py) = self.padding();
        let width = (self.content.1.width + 2. * px).min(256.);
        let height = self.content.1.height + 2. * py;
        let (ax, ay) = (anchor.x, anchor.y);
        let (rx, by) = (ax + anchor.width, ay + anchor.height);
        let free = |side| match side {
            Top => ay - room.y,
            Right => room.x + room.width - rx,
            Bottom => room.y + room.height - by,
            Left => ax - room.x,
        };
        let required = self.side_offset + if self.side.vertical() { height } else { width };
        let other = self.side.opposite();
        let side = if free(self.side) < required && free(other) >= required {
            other
        } else {
            self.side
        };
        let vertical = side.vertical();
        let t = match self.align {
            AppSurfaceAlign::Start => 0.,
            AppSurfaceAlign::Center => 0.5,
            AppSurfaceAlign::End => 1.,
        };
        let t = if vertical && self.rtl { 1. - t } else { t };
        let (origin, span, start, end) = if vertical {
            (
                ax + t * (anchor.width - width),
                width,
                room.x,
                room.x + room.width,
            )
        } else {
            (
                ay + t * (anchor.height - height),
                height,
                room.y,
                room.y + room.height,
            )
        };
        let along = origin.clamp(start + 8., (end - 8. - span).max(start + 8.));
        let (x, y) = match side {
            Top => (along, ay - self.side_offset - height),
            Bottom => (along, by + self.side_offset),
            Left => (ax - self.side_offset - width, along),
            Right => (rx + self.side_offset, along),
        };
        let arrow = self.arrow.then(|| {
            let base = 6. + self.size as usize as f32;
            let half = base / 2.;
            let max = (span - base - 8.).max(0.);
            let at = 4. + (t * max + origin - along).clamp(0., max);
            match side {
                Top => Bounds::new(x + at, y + height - 1., base, half),
                Bottom => Bounds::new(x + at, y + 1. - half, base, half),
                Left => Bounds::new(x + width - 1., y + at, half, base),
                Right => Bounds::new(x + 1. - half, y + at, half, base),
            }
        });
        AppTooltipPlacement {
            side,
            plate: Bounds::new(x, y, width, height),
            arrow,
        }
    }
    pub fn view(&self, key: &str) -> View {
        let (child, size) = &self.child;
        let mut target = sized(
            View::group(key.to_owned(), [child.clone()]),
            size.width,
            size.height,
        );
        if !self.disabled
            && let Some(label) =
                self.semantic_label
                    .as_ref()
                    .or_else(|| match &self.content.0.widget {
                        Widget::Text { text, .. } => Some(text),
                        _ => None,
                    })
        {
            target = target.with_semantic_value(label.clone());
        }
        target
    }
    pub fn overlay(&self, key: &str, anchor: Bounds, room: Bounds) -> Option<View> {
        let alpha = self.fade.progress().clamped() as f32;
        if self.disabled || alpha == 0. {
            return None;
        }
        let place = self.placement(anchor, room);
        let b = place.plate;
        let (px, py) = self.padding();
        let (fill, ink) = self.color.map_or(
            (ColorRole::InverseSurface, ColorRole::InverseOnSurface),
            |c| {
                let roles = c.roles();
                (roles[0], roles[1])
            },
        );
        let mut content = self.content.0.clone();
        if let Widget::Text { color, .. } | Widget::Icon { color, .. } = &mut content.widget {
            *color = ink;
        }
        let plate = View::new(
            format!("{key}.plate"),
            Widget::Surface {
                color: fill,
                radius: 4.,
            },
        )
        .with_children([at(content, px, py, b.width - 2. * px, b.height - 2. * py)]);
        let mut layers = vec![at(plate, 0., 0., b.width, b.height)];
        if let Some(a) = place.arrow {
            let wedge = View::new(
                format!("{key}.arrow"),
                Widget::VectorIcon {
                    icon: VectorIcon::PopupWedge {
                        side: place.side as u8,
                    },
                    size: a.width.max(a.height),
                    color: fill,
                    alpha: 255,
                },
            )
            .with_input_excluded();
            layers.push(at(wedge, a.x - b.x, a.y - b.y, a.width, a.height));
        }
        Some(at(
            View::group(format!("{key}.overlay"), layers)
                .with_opacity(alpha)
                .with_semantics_excluded(),
            b.x,
            b.y,
            b.width,
            b.height,
        ))
    }
}
