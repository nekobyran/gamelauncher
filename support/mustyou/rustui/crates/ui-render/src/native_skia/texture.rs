//! Windows Impeller texture scaling and antialiased Material clipping.
//! Based on Flutter (BSD-3-Clause), image_decoder_impeller.cc and
//! impeller/renderer/backend/gles/blit_command_gles.cc. The sampler uses
//! four neighboring texels with shared fixed-point weights.
use super::{
    Command, NativeSkiaError, Path, Rect, ShapePrimitive, precise_src_over, sk_rect, skia,
};

// A cover aligned to a clipped Material shares its outer edge. Resolve the
// coverage once at layer restore. Only the inner bottom edge trims the image.
pub(super) fn clipped_image(
    canvas: &skia::Canvas,
    outer: Rect,
    radius: f64,
    path: &Path,
    commands: &[Command],
) -> Result<Option<usize>, NativeSkiaError> {
    let Some(ShapePrimitive::RoundedRectCorners { rect, radii, .. }) = path.primitive() else {
        return Ok(None);
    };
    // View groups at a scroll boundary can emit a scissor around an empty
    // group paint before their child emits the actual clipped image.
    let mut remaining = commands;
    while let [Command::PushClip(..), Command::PopClip, rest @ ..] = remaining {
        remaining = rest;
    }
    let (image, dest, visible, count) = match remaining {
        [Command::Image(image, dest), Command::PopClip, ..] => (image, dest, rect, 2),
        [
            Command::PushClip(scissor, _),
            Command::Image(image, dest),
            Command::PopClip,
            Command::PopClip,
            ..,
        ] => (image, dest, rect.intersect(*scissor), 4),
        _ => return Ok(None),
    };
    if outer.x0 != rect.x0
        || outer.x1 != rect.x1
        || outer.y0 != rect.y0
        || outer.y1 < rect.y1
        || radii[0].max(radii[1]) > radius
        || radii[2] != 0.0
        || radii[3] != 0.0
        || image.fragments.is_some()
        || !dest.inset(0.001).contains_rect(rect)
    {
        return Ok(None);
    }
    let source = super::raster_image(image)?;
    let pad = f64::from(canvas.local_to_device_as_3x3().scale_x().recip());
    let mut draw = visible;
    if visible.x0 == outer.x0 {
        draw.x0 -= pad;
    }
    if visible.x1 == outer.x1 {
        draw.x1 += pad;
    }
    if visible.y0 == outer.y0 {
        draw.y0 -= pad;
    }
    paint_texture(canvas, &source, *dest, draw, rect)?;
    Ok(Some(commands.len() - remaining.len() + count))
}

// ANGLE on Windows samples the linear texture with eight fractional bits.
// Use nearest reads so Skia's CPU filter cannot discard the low four bits.
pub fn draw_linear_image(
    canvas: &skia::Canvas,
    source: &skia::Image,
    dest: Rect,
) -> Result<(), NativeSkiaError> {
    paint_texture(canvas, source, dest, dest, dest)
}

fn paint_texture(
    canvas: &skia::Canvas,
    source: &skia::Image,
    dest: Rect,
    bounds: Rect,
    viewport: Rect,
) -> Result<(), NativeSkiaError> {
    thread_local! {
        static PROGRAM: Result<skia::RuntimeEffect, String> = skia::RuntimeEffect::make_for_shader(
            "uniform shader tex;
             uniform float4 mapping;
             half4 main(float2 point) {
                 float2 uv = (point - mapping.xy) * mapping.zw - 0.5;
                 float2 base = floor(uv) + 0.5;
                 float2 f = floor(fract(uv) * 256.0 + 0.5) / 256.0;
                 float xy = floor(f.x * f.y * 256.0 + 0.5) / 256.0;
                 float4 color = tex.eval(base) * (1.0 - f.x - f.y + xy)
                      + tex.eval(base + float2(1, 0)) * (f.x - xy)
                      + tex.eval(base + float2(0, 1)) * (f.y - xy)
                      + tex.eval(base + 1.0) * xy;
                 return color;
             }",
            None,
        );
    }
    let tex = source
        .to_shader(None, skia::SamplingOptions::default(), None)
        .ok_or(NativeSkiaError::Image)?;
    let matrix = canvas.local_to_device_as_3x3();
    // Only the destination quad is snapped to the raster grid. A cropped
    // axis keeps the source texture coordinates of the full image.
    let axis = |lo: f64, hi: f64, extent: f64, scale: f32, offset: f32| {
        let snap = |x: f64| {
            let device = x as f32 * scale + offset;
            ((device * 256.0).round() / 256.0 - offset) / scale
        };
        if (hi - lo - extent).abs() < 0.001 {
            (snap(lo), snap(hi) - snap(lo))
        } else {
            (lo as f32, (hi - lo) as f32)
        }
    };
    let (left, width) = axis(
        dest.x0,
        dest.x1,
        viewport.width(),
        matrix.scale_x(),
        matrix.translate_x(),
    );
    let (top, height) = axis(
        dest.y0,
        dest.y1,
        viewport.height(),
        matrix.scale_y(),
        matrix.translate_y(),
    );
    let mapping = [
        left,
        top,
        source.width() as f32 / width,
        source.height() as f32 / height,
    ];
    let shader = PROGRAM.with(|program| {
        program
            .as_ref()
            .map_err(|e| NativeSkiaError::Shader(e.clone()))?
            .make_shader(
                skia::Data::new_copy(bytemuck::cast_slice(&mapping)),
                &[tex.into()],
                None,
            )
            .ok_or(NativeSkiaError::Image)
    })?;
    let mut paint = skia::Paint::default();
    paint.set_shader(shader);
    paint.set_blender(precise_src_over().map_err(NativeSkiaError::Shader)?);
    canvas.draw_rect(sk_rect(bounds), &paint);
    Ok(())
}

pub(super) fn clip_layer(
    canvas: &skia::Canvas,
    rect: Rect,
    radius: f64,
) -> Result<bool, NativeSkiaError> {
    let matrix = canvas.local_to_device_as_3x3();
    let scale = matrix.scale_x();
    let r = radius as f32 * scale;
    if !matrix.is_scale_translate() || scale <= 0.0 || scale != matrix.scale_y() || r.fract() != 0.0
    {
        return Ok(false);
    }
    let device = matrix.map_rect(sk_rect(rect)).0;
    let Some(bounds) = canvas.device_clip_bounds().and_then(|clip| {
        skia::IRect::intersect(
            &clip,
            &skia::IRect::new(
                device.left.floor() as i32,
                device.top.floor() as i32,
                device.right.ceil() as i32,
                device.bottom.ceil() as i32,
            ),
        )
    }) else {
        return Ok(false);
    };
    let pixels = super::clip_coverage::layer_mask(device, r as i32, bounds);
    let info = skia::ImageInfo::new_a8((bounds.width(), bounds.height()));
    let data = skia::Data::new_copy(&pixels);
    let shader = skia::images::raster_from_data(&info, data, info.min_row_bytes())
        .and_then(|image| image.to_shader(None, skia::SamplingOptions::default(), None))
        .ok_or(NativeSkiaError::Image)?;
    let original = canvas.local_to_device();
    canvas.reset_matrix();
    canvas.clip_rect(skia::Rect::from_irect(bounds), None, false);
    canvas.translate((bounds.left as f32, bounds.top as f32));
    canvas.clip_shader(shader, None);
    canvas.set_matrix(&original);
    Ok(true)
}
