//! Decorative device primitives matching material_plus_ui 1.14 (MIT).
use ui_core::model::VectorIcon;
use ui_render::{Affine, Color, Path, Point, Rect, Scene};

pub(super) fn draw(scene: &mut Scene, bounds: Rect, icon: VectorIcon, ink: Color) {
    let (w, h) = (bounds.width(), bounds.height());
    let rgb = |[r, g, b]: [u8; 3]| Color::rgb(r, g, b);
    scene.push_transform(Affine::translate(bounds.origin().to_vec2()));
    match icon {
        VectorIcon::DeviceShell { face, edge, radius } => {
            let r = f64::from(radius).min(w.min(h) / 2.);
            let rect = Rect::new(0., 0., w, h);
            scene.fill_rounded_rect(rect, r, rgb(face));
            if radius == 0 {
                scene.stroke_rounded_rect(rect.inset(-0.5), 0., rgb(edge), 1.);
            } else {
                scene.fill_rounded_rect_border(rect, r, 1., rgb(edge));
            }
        }
        VectorIcon::LaptopBase { face, edge, lip } => {
            // Intersect the sloping sides with the lower circular corners.
            let k = w * 0.02 / h;
            let r = h / 2.;
            let dy = r / (1. + k + (2. * k).sqrt());
            let x = k * dy;
            let control = r - r * dy / (r - x);
            let weight = (1. - dy / h).sqrt();
            let mut path = Path::new();
            path.move_to((w * 0.02, 0.));
            path.line_to((w * 0.98, 0.));
            path.line_to((w - x, h - dy));
            path.conic_to((w - control, h), (w - r, h), weight);
            path.line_to((r, h));
            path.conic_to((control, h), (x, h - dy), weight);
            path.close_path();
            scene.fill_path(path, rgb(face));
            let half = f64::from(lip) / 2.;
            let depth = h * 0.28;
            scene.fill_path(
                Path::rounded_rect_corners(
                    Rect::new(w / 2. - half, 0., w / 2. + half, depth),
                    [0., 0., depth, depth],
                ),
                rgb(edge),
            );
        }
        VectorIcon::AndroidNavigation => {
            let mut back = Path::new();
            back.move_to((h * 0.6, h * 0.08));
            back.line_to((h * 0.18, h * 0.5));
            back.line_to((h * 0.6, h * 0.92));
            scene.stroke_path(back, ink, 2.);
            scene.stroke_circle(Point::new(h * 2.575, h * 0.5), h * 0.375 - 1., ink, 2.);
            scene.stroke_rounded_rect(
                Rect::new(4.55 * h + 1., 0.15 * h + 1., 5.25 * h - 1., 0.85 * h - 1.),
                2.,
                ink,
                2.,
            );
        }
        VectorIcon::DeviceStatus => status(scene, h, ink),
        VectorIcon::MaterialShape { .. } | VectorIcon::LoadingIndicator { .. } => {
            unreachable!("expressive glyphs use their own view box")
        }
        VectorIcon::RingSpinner
        | VectorIcon::SidebarMenu
        | VectorIcon::PopupWedge { .. }
        | VectorIcon::PickerCalendar
        | VectorIcon::PickerClock
        | VectorIcon::PickerRange { .. }
        | VectorIcon::PickerClear
        | VectorIcon::PickerOutline { .. }
        | VectorIcon::CarouselChevron { .. } => {
            unreachable!("non-device glyphs are drawn by the parent dispatcher")
        }
        VectorIcon::AvatarSilhouette => unreachable!("avatar uses its own canvas"),
        VectorIcon::OpeningQuote => unreachable!("quote has its own square canvas"),
    }
    scene.pop_transform();
}

fn status(scene: &mut Scene, h: f64, ink: Color) {
    use std::f64::consts::PI;
    let faint = ink.with_alpha(0.6);
    let bar = (h * 0.18).round().max(1.);
    for (i, share) in [0.4, 0.6, 0.8, 1.].into_iter().enumerate() {
        let x = i as f64 * bar * 1.6;
        scene.fill_rounded_rect(Rect::new(x, h * (1. - share), x + bar, h), 1., ink);
    }
    let center = Point::new(bar * 5.8 + h, h);
    for scale in [1., 0.62] {
        scene.stroke_path(
            Path::circular_arc(center, h * scale - bar / 2., 1.25 * PI, 0.5 * PI),
            ink,
            bar,
        );
    }
    scene.fill_circle(Point::new(center.x, h * 0.87), h * 0.13, ink);
    let x = bar * 5.8 + 2. * h;
    let right = x + 1.9 * h;
    scene.stroke_rounded_rect(Rect::new(x + 0.5, 0.5, right - 0.5, h - 0.5), 2., faint, 0.);
    let pad = bar * 0.6 + 1.;
    scene.fill_rounded_rect(
        Rect::new(x + pad, pad, x + pad + (1.9 * h - 2. * pad) * 0.68, h - pad),
        1.,
        ink,
    );
    scene.fill_rounded_rect(
        Rect::new(right + bar * 0.8, h * 0.3, right + bar * 1.8, h * 0.7),
        0.,
        faint,
    );
}
