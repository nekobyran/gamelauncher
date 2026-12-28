//! Material UI 1.14.0 MaterialShapeBorder and LoadingIndicator.
//! Copyright 2013 The Flutter Authors. See main/docs/third-party/material-ui-LICENSE.txt.
mod data;
use data::{FIT, MORPHS, SHAPES};
use ui_core::model::MaterialShape;
use ui_render::{Affine, Color, Path, Point, Rect, Scene};

pub(super) fn shape(
    scene: &mut Scene,
    bounds: Rect,
    kind: MaterialShape,
    squash: f64,
    color: Color,
) {
    let side = bounds.width().min(bounds.height());
    let w = side + squash * (bounds.width() - side);
    let h = side + squash * (bounds.height() - side);
    let origin = bounds.center() - (w / 2., h / 2.);
    // MaterialShapeBorder transforms the float path before painting. Its
    // scale and translation round independently. A fused operation changes
    // collinearity on shallow arcs and can switch the convex scan converter.
    let at = |x: f64, y: f64| {
        Point::new(
            f64::from(x as f32 * w as f32 + origin.x as f32),
            f64::from(y as f32 * h as f32 + origin.y as f32),
        )
    };
    let mut path = Path::new();
    let segments = SHAPES[kind as usize];
    let start = segments.last().unwrap();
    path.move_to(at(start[4], start[5]));
    for &[a, b, c, d, x, y] in segments {
        path.curve_to(at(a, b), at(c, d), at(x, y));
    }
    path.close_path();
    scene.fill_path(path, color);
}

pub(super) fn loading(
    scene: &mut Scene,
    bounds: Rect,
    morph: u8,
    progress: f64,
    rotation: f64,
    color: Color,
) {
    let (from, to) = MORPHS[usize::from(morph)];
    // Cubic anchors and control points are first recorded as local floats.
    // Flutter centers path.getBounds(), which includes the control points.
    let segment = |i: usize| {
        std::array::from_fn::<_, 6, _>(|j| {
            f64::from((from[i][j] * (1. - progress) + to[i][j] * progress) as f32)
        })
    };
    let mut path = Path::new();
    let [_, _, _, _, x, y] = segment(from.len() - 1);
    path.move_to((x, y));
    for i in 0..from.len() {
        let [a, b, c, d, x, y] = segment(i);
        path.curve_to((a, b), (c, d), (x, y));
    }
    path.close_path();
    let box_ = path.as_bez_path().control_box();
    let side = bounds.width().min(bounds.height()) * (FIT * (38. / 48.));
    let pivot = bounds.center();
    scene.push_transform(Affine::translate(pivot.to_vec2()));
    scene.push_transform(Affine::rotate(rotation));
    scene.push_transform(Affine::scale(side));
    scene.push_transform(Affine::translate(-box_.center().to_vec2()));
    scene.fill_path(path, color);
    for _ in 0..4 {
        scene.pop_transform();
    }
}
