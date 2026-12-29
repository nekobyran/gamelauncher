//! Solid backgrounds clipped by the same round-rect outline as their children.
//! Impeller clips with a tessellated stencil, not the analytic fill shader.
//! Flutter, BSD-3-Clause, impeller/geometry/{round_rect,wangs_formula}.cc and
//! impeller/tessellator/path_tessellator.cc.
use super::{Path, ShapePrimitive, sk_rect, skia};

// The four standard D3D sample positions, measured in eighths of a pixel.
const SAMPLES: [(i32, i32); 4] = [(3, 1), (7, 3), (1, 5), (5, 7)];

struct Arc {
    radius: i32,
    points: Vec<(f32, f32)>,
}

impl Arc {
    // Uniform round rects use Impeller's FilledRoundRect tessellator.
    // Its angular step limits the chord error to 0.1 device pixels.
    fn circular(radius: i32) -> Self {
        let r = f64::from(radius);
        let quarter = std::f64::consts::FRAC_PI_2;
        let n = (quarter / (2.0 * (1.0 - 0.1 / r.max(0.1)).acos())).ceil() as usize;
        let points = (0..=n)
            .map(|i| {
                let (sin, cos) = (quarter * i as f64 / n as f64).sin_cos();
                ((r * (1.0 - cos)) as f32, (r * (1.0 - sin)) as f32)
            })
            .collect();
        Self { radius, points }
    }

    fn new(radius: i32) -> Self {
        // Wang's formula for a rational quarter circle, with 1/4 px tolerance.
        let r = radius as f32;
        let w = std::f32::consts::FRAC_1_SQRT_2;
        let numerator = 4.0 * r + (4.0 * w * r - 1.0).max(0.0) * (2.0 - 2.0 * w);
        let n = (numerator / (4.0 * w)).sqrt().ceil() as usize;
        let points = (0..=n)
            .map(|i| {
                let t = i as f32 / n.max(1) as f32;
                let u = 1.0 - t;
                let factor = r / (u * u + 2.0 * w * u * t + t * t);
                (t * t * factor, u * u * factor)
            })
            .collect();
        Self { radius, points }
    }

    // FlutterDesign's attached outline uses two mirrored cubic segments.
    // Flatten them at the same 1/4 pixel tolerance as the conic corners.
    fn shoulder(radius: i32) -> Self {
        let r = radius as f32;
        let mid = 1.0 - std::f32::consts::FRAC_1_SQRT_2;
        let mut points = vec![(0.0, r)];
        let segments = [
            [(0., 1.), (0., 0.8), (0., 2. * mid), (-mid, mid)],
            [(-mid, mid), (-2. * mid, 0.), (-0.8, 0.), (-1., 0.)],
        ];
        for [a, b, c, d] in segments {
            let delta = |(x, y): (f32, f32), (u, v): (f32, f32), (p, q): (f32, f32)| {
                (x - 2. * u + p).hypot(y - 2. * v + q)
            };
            let bend = delta(a, b, c).max(delta(b, c, d));
            let n = (3.0 * r * bend).sqrt().ceil() as usize;
            for i in 1..=n {
                let t = i as f32 / n as f32;
                let u = 1.0 - t;
                let cubic = |a, b, c, d| {
                    r * (u * u * u * a + 3. * t * u * u * b + 3. * t * t * u * c + t * t * t * d)
                };
                points.push((cubic(a.0, b.0, c.0, d.0), cubic(a.1, b.1, c.1, d.1)));
            }
        }
        Self { radius, points }
    }

    fn inset(&self, y: f32) -> f32 {
        if y >= self.radius as f32 {
            return 0.0;
        }
        let i = self.points.partition_point(|&(_, edge)| edge > y);
        let (x0, y0) = self.points[i - 1];
        let (x1, y1) = self.points[i];
        x0 + (x1 - x0) * (y - y0) / (y1 - y0)
    }
}

// A modal barrier blends with every covered sample before D3D resolves
// the pixel. Keep the two colors only at partially covered stencil edges.
pub(super) struct Edge {
    x: usize,
    y: usize,
    before: [u8; 4],
    ink: [u8; 4],
    samples: u8,
}

fn resolve(before: [u8; 4], ink: [u8; 4], samples: u8) -> [u8; 4] {
    let n = u16::from(samples);
    std::array::from_fn(|i| {
        let sum = u16::from(ink[i]) * n + u16::from(before[i]) * (4 - n);
        ((sum + 1) / 4) as u8
    })
}

pub(super) fn composite_scrim(
    canvas: &skia::Canvas,
    path: &Path,
    paint: &skia::Paint,
    edges: &mut Vec<Edge>,
) -> bool {
    let Some(ShapePrimitive::RoundedRect {
        rect, radius: 0.0, ..
    }) = path.primitive()
    else {
        return false;
    };
    let color = paint.color4f();
    let matrix = canvas.local_to_device_as_3x3();
    if edges.is_empty()
        || color.r != 0.0
        || color.g != 0.0
        || color.b != 0.0
        || color.a <= 0.0
        || color.a >= 1.0
        || !matrix.is_scale_translate()
        || !canvas.is_clip_rect()
    {
        return false;
    }
    let bounds = matrix.map_rect(sk_rect(rect)).0;
    let Some(clip) = canvas.device_clip_bounds() else {
        return false;
    };
    if bounds.left > clip.left as f32
        || bounds.right < clip.right as f32
        || bounds.top > clip.top as f32
        || bounds.bottom < clip.bottom as f32
    {
        return false;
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
    // Discard samples overwritten by intervening foreground content.
    edges.retain(|edge| {
        let x = edge.x as i32;
        let y = edge.y as i32;
        if x < clip.left
            || x >= clip.right
            || y < clip.top
            || y >= clip.bottom
            || x >= layer.info.width()
            || y >= layer.info.height()
        {
            return false;
        }
        let offset = edge.y * layer.row_bytes + edge.x * 4;
        layer.pixels[offset..offset + 4] == resolve(edge.before, edge.ink, edge.samples)
    });
    if edges.is_empty() {
        return false;
    }
    canvas.draw_rect(sk_rect(rect), paint);
    let Some(layer) = canvas.access_top_layer_pixels() else {
        return true;
    };
    let opacity = ((color.a * 4096.0).floor() * (255.0 / 4096.0) - 0.5).ceil();
    let darken = |channels: [u8; 4]| {
        std::array::from_fn(|i| {
            ((if i == 3 { opacity } else { 0.0 })
                + f32::from(channels[i]) * (1.0 - opacity / 255.0))
                .round() as u8
        })
    };
    for edge in edges.drain(..) {
        let offset = edge.y * layer.row_bytes + edge.x * 4;
        let value = resolve(darken(edge.before), darken(edge.ink), edge.samples);
        layer.pixels[offset..offset + 4].copy_from_slice(&value);
    }
    true
}

pub(super) fn fill(
    canvas: &skia::Canvas,
    path: &Path,
    paint: &skia::Paint,
    edges: &mut Vec<Edge>,
) -> bool {
    let (rect, radii, attached) = match path.primitive() {
        Some(ShapePrimitive::RoundedRectCorners { rect, radii, .. }) => (rect, radii, false),
        Some(ShapePrimitive::AttachedCard {
            rect,
            connection_radius,
            bottom_radius,
            connect_left,
            connect_right,
            ..
        }) => {
            let limit = rect.height().min(rect.width() * 0.5);
            let top = connection_radius.clamp(0.0, limit);
            let bottom = bottom_radius.clamp(0.0, limit.min(rect.height() * 0.5));
            if top + bottom > rect.height() {
                return false;
            }
            (
                rect,
                [
                    if connect_left { top } else { 0.0 },
                    if connect_right { top } else { 0.0 },
                    bottom,
                    bottom,
                ],
                true,
            )
        }
        _ => return false,
    };
    let matrix = canvas.local_to_device_as_3x3();
    if !canvas.is_clip_rect()
        || !matrix.is_scale_translate()
        || matrix.scale_x() <= 0.0
        || matrix.scale_x() != matrix.scale_y()
        || (paint.alpha_f() != 1.0 && canvas.image_info().color_type() != skia::ColorType::Alpha8)
    {
        return false;
    }
    let device = matrix.map_rect(sk_rect(rect)).0;
    let scaled = radii.map(|r| r as f32 * matrix.scale_x());
    if [device.left, device.top, device.right, device.bottom]
        .into_iter()
        .chain(scaled)
        .any(|x| x.fract() != 0.0)
    {
        return false;
    }
    let Some(clip) = canvas.device_clip_bounds() else {
        return true;
    };
    let Some(layer) = canvas.access_top_layer_pixels() else {
        return false;
    };
    let mask = layer.info.color_type() == skia::ColorType::Alpha8;
    if (!mask && layer.info.color_type() != skia::ColorType::BGRA8888)
        || layer.info.alpha_type() != skia::AlphaType::Premul
        || layer.origin.x != 0
        || layer.origin.y != 0
    {
        return false;
    }
    let left = device.left as i32;
    let right = device.right as i32;
    let start = clip.left.max(0);
    let end = clip.right.min(layer.info.width());
    if start >= end {
        return true;
    }
    let ink = paint.color();
    // SkPaint::getColor truncates quarter opacity to 63. The render
    // target instead resolves 0.25 to 64 before multisample averaging.
    let alpha = (paint.alpha_f() * 255.0).round() as u8;
    let bgra = [ink.b(), ink.g(), ink.r(), 255];
    let [tl, tr, br, bl] = scaled.map(|r| r as i32);
    let top_arc = if attached { Arc::shoulder } else { Arc::new };
    let (tl, tr, br, bl) = (top_arc(tl), top_arc(tr), Arc::new(br), Arc::new(bl));
    for y in (device.top as i32).max(clip.top).max(0)
        ..(device.bottom as i32)
            .min(clip.bottom)
            .min(layer.info.height())
    {
        let spans = SAMPLES.map(|(sx, sy)| {
            let top = y as f32 + sy as f32 / 8.0 - device.top;
            let bottom = device.height() - top;
            let x = sx as f32 / 8.0;
            let l = tl.inset(top) + bl.inset(bottom);
            let r = tr.inset(top) + br.inset(bottom);
            (left + (l - x).ceil() as i32, right + (-r - x).ceil() as i32)
        });
        let start = spans.iter().map(|s| s.0).min().unwrap().max(start);
        let end = spans.iter().map(|s| s.1).max().unwrap().min(end);
        if start >= end {
            continue;
        }
        let first = spans.iter().map(|s| s.0).max().unwrap().clamp(start, end);
        let last = spans.iter().map(|s| s.1).min().unwrap().clamp(first, end);
        let offset = y as usize * layer.row_bytes;
        let row = &mut layer.pixels[offset..offset + layer.row_bytes];
        if mask {
            row[first as usize..last as usize].fill(alpha);
        } else {
            bytemuck::cast_slice_mut::<u8, [u8; 4]>(
                &mut row[first as usize * 4..last as usize * 4],
            )
            .fill(bgra);
        }
        for x in (start..first).chain(last..end) {
            let count = spans.iter().filter(|&&(a, b)| a <= x && x < b).count() as f32;
            if mask {
                row[x as usize] = (f32::from(alpha) * count * 0.25).round_ties_even() as u8;
                continue;
            }
            let i = x as usize * 4;
            let before = row[i..i + 4].try_into().expect("BGRA pixel");
            let samples = count as u8;
            if samples > 0 && samples < 4 {
                edges.push(Edge {
                    x: x as usize,
                    y: y as usize,
                    before,
                    ink: bgra,
                    samples,
                });
            }
            row[i..i + 4].copy_from_slice(&resolve(before, bgra, samples));
        }
    }
    true
}

// Resolve the rounded Material into a mask at the visible device extent.
// The layer's contents share one stencil, including fractional grid edges.
pub(super) fn layer_mask(rect: skia::Rect, radius: i32, bounds: skia::IRect) -> Vec<u8> {
    let arc = Arc::circular(radius);
    let width = bounds.width() as usize;
    let mut mask = vec![0_u8; width * bounds.height() as usize];
    for (i, row) in mask.chunks_exact_mut(width).enumerate() {
        let y = (bounds.top + i as i32) as f32;
        let spans = SAMPLES.map(|(sx, sy)| {
            let py = y + sy as f32 / 8.0;
            if py < rect.top || py >= rect.bottom {
                return (0, 0);
            }
            let inset = arc.inset((py - rect.top).min(rect.bottom - py));
            let x = bounds.left as f32 + sx as f32 / 8.0;
            let lo = ((rect.left + inset - x).ceil() as usize).min(width);
            let hi = ((rect.right - inset - x).ceil() as usize).min(width);
            (lo, hi)
        });
        let first = spans.iter().map(|s| s.0).max().unwrap();
        let last = spans.iter().map(|s| s.1).min().unwrap().max(first);
        row[first..last].fill(255);
        for x in (0..first).chain(last..width) {
            let count = spans.iter().filter(|&&(a, b)| a <= x && x < b).count();
            row[x] = ((count * 255 + 2) / 4) as u8;
        }
    }
    mask
}
