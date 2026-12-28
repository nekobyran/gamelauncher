//! MPPill, Material Plus UI 1.14.0. MIT © 2026 CDGet.
use super::{
    AppSurfaceColor, AppSurfaceVariant, FeedbackSize, footer,
    surface::{at, sized},
};
use crate::motion::{AppMotionController, AppMotionCurve, AppMotionSpec};
use std::time::Duration;
use ui_core::{ColorRole, Command, Role, Size, View, Widget, model::HitTargetStyle};

/// Slots carry their measured natural size. The end action remains independent
/// of the central row's hit target, including when details are collapsed.
pub struct AppPill {
    pub title: Option<(View, Size)>,
    pub description: Option<(View, Size)>,
    pub child: Option<(View, Size)>,
    pub start_icon: Option<(View, Size)>,
    pub end_icon: Option<(View, Size)>,
    pub details: Option<(View, Size)>,
    pub variant: AppSurfaceVariant,
    pub color: AppSurfaceColor,
    pub size: FeedbackSize,
    pub rtl: bool,
    pub action: Option<String>,
    pub autofocus: bool,
    expanded: bool,
    fold: AppMotionController,
}
impl Default for AppPill {
    fn default() -> Self {
        Self {
            title: None,
            description: None,
            child: None,
            start_icon: None,
            end_icon: None,
            details: None,
            variant: AppSurfaceVariant::Filled,
            color: AppSurfaceColor::Secondary,
            size: FeedbackSize::Md,
            rtl: false,
            action: None,
            autofocus: false,
            expanded: false,
            fold: AppMotionController::new(
                AppMotionSpec::new(
                    Duration::from_millis(200),
                    AppMotionCurve::Cubic(0.2, 0., 0., 1.),
                ),
                0.,
                false,
            ),
        }
    }
}
impl AppPill {
    pub fn new(child: View, size: Size) -> Self {
        Self {
            child: Some((child, size)),
            ..Default::default()
        }
    }
    pub fn expanded(&self) -> bool {
        self.expanded
    }
    pub fn set_expanded(&mut self, value: bool, reduced: bool) {
        self.fold.set_reduce_motion(reduced);
        if value != self.expanded {
            self.expanded = value;
            self.fold.animate_to(if value { 1. } else { 0. });
        }
    }
    pub fn advance(&mut self, delta: Duration, reduced: bool) -> bool {
        let active = self.fold.is_animating();
        self.fold.set_reduce_motion(reduced);
        self.fold.advance_reference_tween(delta);
        active
    }
    pub fn handles(&self, key: &str, command: &Command) -> bool {
        self.action.is_some() && matches!(command,Command::Click{key:clicked} if clicked==key)
    }
    fn paint(&self) -> (ColorRole, ColorRole, u8) {
        use AppSurfaceVariant::*;
        let [accent, on_accent, container, on_container] = self.color.roles();
        match self.variant {
            Filled => (accent, on_accent, 2),
            Tonal => (container, on_container, 2),
            Elevated => (ColorRole::SurfaceContainerLow, accent, 2),
            Text | Outlined => (ColorRole::SurfaceContainer, ColorRole::OnSurface, 1),
        }
    }
    pub fn view(&self, key: &str) -> View {
        let (fill, ink, level) = self.paint();
        let i = self.size as usize;
        let stroke = if self.variant == AppSurfaceVariant::Outlined {
            1.
        } else {
            0.
        };
        let pad = self.size.sheet_padding(0);
        let icon = self.size.control_icon();
        let middle_pad = [16., 20., 24., 32., 40.][i];
        let middle = [
            self.title.as_ref(),
            self.description.as_ref(),
            self.child.as_ref(),
        ];
        let has_middle = middle.iter().any(Option::is_some);
        let mut mid = Size::new(0., 0.);
        for (_, s) in middle.into_iter().flatten() {
            mid.width = mid.width.max(s.width);
            mid.height += s.height;
        }
        let inner = if has_middle {
            mid.width + 2. * middle_pad
        } else {
            0.
        };
        let leading = if self.start_icon.is_some() { icon } else { 0. };
        let gap = if leading > 0. && has_middle {
            [6., 8., 8., 10., 12.][i]
        } else {
            0.
        };
        let finish = self.end_icon.as_ref().map_or(0., |(_, s)| s.width + 4.);
        let end_pad = if self.action.is_some() || self.end_icon.is_none() {
            pad
        } else {
            0.
        };
        let row_width = pad + leading + gap + inner + end_pad;
        let min_height = self.size.control_height();
        let row_h = min_height.max(8. + mid.height.max(leading));
        let height = self
            .end_icon
            .as_ref()
            .map_or(row_h, |(_, s)| row_h.max(s.height));
        let total = (row_width + finish).max(
            self.details
                .as_ref()
                .map_or(0., |(_, s)| s.width + pad * 2.),
        );
        let progress = self.fold.progress().clamped() as f32;
        let radius = min_height * 0.5 + (28. - min_height * 0.5) * progress;
        let x = |start: f32, w: f32| stroke + if self.rtl { total - start - w } else { start };
        let mut parts = Vec::new();
        let center = |h: f32| stroke + (height - h) * 0.5;
        // IntrinsicWidth stretches the row. A non-interactive pill
        // keeps the flexible middle at the logical start of that row.
        let origin = pad;
        if let Some((glyph, s)) = &self.start_icon {
            let scale = (icon / s.width).min(icon / s.height).min(1.);
            let mut glyph = glyph.clone();
            if let Widget::Icon { color, .. } = &mut glyph.widget {
                *color = ink;
            }
            if scale != 1. {
                glyph = glyph.with_scale(scale, scale, s.width / 2., s.height / 2.);
            }
            let glyph = at(
                glyph,
                (icon - s.width) * 0.5,
                (icon - s.height) * 0.5,
                s.width,
                s.height,
            );
            let circle = View::group(format!("{key}.start"), [glyph])
                .with_clip_radii(super::surface::radii(icon / 2.));
            parts.push(at(circle, x(origin, icon), center(icon), icon, icon));
        }
        let mut top = center(mid.height);
        for (index, item) in middle.into_iter().enumerate() {
            let Some((child, s)) = item else { continue };
            let mut view = child.clone();
            if let Widget::Text { color, .. } = &mut view.widget {
                *color = ink;
                if index == 1 {
                    view = view.with_opacity(0.72);
                }
            }
            parts.push(at(
                view,
                x(origin + leading + gap + (inner - s.width) * 0.5, s.width),
                top,
                s.width,
                s.height,
            ));
            top += s.height;
        }
        if let Some(label) = &self.action {
            let mut style =
                HitTargetStyle::new(ink, radius, 0.08, 0.1, 0.1).with_keyboard_focus_only();
            style.autofocus = self.autofocus;
            let mut target = View::new(
                key.to_owned(),
                Widget::HitTarget {
                    label: label.clone(),
                },
            )
            .with_hit_target_style(style)
            .with_semantic_role(Role::Button);
            if self.details.is_some() {
                target = target.with_semantic_expanded(self.expanded);
            }
            parts.push(at(
                target,
                x(0., total - finish),
                center(row_h),
                total - finish,
                row_h,
            ));
        }
        if let Some((end, s)) = &self.end_icon {
            parts.push(at(
                end.clone(),
                x(total - finish, s.width),
                center(s.height),
                s.width,
                s.height,
            ));
        }
        let mut bottom = 0.;
        if let Some((details, s)) = &self.details {
            bottom = (s.height + 8.) * progress;
            let width = s.width.min((total - 2. * pad).max(0.));
            let mut block = at(details.clone(), (total - width) * 0.5, 0., width, s.height);
            if !self.expanded {
                block = block.with_input_excluded().with_semantics_excluded();
            }
            let clip = View::group(format!("{key}.fold"), [block]).with_hard_clip_rect();
            parts.push(at(clip, stroke, height + stroke, total, bottom));
        }
        let w = total + 2. * stroke;
        let h = height + bottom + 2. * stroke;
        let content = View::group(format!("{key}.content"), parts)
            .with_clip_radii(super::surface::radii(radius));
        let mut sheet = View::new(
            format!("{key}.pill"),
            Widget::Surface {
                color: fill,
                radius,
            },
        )
        .with_children([at(content, 0., 0., w, h)])
        .with_box_shadows(footer::shadows(level));
        if stroke > 0. {
            sheet = sheet
                .with_surface_border(ColorRole::Outline, stroke, 1.)
                .with_surface_fill_bounds(ui_core::Bounds::new(
                    stroke / 2.,
                    stroke / 2.,
                    w - stroke,
                    h - stroke,
                ));
        }
        sized(sheet, w, h)
    }
}
