//! Material Plus UI 1.14.0 MPStack (MIT © 2026 CDGet).
//! Logical offsets are measured before decoration or animation.
use super::{
    FeedbackSize,
    surface::{at, sized},
};
use crate::motion::{AppAnimate, AppAnimateEffect, AppAnimateSide};
use std::time::Duration;
use ui_core::{ColorRole, Role, Size, View, Widget};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppStackDirection {
    #[default]
    Horizontal,
    Vertical,
    Diagonal,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppStackFront {
    #[default]
    First,
    Last,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppStackTransition {
    Fade,
    Grow,
    Slide,
    Zoom,
    Rotate,
    Blink,
    Reveal,
}
impl AppStackTransition {
    fn effect(self) -> AppAnimate {
        let mut animation = match self {
            Self::Fade => AppAnimate::fade(),
            Self::Grow | Self::Zoom => AppAnimate::grow(),
            Self::Slide => AppAnimate::new(AppAnimateEffect::Slide {
                side: AppAnimateSide::Bottom,
                distance: Some(0.),
                fade: true,
            }),
            Self::Rotate => AppAnimate::rotate(),
            Self::Blink => AppAnimate::new(AppAnimateEffect::Blink { minimum: 0.2 }),
            Self::Reveal => AppAnimate::new(AppAnimateEffect::Reveal {
                side: AppAnimateSide::Left,
                fade: true,
            }),
        };
        animation.timing.stagger = Duration::from_millis(60);
        animation.timing.repeat = Some(1);
        animation
    }
}

pub type AppStackOverflow = fn(usize) -> (View, Size);
pub struct AppStack {
    pub children: Vec<(View, Size)>,
    pub direction: AppStackDirection,
    pub front: AppStackFront,
    pub size: FeedbackSize,
    pub overlap: Option<f32>,
    pub drop: Option<f32>,
    pub max: Option<usize>,
    pub total: Option<usize>,
    pub overflow: Option<AppStackOverflow>,
    pub scale_step: f64,
    pub opacity_step: f64,
    pub ring: bool,
    pub ring_radius: Option<f32>,
    pub rtl: bool,
    pub semantic_label: Option<String>,
    pub motion: Option<AppAnimate>,
}
impl AppStack {
    pub fn new(children: impl IntoIterator<Item = (View, Size)>) -> Self {
        Self {
            children: children.into_iter().collect(),
            direction: AppStackDirection::Horizontal,
            front: AppStackFront::First,
            size: FeedbackSize::Md,
            overlap: None,
            drop: None,
            max: None,
            total: None,
            overflow: None,
            scale_step: 1.,
            opacity_step: 1.,
            ring: false,
            ring_radius: None,
            rtl: false,
            semantic_label: None,
            motion: None,
        }
    }
    pub fn hidden(&self) -> usize {
        self.total
            .unwrap_or(self.children.len())
            .saturating_sub(self.visible())
    }
    fn visible(&self) -> usize {
        self.max.unwrap_or(usize::MAX).min(self.children.len())
    }
    fn count(&self) -> usize {
        self.visible() + usize::from(self.hidden() > 0 && self.overflow.is_some())
    }
    pub fn set_transition(&mut self, transition: Option<AppStackTransition>) {
        self.motion = transition.map(AppStackTransition::effect);
    }
    pub fn advance(&mut self, delta: Duration) -> bool {
        let count = self.count();
        let Some(animation) = self.motion.as_mut() else {
            return false;
        };
        let active = count > 0 && animation.is_animating_count(count);
        if active {
            animation.advance_count(delta, count);
        }
        active
    }
    fn decorate(&self, key: &str, mut child: View, size: Size, depth: i32) -> View {
        let (w, h) = (size.width, size.height);
        if self.ring {
            let radius = self.ring_radius.unwrap_or(9999.);
            let ring = View::new(
                format!("{key}.ring"),
                Widget::Surface {
                    color: ColorRole::Surface,
                    radius: radius + 2.,
                },
            )
            .with_input_excluded()
            .with_semantics_excluded();
            child = sized(
                View::group(
                    format!("{key}.rim"),
                    [at(ring, -2., -2., w + 4., h + 4.), at(child, 0., 0., w, h)],
                ),
                w,
                h,
            );
        }
        if depth > 0 && (self.scale_step != 1. || self.opacity_step != 1.) {
            let alpha = self.opacity_step.powi(depth).clamp(0., 1.);
            let scale = self.scale_step.powi(depth) as f32;
            child = sized(
                View::group(format!("{key}.depth"), [at(child, 0., 0., w, h)]),
                w,
                h,
            )
            .with_opacity(((alpha * 255.).round() / 255.) as f32)
            .with_scale(scale, scale, w / 2., h / 2.);
        }
        child
    }
    pub fn view(&self, key: &str) -> View {
        let mut items = self.children[..self.visible()].to_vec();
        if self.hidden() > 0
            && let Some(overflow) = self.overflow
        {
            items.push(overflow(self.hidden()));
        }
        let count = items.len();
        let gap = self
            .overlap
            .unwrap_or([10., 12., 18., 20., 24.][self.size as usize]);
        let drop = self.drop.unwrap_or(gap);
        let mut cursor = 0.;
        let (mut width, mut height) = (0_f32, 0_f32);
        let mut positions = Vec::with_capacity(count);
        for (i, (_, s)) in items.iter().enumerate() {
            let (x, y) = match self.direction {
                AppStackDirection::Horizontal => (cursor, 0.),
                AppStackDirection::Vertical => (0., cursor),
                AppStackDirection::Diagonal => (cursor, drop * i as f32),
            };
            width = width.max(x + s.width);
            height = height.max(y + s.height);
            positions.push((x, y));
            cursor += (if self.direction == AppStackDirection::Vertical {
                s.height
            } else {
                s.width
            }) - gap;
        }
        let mut layers = Vec::with_capacity(count);
        for (i, ((child, s), (mut x, mut y))) in items.into_iter().zip(positions).enumerate() {
            match self.direction {
                AppStackDirection::Horizontal => y = (height - s.height) / 2.,
                AppStackDirection::Vertical => x = (width - s.width) / 2.,
                AppStackDirection::Diagonal => {}
            }
            if self.rtl && self.direction != AppStackDirection::Vertical {
                x = width - x - s.width;
            }
            let depth = if self.front == AppStackFront::First {
                i
            } else {
                count - 1 - i
            };
            let id = format!("{key}.{i}");
            let mut item = self.decorate(&id, child, s, depth as i32);
            if let Some(motion) = &self.motion {
                item = motion
                    .frame(i, count, s)
                    .apply(&format!("{id}.in"), item, s);
            }
            layers.push(at(item, x, y, s.width, s.height));
        }
        if self.front == AppStackFront::First {
            layers.reverse();
        }
        let mut view = sized(View::group(key.to_owned(), layers), width, height);
        if let Some(label) = &self.semantic_label {
            view = view
                .with_semantic_role(Role::Group)
                .with_semantic_value(label.clone());
        }
        view
    }
}
