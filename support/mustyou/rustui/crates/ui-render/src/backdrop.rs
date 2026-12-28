use std::sync::Arc;

use crate::{Affine, Color, Rect};
use vello_common::{
    filter_effects::{EdgeMode, Filter, FilterPrimitive},
    paint::{Image, ImageSource},
    peniko::ImageSampler,
    pixmap::Pixmap,
};
use vello_cpu::{RenderContext, RenderSettings, Resources};

pub(crate) fn device_sigma(transform: Affine, sigma: f32) -> [f32; 2] {
    let [xx, yx, xy, yy, ..] = transform.as_coeffs();
    [xx.hypot(xy) as f32 * sigma, yx.hypot(yy) as f32 * sigma]
}

pub(crate) fn blur_pixmap(snapshot: Pixmap, sigma: [f32; 2]) -> Pixmap {
    let (width, height) = (snapshot.width(), snapshot.height());
    let mut context = RenderContext::new_with(
        width,
        height,
        RenderSettings {
            num_threads: 0,
            ..Default::default()
        },
    );
    let filter = Filter::from_primitive(FilterPrimitive::GaussianBlur {
        std_deviation_x: sigma[0],
        std_deviation_y: sigma[1],
        edge_mode: EdgeMode::Mirror,
    });
    context.push_filter_layer(filter);
    context.set_paint(Image {
        image: ImageSource::Pixmap(Arc::new(snapshot)),
        sampler: ImageSampler::default(),
    });
    context.fill_rect(&Rect::new(0.0, 0.0, f64::from(width), f64::from(height)));
    context.pop_layer();
    let mut filtered = Pixmap::new(width, height);
    context.render(&mut filtered, &mut Resources::new());
    filtered
}

pub(crate) fn tint_pixmap(pixmap: &mut Pixmap, tint: Color) {
    let [r, g, b, a] = tint.to_rgba8().map(u16::from);
    if a == 0 {
        return;
    }
    let source = [r * a, g * a, b * a, 255 * a];
    for pixel in pixmap.data_as_u8_slice_mut().as_chunks_mut::<4>().0 {
        for (channel, source) in pixel.iter_mut().zip(source) {
            *channel = ((source + u16::from(*channel) * (255 - a) + 127) / 255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Affine, Color, CpuRenderer, PixelBuffer, Rect, Scene, SkiaCpuRenderer};

    fn pixel(frame: &PixelBuffer, x: usize, y: usize) -> [u8; 4] {
        let offset = (y * frame.width as usize + x) * 4;
        frame.rgba[offset..offset + 4].try_into().unwrap()
    }

    #[test]
    fn backdrop_filters_prior_pixels_inside_the_clip_and_leaves_later_draws_sharp() {
        fn scene(filtered: bool) -> Scene {
            let mut scene = Scene::default();
            let red = Color::rgb(255, 0, 0);
            let green = Color::rgb(0, 255, 0);
            let blue = Color::rgb(0, 0, 255);
            let transparent = Color::rgba(0, 0, 0, 0);
            scene.fill_rect(Rect::new(0.0, 0.0, 60.0, 40.0), 0.0, blue);
            scene.push_transform(Affine::translate((4.0, 0.0)));
            scene.push_clip(Rect::new(5.0, 0.0, 48.0, 40.0));
            scene.push_opacity(0.7);
            scene.fill_rect(Rect::new(9.0, 0.0, 25.0, 40.0), 0.0, red);
            scene.fill_rect(Rect::new(25.0, 0.0, 48.0, 40.0), 0.0, green);
            if filtered {
                scene.backdrop_blur(Rect::new(4.0, 10.0, 42.0, 30.0), 4.0, transparent);
                scene.push_clip_path(crate::BezPath::new());
                scene.backdrop_blur(
                    Rect::new(0.0, 0.0, 60.0, 40.0),
                    4.0,
                    Color::rgb(255, 255, 255),
                );
                scene.pop_clip();
            }
            scene.pop_opacity();
            scene.pop_clip();
            scene.pop_transform();
            if filtered {
                scene.backdrop_blur(Rect::new(0.0, 30.0, 60.0, 40.0), 4.0, transparent);
            }
            scene.fill_rect(Rect::new(26.0, 18.0, 32.0, 22.0), 0.0, blue);
            scene
        }

        let sharp = scene(false);
        let filtered = scene(true);
        let mut cpu = CpuRenderer::new();
        let mut skia = SkiaCpuRenderer::new();
        for (before, after) in [
            (
                cpu.render(&sharp, 120, 80, 2.0).unwrap(),
                cpu.render(&filtered, 120, 80, 2.0).unwrap(),
            ),
            (
                skia.render(&sharp, 120, 80, 2.0).unwrap(),
                skia.render(&filtered, 120, 80, 2.0).unwrap(),
            ),
        ] {
            assert_eq!(pixel(&after, 57, 10), pixel(&before, 57, 10));
            assert_eq!(pixel(&after, 14, 26), [0, 0, 255, 255]);
            assert_eq!(pixel(&after, 57, 40), [0, 0, 255, 255]);
            for y in [28, 70] {
                let [r, g, _, a] = pixel(&after, 57, y);
                assert!(r > 0 && g > 0, "DPR 2, y={y}, got {:?}", [r, g]);
                assert_eq!(a, 255);
                assert_ne!(pixel(&after, 57, y), pixel(&before, 57, y));
            }
        }
    }
}
