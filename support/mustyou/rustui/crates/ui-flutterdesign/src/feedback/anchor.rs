//! Anchor links, Material Plus UI 1.14.0 MPAnchor. MIT © 2026 CDGet.
use super::{
    AppSurfaceColor, FeedbackSize,
    surface::{at, sized},
};
use crate::motion::{AppMotionController, AppMotionCurve, AppMotionSpec};
use std::time::Duration;
use ui_core::{ColorRole, Command, Role, Size, TextFormat, View, Widget, model::HitTargetStyle};

#[derive(Clone)]
pub struct AppAnchorItem {
    pub target: String,
    pub label: String,
    pub depth: usize,
    pub content: Option<(View, Size)>,
}
impl AppAnchorItem {
    pub fn new(target: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            target: target.into(),
            label: label.into(),
            depth: 0,
            content: None,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum AppAnchorEvent {
    Changed(Option<String>),
    Jump { target: String, offset: f32 },
}
pub struct AppAnchor {
    pub items: Vec<AppAnchorItem>,
    pub offset: f32,
    pub rail: bool,
    pub size: FeedbackSize,
    pub color: AppSurfaceColor,
    pub density: i8,
    pub rtl: bool,
    pub semantic_label: String,
    pub hovered: Option<usize>,
    controlled: Option<String>,
    tracked: Option<String>,
    motion: Vec<AppMotionController>,
}
impl AppAnchor {
    pub fn new(items: impl IntoIterator<Item = AppAnchorItem>) -> Self {
        let items: Vec<_> = items.into_iter().collect();
        let motion = (0..items.len()).map(|_| Self::transition()).collect();
        Self {
            items,
            offset: 0.,
            rail: true,
            size: FeedbackSize::Md,
            color: AppSurfaceColor::Primary,
            density: 0,
            rtl: false,
            semantic_label: "On this page".into(),
            hovered: None,
            controlled: None,
            tracked: None,
            motion,
        }
    }
    fn transition() -> AppMotionController {
        AppMotionController::new(
            AppMotionSpec::new(
                Duration::from_millis(200),
                AppMotionCurve::Cubic(0.2, 0., 0., 1.),
            ),
            0.,
            false,
        )
    }
    pub fn active(&self) -> Option<&str> {
        self.controlled.as_deref().or(self.tracked.as_deref())
    }
    fn sync(&mut self, reduced: bool) {
        self.motion.resize_with(self.items.len(), Self::transition);
        let active = self.controlled.as_ref().or(self.tracked.as_ref());
        for (item, anim) in self.items.iter().zip(&mut self.motion) {
            anim.set_reduce_motion(reduced);
            let value = if active == Some(&item.target) { 1. } else { 0. };
            if anim.progress().clamped() != value || anim.is_animating() {
                anim.animate_to(value);
            }
        }
    }
    pub fn set_active(&mut self, target: Option<String>, reduced: bool) {
        self.controlled = target;
        self.sync(reduced);
    }
    /// Call once after layout. Tops are relative to the viewport. A missing
    /// target is detached, not a heading at the origin.
    pub fn observe(
        &mut self,
        pixels: f32,
        maximum: f32,
        top: impl Fn(&str) -> Option<f32>,
        reduced: bool,
    ) -> Option<AppAnchorEvent> {
        if self.controlled.is_some() {
            return None;
        }
        let next = if pixels >= maximum - 2. {
            self.items.last()
        } else {
            self.items
                .iter()
                .rev()
                .find(|item| top(&item.target).is_some_and(|y| y <= self.offset + 1.))
        }
        .map(|item| item.target.clone());
        if self.tracked == next {
            return None;
        }
        self.tracked = next.clone();
        self.sync(reduced);
        Some(AppAnchorEvent::Changed(next))
    }
    /// The host owns the target viewport and applies its jump immediately.
    pub fn command(
        &self,
        key: &str,
        command: &Command,
        range: std::ops::RangeInclusive<f32>,
        reveal: impl Fn(&str) -> Option<f32>,
    ) -> Option<AppAnchorEvent> {
        let Command::Click { key: id } = command else {
            return None;
        };
        let item = self
            .items
            .iter()
            .find(|item| *id == format!("{key}.{}", item.target))?;
        let offset = (reveal(&item.target)? - self.offset).clamp(*range.start(), *range.end());
        Some(AppAnchorEvent::Jump {
            target: item.target.clone(),
            offset,
        })
    }
    pub fn advance(&mut self, delta: Duration, reduced: bool) -> bool {
        let mut active = false;
        for anim in &mut self.motion {
            active |= anim.is_animating();
            anim.set_reduce_motion(reduced);
            anim.advance_reference_tween(delta);
        }
        active
    }
    pub fn view(&self, key: &str, width: f32) -> View {
        let size = self.size as usize;
        let pad =
            ([4_f32, 4., 6., 8., 10.][size] + 2. * f32::from(self.density.clamp(-3, 0))).max(2.);
        let step = [8., 10., 12., 14., 16.][size];
        let (font, line, tracking) = if size < 2 {
            (14., 20., 0.1)
        } else {
            (16., 24., 0.15)
        };
        let accent = self.color.roles()[0];
        let mut rows = Vec::new();
        let mut y = 0.;
        let rail = |id: String, x, y, h, ink| {
            let stroke = View::new(
                id,
                Widget::Surface {
                    color: ink,
                    radius: 0.,
                },
            )
            .with_semantics_excluded()
            .with_input_excluded();
            at(stroke, x, y, 1., h)
        };
        let logical = |x: f32, w: f32| if self.rtl { width - x - w } else { x };
        for (i, item) in self.items.iter().enumerate() {
            let id = format!("{key}.{}", item.target);
            let depth = (step * item.depth as f32).min(width);
            let start = depth + if self.rail { 13. } else { 0. };
            let label_width = (width - start).max(0.);
            let active = self.active() == Some(item.target.as_str());
            let t = self
                .motion
                .get(i)
                .map_or(if active { 1. } else { 0. }, |m| {
                    m.progress().clamped() as f32
                });
            let label_h = item.content.as_ref().map_or(line, |(_, s)| s.height);
            let height = label_h + 2. * pad;
            if self.rail && t > 0. {
                rows.push(
                    rail(
                        format!("{id}.active"),
                        logical(depth, 1.),
                        y,
                        height,
                        accent,
                    )
                    .with_surface_alpha(t),
                );
            }
            let child = if let Some((content, _)) = &item.content {
                content.clone()
            } else {
                let base = if self.hovered == Some(i) {
                    ColorRole::OnSurface
                } else {
                    ColorRole::OnSurfaceVariant
                };
                View::new(
                    format!("{id}.text"),
                    Widget::Text {
                        text: item.label.clone(),
                        size: font,
                        color: base,
                        heading: false,
                    },
                )
                .with_text_format(TextFormat {
                    weight: 500.,
                    letter_spacing: tracking,
                    line_height: Some(line / font),
                    color_blend: Some((accent, t)),
                    rtl: Some(self.rtl),
                    platform_even_leading: true,
                    overflow: ui_core::TextOverflow::Ellipsis,
                    ..Default::default()
                })
            };
            rows.push(at(
                child.with_semantics_excluded().with_input_excluded(),
                logical(start, label_width),
                y + pad,
                label_width,
                label_h,
            ));
            let target = View::new(
                id,
                Widget::HitTarget {
                    label: item.label.clone(),
                },
            )
            .with_semantic_role(Role::Link)
            .with_semantic_selected(active)
            .with_hit_target_style(
                HitTargetStyle::new(ColorRole::Secondary, 4., 0., 0.1, 0.)
                    .with_keyboard_focus_only(),
            );
            rows.push(at(
                target,
                logical(depth, width - depth),
                y,
                width - depth,
                height,
            ));
            y += height;
        }
        if self.rail {
            rows.insert(
                0,
                rail(
                    format!("{key}.rail"),
                    logical(0., 1.),
                    0.,
                    y,
                    ColorRole::OutlineVariant,
                ),
            );
        }
        sized(View::group(key.to_owned(), rows), width, y)
            .with_semantic_role(Role::Region)
            .with_semantic_value(self.semantic_label.clone())
    }
}
