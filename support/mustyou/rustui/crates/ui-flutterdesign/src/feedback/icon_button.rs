//! Material Plus 1.14.0 MPIconButton. The icon-only variant of MPButton has
//! square constraints and uses the size ladder independently of density.
use super::{
    AppSurfaceColor, AppSurfaceVariant, FeedbackSize, footer,
    surface::{at, sized},
};
use std::time::Duration;
use ui_core::{
    ColorRole, Command, MaterialIcon, Role, View, Widget,
    model::{HitTargetStyle, VectorIcon},
};

pub struct AppIconButton {
    pub icon: MaterialIcon,
    pub label: String,
    pub variant: AppSurfaceVariant,
    pub size: FeedbackSize,
    pub color: AppSurfaceColor,
    pub disabled: bool,
    pub loading: bool,
    pub loading_label: String,
    pub autofocus: bool,
    pub child: Option<View>,
    pub hovered: bool,
    phase: Duration,
}
impl AppIconButton {
    pub fn new(label: impl Into<String>, icon: MaterialIcon) -> Self {
        Self {
            icon,
            label: label.into(),
            variant: AppSurfaceVariant::Text,
            size: FeedbackSize::Md,
            color: AppSurfaceColor::Primary,
            disabled: false,
            loading: false,
            loading_label: "Loading".into(),
            autofocus: false,
            child: None,
            hovered: false,
            phase: Duration::ZERO,
        }
    }
    pub fn advance(&mut self, delta: Duration, reduce_motion: bool) -> bool {
        if !self.loading {
            self.phase = Duration::ZERO;
            return false;
        }
        if reduce_motion {
            return false;
        }
        self.phase = Duration::from_nanos(
            ((self.phase.as_nanos() + delta.as_nanos()) % 1_000_000_000) as u64,
        );
        true
    }
    pub fn handles(&self, key: &str, command: &Command) -> bool {
        !self.disabled && !self.loading && matches!(command,Command::Click{key:id} if id==key)
    }
    pub fn view(&self, key: &str) -> View {
        self.mount(key, None)
    }
    pub(super) fn mount(&self, key: &str, symbol: Option<VectorIcon>) -> View {
        use AppSurfaceVariant::*;
        let extent = self.size.control_height();
        let glyph = self.size.control_icon();
        let [accent, on_accent, container, on_container] = self.color.roles();
        let (base, ink) = match self.variant {
            Filled => (Some(accent), on_accent),
            Tonal => (Some(container), on_container),
            Elevated => (Some(ColorRole::SurfaceContainerLow), accent),
            Outlined | Text => (None, accent),
        };
        let fill = if self.disabled {
            ColorRole::OnSurface
        } else {
            base.unwrap_or(ColorRole::Surface)
        };
        let ink = if self.disabled {
            ColorRole::OnSurface
        } else {
            ink
        };
        let alpha = if base.is_none() {
            0.
        } else if self.disabled {
            0.12
        } else {
            1.
        };
        let radius = extent / 2.;
        let mut surface = View::new(
            format!("{key}.face"),
            Widget::Surface {
                color: fill,
                radius,
            },
        )
        .with_surface_alpha(alpha)
        .with_semantics_excluded()
        .with_input_excluded();
        if self.variant == Outlined {
            surface = if self.disabled {
                surface.with_surface_border(ColorRole::OnSurface, 1., 0.12)
            } else {
                surface.with_surface_border(ColorRole::Outline, 1., 1.)
            };
        }
        if self.variant == Elevated && !self.disabled {
            surface = surface.with_box_shadows(footer::shadows(if self.hovered && !self.loading {
                2
            } else {
                1
            }));
        }
        let id = format!("{key}.icon");
        let graphic = if self.loading {
            let spin = Widget::VectorIcon {
                icon: VectorIcon::RingSpinner,
                size: glyph,
                color: ink,
                alpha: 255,
            };
            View::new(id, spin)
                .with_rotation(
                    self.phase.as_secs_f64() * std::f64::consts::TAU,
                    glyph / 2.,
                    glyph / 2.,
                )
                .with_semantic_role(Role::Progress)
                .with_semantic_value(self.loading_label.clone())
                .disabled(self.disabled)
        } else if let Some(child) = &self.child {
            child.clone().with_semantics_excluded()
        } else {
            let icon = symbol.map_or(
                Widget::Icon {
                    icon: self.icon,
                    size: glyph,
                    color: ink,
                },
                |icon| Widget::VectorIcon {
                    icon,
                    size: glyph,
                    color: ink,
                    alpha: 255,
                },
            );
            View::new(id, icon)
                .disabled(self.disabled)
                .with_semantics_excluded()
        };
        let mut style = HitTargetStyle::new(ink, radius, 0.08, 0.1, 0.1).with_keyboard_focus_only();
        style.autofocus = self.autofocus;
        let button = View::new(
            key.to_owned(),
            Widget::HitTarget {
                label: self.label.clone(),
            },
        )
        .with_hit_target_style(style)
        .disabled(self.disabled || self.loading);
        let inset = (extent - glyph) / 2.;
        sized(
            View::group(
                format!("{key}.box"),
                [
                    at(surface, 0., 0., extent, extent),
                    at(button, 0., 0., extent, extent),
                    at(graphic.with_input_excluded(), inset, inset, glyph, glyph),
                ],
            ),
            extent,
            extent,
        )
    }
}
