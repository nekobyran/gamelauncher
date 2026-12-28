//! Material Plus 1.14.0 badge geometry and visibility (MIT).
//! The marker is never a hit target. An anchor keeps its original bounds.
pub use super::{AppQuoteColor as AppBadgeColor, AppQuoteVariant as AppBadgeVariant};
use super::{FeedbackSize, footer, logo};
use crate::motion::{AppMotionController, AppMotionCurve, AppMotionSpec};
use std::time::Duration;
use ui_core::{AbsolutePosition, ColorRole, Layout, Role, Size, TextFormat, View, Widget};
use ui_render::{CpuRenderer, TextDirection, TextStyle};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppBadgePlacement {
    TopStart,
    #[default]
    TopEnd,
    BottomStart,
    BottomEnd,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppBadgeOverlap {
    #[default]
    Square,
    Circle,
}

#[derive(Clone, Default)]
pub enum AppBadgeContent {
    #[default]
    Empty,
    Count(i64),
    Decimal(f64),
    Text(String),
    Custom {
        view: Box<View>,
        size: Size,
    },
}

impl From<i32> for AppBadgeContent {
    fn from(value: i32) -> Self {
        Self::Count(value.into())
    }
}
impl From<i64> for AppBadgeContent {
    fn from(value: i64) -> Self {
        Self::Count(value)
    }
}
impl From<f64> for AppBadgeContent {
    fn from(value: f64) -> Self {
        Self::Decimal(value)
    }
}
impl From<&str> for AppBadgeContent {
    fn from(value: &str) -> Self {
        Self::Text(value.into())
    }
}
impl From<String> for AppBadgeContent {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl AppBadgeContent {
    pub fn custom(view: View, size: Size) -> Self {
        Self::Custom {
            view: Box::new(view),
            size,
        }
    }
}

#[derive(Clone)]
pub struct AppBadge {
    pub content: AppBadgeContent,
    pub max: i64,
    pub dot: bool,
    pub show_zero: bool,
    pub invisible: bool,
    pub placement: AppBadgePlacement,
    pub overlap: AppBadgeOverlap,
    pub variant: AppBadgeVariant,
    pub size: FeedbackSize,
    pub color: AppBadgeColor,
    pub label: Option<String>,
    pub rtl: bool,
    pub text_scale: f32,
    anchor: Option<(View, Size)>,
}

impl Default for AppBadge {
    fn default() -> Self {
        Self {
            content: AppBadgeContent::Empty,
            max: 99,
            dot: false,
            show_zero: false,
            invisible: false,
            placement: AppBadgePlacement::TopEnd,
            overlap: AppBadgeOverlap::Square,
            variant: AppBadgeVariant::Filled,
            size: FeedbackSize::Md,
            color: AppBadgeColor::Error,
            label: None,
            rtl: false,
            text_scale: 1.,
            anchor: None,
        }
    }
}

impl AppBadge {
    pub fn new(content: impl Into<AppBadgeContent>) -> Self {
        Self {
            content: content.into(),
            ..Self::default()
        }
    }
    pub fn dot() -> Self {
        Self {
            dot: true,
            ..Self::default()
        }
    }
    pub fn with_child(mut self, child: View, size: Size) -> Self {
        self.anchor = Some((child, size));
        self
    }

    fn empty(&self) -> bool {
        use AppBadgeContent::*;
        match &self.content {
            Empty => true,
            Text(t) => t.is_empty(),
            Count(0) | Decimal(0.) => !self.show_zero,
            _ => false,
        }
    }
    pub fn hidden(&self) -> bool {
        self.invisible || (!self.dot && self.empty())
    }

    /// Numeric limits do not apply to text, even if the string contains digits.
    pub fn caption(&self) -> Option<String> {
        use AppBadgeContent::*;
        match &self.content {
            Empty => None,
            Count(n) if *n > self.max => Some(format!("{}+", self.max)),
            Count(n) => Some(n.to_string()),
            Decimal(n) if *n > self.max as f64 => Some(format!("{}+", self.max)),
            Decimal(n) if n.fract() == 0. => Some(format!("{n:.1}")),
            Decimal(n) => Some(n.to_string()),
            Text(t) => Some(t.clone()),
            Custom { view, .. } => match &view.widget {
                Widget::Text { text, .. } if !text.trim().is_empty() => Some(text.clone()),
                _ => None,
            },
        }
    }
    pub fn spoken(&self) -> Option<String> {
        if self.hidden() {
            return None;
        }
        self.label.clone().or_else(|| self.caption())
    }

    pub fn view(&self, key: &str, font: &mut CpuRenderer) -> View {
        self.view_at(key, font, if self.hidden() { 0. } else { 1. })
    }

    /// Retain motion in the host so visibility can change during a transition.
    pub fn animated_view(
        &self,
        key: &str,
        font: &mut CpuRenderer,
        motion: &AppBadgeMotion,
    ) -> View {
        self.view_at(key, font, motion.controller.progress().clamped() as f32)
    }

    fn body(&self, key: &str, font: &mut CpuRenderer, ink: ColorRole) -> (View, Size) {
        if let AppBadgeContent::Custom { view, size } = &self.content {
            return (view.as_ref().clone(), *size);
        }
        let text = self.caption().unwrap_or_default();
        let size = if matches!(self.size, FeedbackSize::Lg | FeedbackSize::Xl) {
            12.
        } else {
            11.
        };
        let style = TextStyle {
            size: size * self.text_scale,
            weight: 500.,
            letter_spacing: 0.5,
            line_height: Some(1.),
        };
        let direction = if self.rtl {
            TextDirection::RightToLeft
        } else {
            TextDirection::LeftToRight
        };
        let metrics = font.measure_styled_text_in_direction(&text, style, None, direction);
        let view = View::new(
            format!("{key}.caption"),
            Widget::Text {
                text,
                size,
                color: ink,
                heading: false,
            },
        )
        .with_text_format(TextFormat {
            weight: style.weight,
            letter_spacing: style.letter_spacing,
            line_height: style.line_height,
            rtl: Some(self.rtl),
            platform_even_leading: true,
            ..Default::default()
        });
        (view, Size::new(metrics.width, style.size.round()))
    }

    fn view_at(&self, key: &str, font: &mut CpuRenderer, progress: f32) -> View {
        use AppBadgePlacement::*;
        let i = self.size as usize;
        let dot = self.dot || self.empty();
        let outlined = self.variant == AppBadgeVariant::Outlined;
        let (fill, ink) = match self.variant {
            AppBadgeVariant::Outlined => (Some(ColorRole::SurfaceContainer), self.color.roles()[0]),
            AppBadgeVariant::Text => (None, self.color.roles()[0]),
            _ => logo::palette(self.color, self.variant),
        };
        let (height, offset): (f32, f32) = if dot {
            ([4., 6., 6., 8., 10.][i], [2., 2., 4., 4., 6.][i])
        } else {
            ([12., 14., 16., 20., 24.][i], [6., 6., 8., 10., 12.][i])
        };
        let mut marker = View::new(
            format!("{key}.marker"),
            Widget::Surface {
                color: fill.unwrap_or(ColorRole::Surface),
                radius: height / 2.,
            },
        )
        .with_input_excluded();
        if fill.is_none() {
            marker = marker.with_surface_alpha(0.);
        }
        if self.variant == AppBadgeVariant::Elevated {
            marker = marker.with_box_shadows(footer::shadows(1));
        }
        let mut width = height;
        if !dot {
            let (mut body, size) = self.body(key, font, ink);
            let inset = if outlined { 1. } else { 0. };
            let padding = [4., 4., 6., 6., 8.][i] + inset;
            width = height.max(size.width + 2. * padding);
            let h = size.height.min(height - 2. * inset);
            body.layout.width = Some(size.width);
            body.layout.height = Some(h);
            body.layout.absolute = Some(AbsolutePosition {
                left: (width - size.width) / 2.,
                top: (height - h) / 2.,
            });
            if self.label.is_some() {
                body = body.with_semantics_excluded();
            }
            marker = marker.with_children([body]);
        }
        if outlined {
            // Flutter BoxDecoration insets an opaque border's background
            // by half its stroke. The border itself stays on the outer edge.
            marker = marker
                .with_surface_fill_bounds(ui_core::Bounds::new(0.5, 0.5, width - 1., height - 1.))
                .with_surface_border(ColorRole::Outline, 1., 1.);
        }
        if self.hidden() {
            marker = marker.with_semantics_excluded();
        } else if (dot || self.label.is_some())
            && let Some(label) = self.spoken()
        {
            marker = marker
                .with_semantic_role(Role::Text)
                .with_semantic_value(label);
        }
        marker.layout.width = Some(width);
        marker.layout.height = Some(height);
        if progress < 1. {
            // The scale surrounds the opacity layer. RenderOpacity stores
            // an 8-bit alpha even when the scale has higher precision.
            marker = marker.with_opacity((progress * 255.).round() / 255.);
            if progress > 0. {
                marker = View::group(format!("{key}.scale"), [marker])
                    .with_layout(Layout {
                        width: Some(width),
                        height: Some(height),
                        ..Default::default()
                    })
                    .with_input_excluded()
                    .with_scale(progress, progress, width / 2., height / 2.);
            }
        }
        let mut children = Vec::with_capacity(2);
        let outer = if let Some((child, size)) = &self.anchor {
            let mut anchor = child.clone();
            anchor.layout.width = Some(size.width);
            anchor.layout.height = Some(size.height);
            children.push(anchor);
            let pull = offset
                - if self.overlap == AppBadgeOverlap::Circle {
                    size.width * 0.07
                } else {
                    0.
                };
            let top = matches!(self.placement, TopStart | TopEnd);
            let left = matches!(self.placement, TopStart | BottomStart) != self.rtl;
            marker.layout.absolute = Some(AbsolutePosition {
                left: if left {
                    -pull
                } else {
                    size.width + pull - width
                },
                top: if top {
                    -pull
                } else {
                    size.height + pull - height
                },
            });
            *size
        } else {
            Size::new(width, height)
        };
        children.push(marker);
        View::group(key, children).with_layout(Layout {
            width: Some(outer.width),
            height: Some(outer.height),
            ..Default::default()
        })
    }
}

pub struct AppBadgeMotion {
    controller: AppMotionController,
    hidden: bool,
}
impl AppBadgeMotion {
    pub fn new(badge: &AppBadge, reduce_motion: bool) -> Self {
        let spec = AppMotionSpec::new(
            Duration::from_millis(200),
            AppMotionCurve::Cubic(0.2, 0., 0., 1.),
        );
        let hidden = badge.hidden();
        Self {
            controller: AppMotionController::new(spec, if hidden { 0. } else { 1. }, reduce_motion),
            hidden,
        }
    }
    pub fn update(&mut self, badge: &AppBadge, reduce_motion: bool) {
        self.controller.set_reduce_motion(reduce_motion);
        if self.hidden != badge.hidden() {
            self.hidden = badge.hidden();
            self.controller
                .animate_to(if self.hidden { 0. } else { 1. });
        }
    }
    pub fn advance(&mut self, delta: Duration) {
        self.controller.advance(delta);
    }
    pub fn is_animating(&self) -> bool {
        self.controller.is_animating()
    }
}
