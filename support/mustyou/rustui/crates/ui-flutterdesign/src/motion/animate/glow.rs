//! MPAnimateLighting, material_plus_ui 1.14.0 (MIT). Keep the filtered
//! layer behind the child, even when reduced motion replaces the gradient.
use super::*;

impl AppAnimate {
    pub(super) fn glow_view(&self, key: &str, tint: Color) -> View {
        let Lighting {
            corner,
            spread,
            arc,
            blur,
            color,
        } = self.effect
        else {
            unreachable!()
        };
        let (child, size) = self
            .items
            .first()
            .expect("lighting requires a child and its size");
        let bounds = Size::new(size.width + 2. * spread, size.height + 2. * spread);
        let mut glow = View::new(
            format!("{key}.glow"),
            Widget::Surface {
                color,
                radius: corner,
            },
        )
        .with_surface_color(tint.to_rgba8())
        .with_input_excluded()
        .with_semantics_excluded();
        if !self.reduced {
            let rotation =
                self.progress(0, 1) * std::f64::consts::TAU - std::f64::consts::FRAC_PI_2;
            glow = glow.with_surface_sweep(rotation, (arc / 360.) as f32);
        }
        if blur > 0. {
            glow = glow.with_image_blur(blur);
        }
        layer(
            key.into(),
            [
                at(glow, -spread, -spread, bounds),
                at(child.clone(), 0., 0., *size),
            ],
            *size,
        )
    }
}
