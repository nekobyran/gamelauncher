//! Material Plus 1.14.0 MPGlyph and MPFieldShell. MIT, see
//! main/docs/third-party/material-plus-ui-LICENSE.txt.
use super::*;
use ui_core::model::VectorIcon;
use ui_render::Path;

pub(super) fn draw(scene: &mut Scene, bounds: Rect, icon: VectorIcon, ink: Color) {
    use VectorIcon::*;
    scene.push_transform(Affine::translate(bounds.origin().to_vec2()));
    if let PickerOutline {
        stroke,
        gap_start,
        gap_end,
    } = icon
    {
        let width = f64::from(stroke);
        let box_ = Rect::new(0., 0., bounds.width(), bounds.height());
        let draw = |scene: &mut Scene| {
            scene.stroke_rounded_rect(box_.inset(-width / 2.), 4., ink, width);
        };
        if gap_end > gap_start {
            let x0 = f64::from(f32::from_bits(gap_start));
            let x1 = f64::from(f32::from_bits(gap_end));
            // The cutout is transparent even on a non-uniform backdrop.
            let mut clip = Path::new();
            clip.move_to((-1., -1.));
            clip.line_to((x0, -1.));
            clip.line_to((x0, width + 0.5));
            clip.line_to((x1, width + 0.5));
            clip.line_to((x1, -1.));
            clip.line_to((box_.x1 + 1., -1.));
            clip.line_to((box_.x1 + 1., box_.y1 + 1.));
            clip.line_to((-1., box_.y1 + 1.));
            clip.close_path();
            scene.push_clip_path_hard(clip);
            draw(scene);
            scene.pop_clip();
        } else {
            draw(scene);
        }
        scene.pop_transform();
        return;
    }
    let side = bounds.width().min(bounds.height());
    scene.push_transform(Affine::scale(side / 16.));
    let mut path = Path::new();
    let w = std::f64::consts::FRAC_1_SQRT_2;
    match icon {
        PickerCalendar => {
            path = Path::rounded_rect_corners_outline(Rect::new(2.25, 3.25, 13.75, 13.75), [2.; 4]);
            path.move_to((2.25, 6.5));
            path.line_to((13.75, 6.5));
            for x in [5.5, 10.5] {
                path.move_to((x, 1.75));
                path.line_to((x, 4.25));
            }
        }
        PickerClock => {
            path.move_to((14.25, 8.));
            path.conic_to((14.25, 14.25), (8., 14.25), w);
            path.conic_to((1.75, 14.25), (1.75, 8.), w);
            path.conic_to((1.75, 1.75), (8., 1.75), w);
            path.conic_to((14.25, 1.75), (14.25, 8.), w);
            path.close_path();
            path.move_to((8., 4.5));
            path.line_to((8., 8.));
            path.line_to((10.4, 9.6));
        }
        PickerRange { rtl } => {
            let p = |x, y| if rtl { (16. - x, 16. - y) } else { (x, y) };
            path.move_to(p(3., 8.));
            path.line_to(p(13., 8.));
            path.move_to(p(9.5, 4.5));
            path.line_to(p(13., 8.));
            path.line_to(p(9.5, 11.5));
        }
        PickerClear => {
            path.move_to((4.5, 4.5));
            path.line_to((11.5, 11.5));
            path.move_to((11.5, 4.5));
            path.line_to((4.5, 11.5));
        }
        _ => unreachable!("only picker symbols use this viewport"),
    }
    scene.stroke_path_rounded(
        path,
        ink,
        if matches!(icon, PickerClear) {
            1.75
        } else {
            1.3
        },
    );
    scene.pop_transform();
    scene.pop_transform();
}
