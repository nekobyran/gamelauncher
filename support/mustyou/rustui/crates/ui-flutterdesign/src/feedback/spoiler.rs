//! Material Plus UI 1.14.0 MPSpoiler. MIT © 2026 CDGet.
//! An opaque cover is not a security boundary. Content remains mounted so
//! controls retain their state, with focus, input and semantics excluded.
use super::{
    AppSurfaceColor, AppSurfaceVariant, FeedbackSize, footer,
    picker::ControlType,
    surface::{at, radii, sized},
};
use crate::motion::{AppMotionController, AppMotionCurve, AppMotionSpec};
use std::time::Duration;
use ui_core::{ColorRole, Command, Role, Size, View, Widget, model::HitTargetStyle};
use ui_render::CpuRenderer;
pub struct AppSpoiler {
    pub child: (View, Size),
    pub label: String,
    pub hide_label: String,
    pub description: String,
    pub show_description: bool,
    pub label_slot: Option<(View, Size)>,
    pub hide_slot: Option<(View, Size)>,
    pub description_slot: Option<(View, Size)>,
    pub action: Option<(View, Size)>,
    pub reversible: bool,
    pub max_height: Option<f32>,
    pub blur: f32,
    pub padded: bool,
    pub variant: AppSurfaceVariant,
    pub size: FeedbackSize,
    pub color: AppSurfaceColor,
    pub text_scale: f32,
    pub rtl: bool,
    revealed: bool,
    controlled: bool,
    transition: AppMotionController,
}
impl AppSpoiler {
    pub fn new(child: View, size: Size) -> Self {
        Self {
            child: (child, size),
            label: "Reveal".into(),
            hide_label: "Hide".into(),
            description: "Hidden so it is not read by accident".into(),
            show_description: true,
            label_slot: None,
            hide_slot: None,
            description_slot: None,
            action: None,
            reversible: false,
            max_height: None,
            blur: 10.,
            padded: true,
            variant: AppSurfaceVariant::Outlined,
            size: FeedbackSize::Md,
            color: AppSurfaceColor::Primary,
            text_scale: 1.,
            rtl: false,
            revealed: false,
            controlled: false,
            transition: AppMotionController::new(
                AppMotionSpec::new(
                    Duration::from_millis(200),
                    AppMotionCurve::Cubic(0.2, 0., 0., 1.),
                ),
                0.,
                false,
            ),
        }
    }
    pub fn revealed(&self) -> bool {
        self.revealed
    }
    pub fn set_controlled(&mut self, controlled: bool) {
        self.controlled = controlled;
    }
    pub fn set_revealed(&mut self, value: bool, reduced: bool) {
        self.transition.set_reduce_motion(reduced);
        if self.revealed != value {
            self.revealed = value;
            self.transition.animate_to(if value { 1. } else { 0. });
        }
    }
    pub fn command(&mut self, key: &str, command: &Command, reduced: bool) -> Option<bool> {
        let Command::Click { key: id } = command else {
            return None;
        };
        let next = if !self.revealed && self.action.is_none() && id == &format!("{key}.reveal") {
            true
        } else if self.revealed && self.reversible && id == &format!("{key}.hide") {
            false
        } else {
            return None;
        };
        if !self.controlled {
            self.set_revealed(next, reduced);
        }
        Some(next)
    }
    pub fn advance(&mut self, delta: Duration, reduced: bool) -> bool {
        let active = self.transition.is_animating();
        self.transition.set_reduce_motion(reduced);
        self.transition.advance_reference_tween(delta);
        active
    }
    fn text(
        &self,
        key: String,
        font: &mut CpuRenderer,
        text: &str,
        style: ControlType,
        ink: ColorRole,
    ) -> (View, Size) {
        let width = style.width(font, text, self.text_scale, self.rtl);
        (
            style.text(key, text, ink, Some(self.rtl)),
            Size::new(width, (style.line * self.text_scale).round()),
        )
    }
    fn button(&self, key: &str, font: &mut CpuRenderer, hide: bool, limit: f32) -> (View, Size) {
        let name = if hide { "hide" } else { "reveal" };
        let id = format!("{key}.{name}");
        let i = self.size as usize;
        let [accent, _, container, on_container] = self.color.roles();
        let ink = if hide { accent } else { on_container };
        let label = if hide { &self.hide_label } else { &self.label };
        let slot = if hide {
            &self.hide_slot
        } else {
            &self.label_slot
        };
        let style = if i < 2 {
            ControlType::LABEL
        } else {
            ControlType {
                size: 16.,
                line: 24.,
                weight: 500.,
                tracking: 0.15,
            }
        };
        let (text, s) = slot
            .clone()
            .unwrap_or_else(|| self.text(format!("{id}.caption"), font, label, style, ink));
        let width = limit.min(s.width + 2. * [12., 16., 24., 32., 40.][i]);
        let height = self.size.control_height().max(s.height);
        let radius = height / 2.;
        let hit = View::new(
            id.clone(),
            Widget::HitTarget {
                label: label.clone(),
            },
        )
        .with_semantic_expanded(hide)
        .with_semantic_role(Role::Button)
        .with_hit_target_style(
            HitTargetStyle::new(ink, radius, 0.08, 0.1, 0.1).with_keyboard_focus_only(),
        );
        let body = View::new(
            format!("{id}.button"),
            Widget::Surface {
                color: container,
                radius,
            },
        )
        .with_surface_alpha(if hide { 0. } else { 1. })
        .with_children([
            at(hit, 0., 0., width, height),
            at(
                text.with_input_excluded().with_semantics_excluded(),
                (width - s.width) / 2.,
                (height - s.height) / 2.,
                s.width,
                s.height,
            ),
        ]);
        (body, Size::new(width, height))
    }
    pub fn view(&self, key: &str, font: &mut CpuRenderer, width: f32) -> View {
        use AppSurfaceVariant::*;
        let open = self.revealed;
        let pad = self.size.sheet_padding(0);
        let inset = if self.padded { pad } else { 0. };
        let available = (width - 2. * pad).max(0.);
        let (child, cs) = &self.child;
        let full = cs.height + 2. * inset;
        let base = if open {
            full
        } else {
            full.min(self.max_height.unwrap_or(full))
        };
        let mut tile = at(
            child.clone(),
            inset,
            inset,
            (width - 2. * inset).max(0.),
            cs.height,
        );
        if !open {
            tile = tile.with_input_excluded().with_semantics_excluded();
        }
        let mut holder = View::group(format!("{key}.inner"), [tile]);
        if self.max_height.is_some() && !open {
            holder = holder.with_hard_clip_rect();
        }
        let sigma = self.blur * (1. - self.transition.progress().clamped() as f32);
        let layer = View::group(format!("{key}.filtered"), [at(holder, 0., 0., width, base)])
            .with_image_blur(sigma);
        let mut body = vec![at(layer, 0., 0., width, base)];
        let mut height = base;
        if self.reversible {
            let (hide, size) = self.button(key, font, true, available);
            if open {
                body.push(at(
                    hide,
                    if self.rtl {
                        pad
                    } else {
                        width - pad - size.width
                    },
                    base,
                    size.width,
                    size.height,
                ));
            }
            height += size.height + pad;
        }
        let mut layers = Vec::new();
        let mut cover = Vec::new();
        let mut cover_h = 0.;
        if !open {
            if self.show_description {
                let (description, s) = self.description_slot.clone().unwrap_or_else(|| {
                    self.text(
                        format!("{key}.notice"),
                        font,
                        &self.description,
                        ControlType::SMALL,
                        ColorRole::OnSurfaceVariant,
                    )
                });
                let w = s.width.min(available);
                cover.push(at(description, (width - w) / 2., 0., w, s.height));
                cover_h = s.height + 8.;
            }
            let (action, s) = self
                .action
                .clone()
                .unwrap_or_else(|| self.button(key, font, false, available));
            cover.push(at(
                action,
                (width - s.width) / 2.,
                cover_h,
                s.width,
                s.height,
            ));
            cover_h += s.height;
        }
        let frame = height.max(if open { 0. } else { cover_h + pad * 2. });
        layers.push(at(
            View::group(format!("{key}.sheet"), body),
            0.,
            (frame - height) / 2.,
            width,
            height,
        ));
        if !open {
            let veil = View::new(
                format!("{key}.scrim"),
                Widget::Surface {
                    color: ColorRole::Surface,
                    radius: 0.,
                },
            )
            .with_surface_alpha(0.55)
            .with_semantics_excluded()
            .with_input_excluded();
            layers.push(at(veil, 0., 0., width, frame));
            layers.push(at(
                View::group(format!("{key}.cover"), cover),
                0.,
                (frame - cover_h) / 2.,
                width,
                cover_h,
            ));
        }
        let ink = match self.variant {
            Text | Outlined => ColorRole::Surface,
            Filled => ColorRole::SurfaceContainerHighest,
            Tonal => ColorRole::SurfaceContainer,
            Elevated => ColorRole::SurfaceContainerLow,
        };
        let clip = View::group(format!("{key}.clip"), layers).with_clip_radii(radii(12.));
        let mut outer = View::new(
            key.to_owned(),
            Widget::Surface {
                color: ink,
                radius: 12.,
            },
        )
        .with_children([at(clip, 0., 0., width, frame)]);
        if matches!(self.variant, Text | Outlined) {
            outer = outer.with_surface_alpha(0.);
        }
        if self.variant == Outlined {
            outer = outer.with_surface_border(ColorRole::OutlineVariant, 1., 1.);
        }
        if self.variant == Elevated {
            outer = outer.with_box_shadows(footer::shadows(1));
        }
        sized(outer, width, frame)
    }
}
