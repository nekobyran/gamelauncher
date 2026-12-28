//! Backend-independent fragment shaders.
use std::{fmt::Debug, sync::Arc};

use kurbo::{Affine, Point, Rect};

use crate::{Image, RenderError};

/// A fragment program in local logical coordinates.
///
/// Return premultiplied sRGB channels. The program is evaluated for every
/// frame, at the current device scale, before normal scene compositing.
pub trait FragmentShader: Send + Sync + Debug {
    fn shade(&self, point: Point) -> [f32; 4];

    /// Expose an analytic sweep to backends with native gradient support.
    fn sweep_band(&self) -> Option<&SweepBand> {
        None
    }

    /// An optional SkSL implementation and its named float uniforms.
    /// Backends without SkSL use `shade` instead.
    fn sksl(&self) -> Option<ShaderSource> {
        None
    }
}

/// A rotating band that fades in from transparency, reaches the supplied
/// color at one arc length and fades out at twice that distance.
#[derive(Debug, Clone, Copy)]
pub struct SweepBand {
    pub center: Point,
    pub rotation: f64,
    pub arc: f32,
    pub color: crate::Color,
}

impl SweepBand {
    // Port of the seventh-order approximation used in SkRasterPipeline_opts.h
    // (Skia c9c3c5a91e9d, BSD-3-Clause). Angles are fractions of a turn.
    fn phase(&self, point: Point) -> f32 {
        let (s, c) = self.rotation.sin_cos();
        let p = point - self.center;
        let (x, y) = ((p.x * c + p.y * s) as f32, (p.y * c - p.x * s) as f32);
        let (a, b) = (x.abs(), y.abs());
        if a == 0. && b == 0. {
            return 0.;
        }
        let m = a.min(b) / a.max(b);
        let z = m * m;
        let mut phase = m * (0.15912117 + z * (-0.05185397 + z * (0.02476102 - z * 0.0070547382)));
        if a < b {
            phase = 0.25 - phase;
        }
        if x < 0. {
            phase = 0.5 - phase;
        }
        if y < 0. {
            phase = 1. - phase;
        }
        phase
    }
    pub(crate) fn stops(&self) -> [f32; 4] {
        [
            0.,
            self.arc.clamp(0., 1.),
            (2. * self.arc).clamp(0., 1.),
            1.,
        ]
    }
}
impl FragmentShader for SweepBand {
    fn sweep_band(&self) -> Option<&SweepBand> {
        Some(self)
    }
    fn shade(&self, point: Point) -> [f32; 4] {
        let phase = self.phase(point);
        let [_, peak, end, _] = self.stops();
        let weight = if phase < peak {
            phase / peak
        } else if phase < end {
            (end - phase) / (end - peak)
        } else {
            0.
        };
        let [r, g, b, a] = self.color.to_rgba8().map(|v| f32::from(v) / 255.);
        let alpha = weight * a;
        [r * alpha, g * alpha, b * alpha, alpha]
    }
}

/// Source and uniforms for a native shader program.
#[derive(Clone, Debug)]
pub struct ShaderSource {
    pub source: &'static str,
    pub uniforms: Vec<(&'static str, Vec<f32>)>,
}

/// Shareable fragment program retained by the scene.
#[derive(Clone, Debug)]
pub struct Shader(pub(crate) Arc<dyn FragmentShader>);

impl Shader {
    pub fn new(shader: impl FragmentShader + 'static) -> Self {
        Self(Arc::new(shader))
    }

    pub(crate) fn rasterize(&self, bounds: Rect, transform: Affine) -> Result<Image, RenderError> {
        let [a, b, c, d, _, _] = transform.as_coeffs();
        let scale_x = a.hypot(b);
        let scale_y = c.hypot(d);
        let width = (bounds.width() * scale_x).ceil().max(1.0);
        let height = (bounds.height() * scale_y).ceil().max(1.0);
        if !width.is_finite() || !height.is_finite() || width > 65535.0 || height > 65535.0 {
            return Err(RenderError::InvalidDimensions);
        }
        let (width, height) = (width as u32, height as u32);
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height {
            for x in 0..width {
                let point = Point::new(
                    (f64::from(x) + 0.5) * bounds.width() / f64::from(width),
                    (f64::from(y) + 0.5) * bounds.height() / f64::from(height),
                );
                let pixel = self.0.shade(point);
                let alpha = pixel[3].clamp(0.0, 1.0);
                for channel in pixel[..3].iter() {
                    let straight = if alpha > 0.0 { *channel / alpha } else { 0.0 };
                    rgba.push((straight.clamp(0.0, 1.0) * 255.0).round() as u8);
                }
                rgba.push((alpha * 255.0).round() as u8);
            }
        }
        Image::from_rgba(width, height, rgba)
    }
}
