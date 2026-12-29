//! Windows Impeller uses a one-device-pixel distance ramp for solid shapes.
//! See Flutter (BSD-3-Clause), impeller/entity/shaders/uber_sdf.frag and
//! impeller/entity/shaders/sdf_utils.glsl. Generic paths retain Skia coverage.
use super::{NativeSkiaError, Path, Rect, ShapePrimitive, precise_src_over, sk_rect, skia};

const SHADER: &str = r#"
uniform float4 ink;
uniform float4 corners;
uniform float2 center;
uniform float2 extent;
uniform float2 interpolation;
uniform float pixel;
uniform float stroke;
uniform float circle;
uniform float2 offset;
half4 main(float2 pos) {
    float2 p = (pos - center) * interpolation;
    float r = p.y > 0.0 ? (p.x > 0.0 ? corners.z : corners.w)
                        : (p.x > 0.0 ? corners.y : corners.x);
    float2 gap = abs(p) - extent;
    float2 q = gap + r;
    float distance = length(max(q, float2(0.0))) + min(0.0, max(q.x,q.y)) - r;
    if (stroke > 0.0) {
        float halfWidth = max(pixel, stroke) * 0.5;
        distance = abs(distance) - halfWidth;
    }
    float width = pixel;
    if (circle > 0.0) {
        // The derivative is measured over the GPU's 2 x 2 fragment quad.
        // ANGLE's coarse derivatives are shared by all four fragments.
        float2 anchor = p - mod(floor(pos / pixel + offset), 2.0) * pixel;
        float2 neighbour = float2(length(anchor + float2(pixel, 0.0)),
                                  length(anchor + float2(0.0, pixel)));
        width = max(length(neighbour - length(anchor)), 0.00001);
    }
    float t = clamp(0.5 - distance / width, 0.0, 1.0);
    float area = t * t * (3.0 - 2.0 * t);
    float luma = dot(ink.rgb, float3(0.2126,0.7152,0.0722));
    float coverage = mix(1.0 - sqrt(1.0 - area), sqrt(area), luma);
    float a = coverage * ink.a;
    return half4(ink.rgb * a, a);
}
"#;

pub(super) fn draw(
    canvas: &skia::Canvas,
    path: &Path,
    paint: &skia::Paint,
) -> Result<bool, NativeSkiaError> {
    let matrix = canvas.local_to_device_as_3x3();
    let scale = matrix.scale_x().abs();
    if !matrix.is_scale_translate() || scale == 0.0 || scale != matrix.scale_y().abs() {
        return Ok(false);
    }
    let mut stroke = if paint.style() == skia::paint::Style::Stroke {
        paint.stroke_width()
    } else {
        0.0
    };
    let (rect, radii) = match path.primitive() {
        Some(ShapePrimitive::RoundedRect { rect, radius, .. }) => (rect, [radius; 4]),
        Some(ShapePrimitive::RoundedRectCorners { rect, radii, .. }) => (rect, radii),
        Some(ShapePrimitive::Circle { center, radius }) => (
            Rect::from_center_size(center, (radius * 2., radius * 2.)),
            [radius; 4],
        ),
        Some(ShapePrimitive::RoundedRectBorder {
            outer,
            inner,
            outer_radius,
            inner_radius,
        }) if inner_radius > 0.0 && stroke == 0.0 => {
            let width = inner.x0 - outer.x0;
            stroke = width as f32;
            (
                outer.inset(-width * 0.5),
                [(outer_radius + inner_radius) * 0.5; 4],
            )
        }
        _ => return Ok(false),
    };
    let bounds = sk_rect(rect);
    let pixel = 1.0 / scale;
    if bounds.width().min(bounds.height()) < pixel {
        return Ok(false);
    }
    if radii == [0.; 4] {
        let device = matrix.map_rect(bounds).0;
        if stroke > 0.0
            || [device.left, device.top, device.right, device.bottom]
                .iter()
                .all(|edge| edge.fract() == 0.0)
        {
            return Ok(false);
        }
    }
    let [tl, tr, br, bl] = radii.map(|r| r as f32);
    let ink = paint.color4f();
    let circle = bounds.width() == bounds.height() && [tl, tr, br, bl] == [bounds.width() * 0.5; 4];
    // Impeller expands the quad by a pixel plus half the stroke. D3D
    // snaps both projected endpoints, then interpolates the original local
    // coordinates over the new span. Keep the primitive radius unchanged.
    let pad = pixel
        + if stroke > 0.0 {
            stroke.max(pixel) * 0.5
        } else {
            0.0
        };
    let axis = |lo: f32, hi: f32, scale: f32, offset: f32| {
        let snap = |v: f32| {
            let device = v * scale + offset;
            ((device * 256.0).round_ties_even() / 256.0 - offset) / scale
        };
        let (a, b) = (snap(lo - pad), snap(hi + pad));
        ((a + b) * 0.5, (hi - lo + 2.0 * pad) / (b - a))
    };
    let (x, sx) = axis(
        bounds.left,
        bounds.right,
        matrix.scale_x(),
        matrix.translate_x(),
    );
    let (y, sy) = axis(
        bounds.top,
        bounds.bottom,
        matrix.scale_y(),
        matrix.translate_y(),
    );
    let uniforms = [
        ink.r,
        ink.g,
        ink.b,
        ink.a,
        tl,
        tr,
        br,
        bl,
        x,
        y,
        bounds.width() * 0.5,
        bounds.height() * 0.5,
        sx,
        sy,
        pixel,
        stroke,
        if circle { 1.0 } else { 0.0 },
        matrix.translate_x(),
        matrix.translate_y(),
    ];
    thread_local! {
        static PROGRAM: Result<skia::RuntimeEffect, String> =
            skia::RuntimeEffect::make_for_shader(SHADER, None);
    }
    let shader = PROGRAM.with(|program| {
        program
            .as_ref()
            .map_err(|err| NativeSkiaError::Shader(err.clone()))?
            .make_shader(
                skia::Data::new_copy(bytemuck::cast_slice(&uniforms)),
                &[],
                None,
            )
            .ok_or_else(|| NativeSkiaError::Shader("Invalid shape coverage uniforms".into()))
    })?;
    let mut fill = skia::Paint::default();
    fill.set_shader(shader);
    fill.set_blender(precise_src_over().map_err(NativeSkiaError::Shader)?);
    canvas.draw_rect(bounds.with_outset((pad, pad)), &fill);
    Ok(true)
}
