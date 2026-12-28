//! Premultiplied translucent circles on the Windows raster reference.
//! Flutter's SkRasterPipeline source-over stage uses fused multiply-add
//! (Skia c9c3c5a91e9d, SkRasterPipeline_opts.h, BSD-3-Clause). Some Windows
//! Skia archives use separate multiply and add instructions. Retain Skia's
//! actual antialias coverage and round once at the destination store.
use super::{Point, skia};

pub(super) fn draw_circle(
    canvas: &skia::Canvas,
    center: Point,
    radius: f64,
    paint: &skia::Paint,
    mask: &mut Vec<u8>,
) -> bool {
    let ink = paint.color4f();
    if ink.a <= 0.0 || ink.a >= 1.0 || !canvas.is_clip_rect() {
        return false;
    }
    let matrix = canvas.local_to_device_as_3x3();
    if !matrix.is_scale_translate() {
        return false;
    }
    let Some(clip) = canvas.device_clip_bounds() else {
        return false;
    };
    let center = super::sk_point(center);
    let radius = radius as f32;
    let circle = skia::Rect::from_xywh(
        center.x - radius,
        center.y - radius,
        2.0 * radius,
        2.0 * radius,
    );
    let oval = matrix.map_rect(circle).0;
    let left = (oval.left.floor() as i32).max(clip.left);
    let top = (oval.top.floor() as i32).max(clip.top);
    let right = (oval.right.ceil() as i32).min(clip.right);
    let bottom = (oval.bottom.ceil() as i32).min(clip.bottom);
    if left >= right || top >= bottom {
        return true;
    }
    let Some(layer) = canvas.access_top_layer_pixels() else {
        return false;
    };
    if layer.info.color_type() != skia::ColorType::BGRA8888
        || layer.info.alpha_type() != skia::AlphaType::Premul
        || layer.origin.x != 0
        || layer.origin.y != 0
    {
        return false;
    }
    // Preserve device coordinates when recording coverage. Moving the oval
    // to a tight tile changes how the scan converter rounds curve extrema.
    let stride = layer.info.width() as usize;
    let info = skia::ImageInfo::new_a8(layer.info.dimensions());
    mask.resize(stride * layer.info.height() as usize, 0);
    for y in top..bottom {
        let start = y as usize * stride;
        mask[start + left as usize..start + right as usize].fill(0);
    }
    {
        let Some(coverage) = skia::Canvas::from_raster_direct(&info, mask, stride, None) else {
            return false;
        };
        let mut opaque = skia::Paint::default();
        opaque.set_anti_alias(true);
        coverage.concat(&matrix);
        coverage.draw_circle(center, radius, &opaque);
    }
    let source = [ink.b * ink.a, ink.g * ink.a, ink.r * ink.a, ink.a];
    for y in top..bottom {
        let offset = y as usize * layer.row_bytes + left as usize * 4;
        let line = &mut layer.pixels[offset..offset + (right - left) as usize * 4];
        let scan = &mask[y as usize * stride + left as usize..y as usize * stride + right as usize];
        for (dst, &alpha) in line.chunks_exact_mut(4).zip(scan) {
            if alpha == 0 {
                continue;
            }
            let coverage = f32::from(alpha) * (1.0 / 255.0);
            let inverse = 1.0 - ink.a * coverage;
            for (channel, src) in dst.iter_mut().zip(source) {
                let background = f32::from(*channel) * (1.0 / 255.0);
                let value = background.mul_add(inverse, src * coverage);
                *channel = (value * 255.0).round_ties_even() as u8;
            }
        }
    }
    true
}
