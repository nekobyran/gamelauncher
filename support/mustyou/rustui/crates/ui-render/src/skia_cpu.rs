//! CPU rasterization using the `tiny-skia` Rust port of a Skia subset.
//!
//! The upstream library is https://github.com/linebender/tiny-skia (BSD-3-Clause).
//! Byte parity is determined for each Flutter reference environment by comparing
//! rendered RGBA pixels. The backend shapes text through `TextEngine` and fills
//! glyph outlines as paths because tiny-skia does not implement text rendering.

use crate::{
    PixelBuffer, RenderError,
    cpu::{dimensions, draw_glyphs, validate_scale, validate_text_size},
    scene::{Command, Image, PlatformLeading, Scene, StrokeStyle},
    text::{TextEngine, TextMetrics, TextStyle},
};
use kurbo::{Affine, BezPath, PathEl, Point, Rect, Shape};
use parley::FontData;
use skrifa::{
    FontRef, GlyphId, MetadataProvider,
    instance::{LocationRef, Size},
    outline::{DrawSettings, OutlinePen},
};
use tiny_skia::{
    BlendMode, Color as SkColor, FillRule, FilterQuality, GradientStop, LineCap, LineJoin,
    LinearGradient, Mask, Paint, Path as SkPath, PathBuilder, Pixmap, PixmapPaint, Shader,
    SpreadMode, Stroke as SkStroke, Transform,
};
use vello_cpu::Glyph;

/// CPU renderer that rasterizes through Skia's ported raster pipeline.
#[derive(Default)]
pub struct SkiaCpuRenderer {
    text: TextEngine,
}

impl SkiaCpuRenderer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_font(&mut self, bytes: Vec<u8>) -> Result<(), RenderError> {
        self.text.register_font(bytes)
    }

    pub fn measure_text(&mut self, text: &str, size: f32) -> TextMetrics {
        self.text.measure(text, size, None)
    }

    pub fn measure_styled_text(&mut self, text: &str, style: TextStyle) -> TextMetrics {
        self.text.measure_styled(text, style, None)
    }

    pub fn measure_styled_paragraph(
        &mut self,
        text: &str,
        style: TextStyle,
        width: f32,
    ) -> TextMetrics {
        self.text.measure_styled(text, style, Some(width))
    }

    pub fn measure_paragraph(&mut self, text: &str, size: f32, width: Option<f32>) -> TextMetrics {
        self.text.measure(text, size, width)
    }

    pub fn render(
        &mut self,
        scene: &Scene,
        width: u32,
        height: u32,
        scale: f64,
    ) -> Result<PixelBuffer, RenderError> {
        let (w, h) = dimensions(width, height)?;
        validate_scale(scale)?;
        let mut canvas = SkiaCanvas::new(u32::from(w), u32::from(h), scale);
        replay(&mut canvas, &mut self.text, scene)?;
        let pixmap = canvas.finish()?;
        let mut rgba = Vec::with_capacity(pixmap.data().len());
        for pixel in pixmap.pixels() {
            let color = pixel.demultiply();
            rgba.extend_from_slice(&[color.red(), color.green(), color.blue(), color.alpha()]);
        }
        Ok(PixelBuffer {
            width,
            height,
            rgba,
        })
    }
}

fn replay(
    canvas: &mut SkiaCanvas,
    text: &mut TextEngine,
    scene: &Scene,
) -> Result<(), RenderError> {
    #[derive(PartialEq)]
    enum Scope {
        Clip,
        Transform,
        Opacity,
    }
    let mut scopes = Vec::new();
    let mut label_index = 0;
    let mut transforms = vec![canvas.base];
    canvas.set_transform(transforms[0]);
    for command in &scene.commands {
        match command {
            Command::Fill(path, color) => {
                let paint = solid_paint(*color);
                canvas.fill(path.as_bez_path(), &paint);
            }
            Command::Stroke(path, color, width, style) => {
                let paint = solid_paint(*color);
                canvas.stroke(path.as_bez_path(), &paint, *width, *style);
            }
            Command::LinearGradient(path, start, end, stops, blend) => {
                if let Some(mut paint) = gradient_paint(*start, *end, stops) {
                    if *blend == crate::scene::GradientBlend::AlphaMask {
                        paint.blend_mode = BlendMode::DestinationIn;
                    }
                    canvas.fill(path.as_bez_path(), &paint);
                }
            }
            Command::FragmentShader(bounds, shader) => {
                let image = shader
                    .rasterize(*bounds, *transforms.last().expect("root transform exists"))?;
                canvas.image(&image, *bounds)?;
            }
            Command::Text {
                origin,
                value,
                style,
                width,
                direction,
                color,
                platform_leading,
            } => {
                validate_text_size(style.size)?;
                let layout = text.paint_layout(
                    &mut label_index,
                    value,
                    *style,
                    *width,
                    *direction,
                    scene.windows_ui_fonts,
                );
                canvas.glyphs(&layout, *origin, *color, *platform_leading)?;
            }
            Command::Glyphs {
                font,
                size,
                glyphs,
                color,
            } => {
                validate_text_size(*size)?;
                canvas.positioned_glyphs(&font.data, *size, glyphs, *color)?;
            }
            Command::Image(image, rect) => canvas.image(image, *rect)?,
            Command::Shadow(rect, radii, std_dev, color) => {
                if *radii == [radii[0]; 4] {
                    canvas.shadow(rect, radii[0], *std_dev, *color);
                } else {
                    let path = crate::Path::rounded_rect_corners(*rect, radii.map(f64::from));
                    canvas.shadow_path(path.as_bez_path(), *std_dev, *color);
                }
            }
            Command::BackdropBlur {
                bounds,
                sigma,
                tint,
            } => canvas.backdrop_blur(
                *bounds,
                *sigma,
                *tint,
                *transforms.last().expect("root transform exists"),
            ),
            Command::PhysicalShadow(path, elevation, color, _) => {
                let transform = *transforms.last().expect("root transform exists");
                let scale = canvas.base.as_coeffs()[0];
                for (matrix, sigma, tint) in
                    crate::cpu::shadow_layers(transform, scale, *elevation, *color)
                {
                    canvas.set_transform(matrix);
                    canvas.shadow_path(path.as_bez_path(), sigma, tint);
                }
                canvas.set_transform(transform);
            }
            Command::PushClip(rect, antialias) => {
                scopes.push(Scope::Clip);
                let path = path_from_bez(&rect_path(*rect));
                canvas.push_clip(path, canvas.transform, *antialias);
            }
            Command::PushClipPath(path, antialias) => {
                scopes.push(Scope::Clip);
                let path = path_from_bez(path.as_bez_path());
                canvas.push_clip(path, canvas.transform, *antialias);
            }
            Command::PopClip => {
                if scopes.pop() != Some(Scope::Clip) {
                    return Err(RenderError::UnbalancedScope);
                }
                canvas.pop_clip();
            }
            Command::PushImageBlur(sigma, opacity) => {
                let transform = *transforms.last().expect("root transform exists");
                let [sx, sy] = crate::backdrop::device_sigma(transform, *sigma);
                scopes.push(Scope::Opacity);
                canvas.push_layer(*opacity, (sx + sy) * 0.5);
            }
            Command::PushOpacity(opacity, _bounds) => {
                // Tiny-skia's full-size layer has no bounds hint. It must not
                // turn the hint into a clip for content outside the node.
                scopes.push(Scope::Opacity);
                canvas.push_layer(opacity.clamp(0.0, 1.0), 0.);
            }
            Command::PopOpacity => {
                if scopes.pop() != Some(Scope::Opacity) {
                    return Err(RenderError::UnbalancedScope);
                }
                canvas.pop_opacity();
            }
            Command::PushTransform(transform) => {
                scopes.push(Scope::Transform);
                let next = *transforms.last().expect("root transform exists") * *transform;
                transforms.push(next);
                canvas.set_transform(next);
            }
            Command::PopTransform => {
                if scopes.pop() != Some(Scope::Transform) {
                    return Err(RenderError::UnbalancedScope);
                }
                transforms.pop();
                canvas.set_transform(*transforms.last().expect("root transform exists"));
            }
        }
    }
    text.finish_paint(label_index);
    if !scopes.is_empty() {
        return Err(RenderError::UnbalancedScope);
    }
    Ok(())
}

fn rect_path(rect: Rect) -> BezPath {
    let mut path = BezPath::new();
    path.move_to((rect.x0, rect.y0));
    path.line_to((rect.x1, rect.y0));
    path.line_to((rect.x1, rect.y1));
    path.line_to((rect.x0, rect.y1));
    path.close_path();
    path
}

fn solid_paint(color: crate::Color) -> Paint<'static> {
    let [r, g, b, a] = color.to_rgba8();
    Paint {
        shader: Shader::SolidColor(SkColor::from_rgba8(r, g, b, a)),
        blend_mode: BlendMode::SourceOver,
        anti_alias: true,
        force_hq_pipeline: false,
    }
}

fn gradient_paint(
    start: Point,
    end: Point,
    stops: &[(f32, crate::Color)],
) -> Option<Paint<'static>> {
    if stops.is_empty() {
        return None;
    }
    let stops: Vec<GradientStop> = stops
        .iter()
        .map(|(offset, color)| {
            let [r, g, b, a] = color.to_rgba8();
            GradientStop::new(*offset, SkColor::from_rgba8(r, g, b, a))
        })
        .collect();
    let shader = LinearGradient::new(
        tiny_skia::Point::from_xy(start.x as f32, start.y as f32),
        tiny_skia::Point::from_xy(end.x as f32, end.y as f32),
        stops,
        SpreadMode::Pad,
        Transform::identity(),
    )?;
    Some(Paint {
        shader,
        blend_mode: BlendMode::SourceOver,
        anti_alias: true,
        force_hq_pipeline: false,
    })
}

pub(crate) fn transform_of(affine: Affine) -> Transform {
    Transform::from_row(
        affine.as_coeffs()[0] as f32,
        affine.as_coeffs()[1] as f32,
        affine.as_coeffs()[2] as f32,
        affine.as_coeffs()[3] as f32,
        affine.as_coeffs()[4] as f32,
        affine.as_coeffs()[5] as f32,
    )
}

fn path_from_bez(path: &BezPath) -> Option<SkPath> {
    let mut builder = PathBuilder::new();
    for element in path.elements() {
        match *element {
            PathEl::MoveTo(p) => builder.move_to(p.x as f32, p.y as f32),
            PathEl::LineTo(p) => builder.line_to(p.x as f32, p.y as f32),
            PathEl::QuadTo(c, p) => builder.quad_to(c.x as f32, c.y as f32, p.x as f32, p.y as f32),
            PathEl::CurveTo(c0, c1, p) => builder.cubic_to(
                c0.x as f32,
                c0.y as f32,
                c1.x as f32,
                c1.y as f32,
                p.x as f32,
                p.y as f32,
            ),
            PathEl::ClosePath => builder.close(),
        }
    }
    builder.finish()
}

/// Collects an outline into a Skia path translated to the glyph origin. Font
/// outlines are y-up; device space is y-down.
struct GlyphPen {
    builder: PathBuilder,
    x: f32,
    y: f32,
}

impl GlyphPen {
    fn new(x: f32, y: f32) -> Self {
        Self {
            builder: PathBuilder::new(),
            x,
            y,
        }
    }
    fn finish(self) -> Option<SkPath> {
        self.builder.finish()
    }
}

impl OutlinePen for GlyphPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.builder.move_to(self.x + x, self.y - y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.builder.line_to(self.x + x, self.y - y);
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.builder
            .quad_to(self.x + cx0, self.y - cy0, self.x + x, self.y - y);
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.builder.cubic_to(
            self.x + cx0,
            self.y - cy0,
            self.x + cx1,
            self.y - cy1,
            self.x + x,
            self.y - y,
        );
    }
    fn close(&mut self) {
        self.builder.close();
    }
}

struct SkiaCanvas {
    width: u32,
    height: u32,
    base: Affine,
    transform: Transform,
    targets: Vec<Pixmap>,
    opacities: Vec<(f32, f32)>,
    clip: Vec<(Option<SkPath>, Transform, bool)>,
    mask: Option<Mask>,
    mask_dirty: bool,
}

impl SkiaCanvas {
    fn new(width: u32, height: u32, scale: f64) -> Self {
        let base = Affine::scale(scale);
        Self {
            width,
            height,
            base,
            transform: transform_of(base),
            targets: vec![Pixmap::new(width, height).expect("valid pixmap size")],
            opacities: Vec::new(),
            clip: Vec::new(),
            mask: None,
            mask_dirty: false,
        }
    }

    fn set_transform(&mut self, affine: Affine) {
        self.transform = transform_of(affine);
    }

    fn push_clip(&mut self, path: Option<SkPath>, transform: Transform, antialias: bool) {
        self.clip.push((path, transform, antialias));
        self.mask_dirty = true;
    }

    fn pop_clip(&mut self) {
        self.clip.pop();
        self.mask_dirty = true;
    }

    fn ensure_mask(&mut self) {
        if self.clip.is_empty() {
            self.mask = None;
            self.mask_dirty = false;
            return;
        }
        if !self.mask_dirty && self.mask.is_some() {
            return;
        }
        let mut mask = Mask::new(self.width, self.height).expect("valid mask size");
        mask.data_mut().fill(255);
        for (path, transform, antialias) in &self.clip {
            if let Some(path) = path {
                mask.intersect_path(path, FillRule::Winding, *antialias, *transform);
            } else {
                mask.data_mut().fill(0);
                break;
            }
        }
        self.mask = Some(mask);
        self.mask_dirty = false;
    }

    fn with_target(&mut self, paint: &Paint, path: &SkPath, transform: Transform) {
        self.ensure_mask();
        let SkiaCanvas { targets, mask, .. } = self;
        let target = targets.last_mut().expect("render target exists");
        target.fill_path(path, paint, FillRule::Winding, transform, mask.as_ref());
    }

    fn fill(&mut self, path: &BezPath, paint: &Paint) {
        let Some(path) = path_from_bez(path) else {
            return;
        };
        let transform = self.transform;
        self.with_target(paint, &path, transform);
    }

    fn stroke(&mut self, path: &BezPath, paint: &Paint, width: f64, style: StrokeStyle) {
        let Some(path) = path_from_bez(path) else {
            return;
        };
        let stroke = SkStroke {
            width: width.max(0.0) as f32,
            line_cap: if style.round_caps() {
                LineCap::Round
            } else if style.square_caps() {
                LineCap::Square
            } else {
                LineCap::Butt
            },
            line_join: if style.round_joins() {
                LineJoin::Round
            } else {
                LineJoin::Miter
            },
            miter_limit: 4.0,
            ..Default::default()
        };
        let transform = self.transform;
        self.ensure_mask();
        let SkiaCanvas { targets, mask, .. } = self;
        let target = targets.last_mut().expect("render target exists");
        target.stroke_path(&path, paint, &stroke, transform, mask.as_ref());
    }

    fn push_layer(&mut self, opacity: f32, sigma: f32) {
        self.targets
            .push(Pixmap::new(self.width, self.height).expect("valid pixmap size"));
        self.opacities.push((opacity, sigma));
    }

    fn pop_opacity(&mut self) {
        let mut layer = self.targets.pop().expect("opacity layer exists");
        let (opacity, sigma) = self.opacities.pop().expect("opacity value exists");
        if sigma > 0. {
            let radius = (sigma * 0.94).round() as usize;
            if radius > 0 {
                box_blur(
                    layer.data_mut(),
                    self.width as usize,
                    self.height as usize,
                    radius,
                );
            }
        }
        let target = self.targets.last_mut().expect("render target exists");
        target.draw_pixmap(
            0,
            0,
            layer.as_ref(),
            &PixmapPaint {
                opacity,
                blend_mode: BlendMode::SourceOver,
                quality: FilterQuality::Nearest,
            },
            Transform::identity(),
            // The layer pixels were clipped when they were drawn.
            None,
        );
    }

    fn glyphs(
        &mut self,
        layout: &parley::Layout<()>,
        origin: Point,
        color: crate::Color,
        leading: Option<PlatformLeading>,
    ) -> Result<(), RenderError> {
        draw_glyphs(layout, origin, leading, |font, size, _coords, glyphs| {
            self.positioned_glyphs(font, size, &glyphs, color)
        })
    }

    fn positioned_glyphs(
        &mut self,
        font: &FontData,
        size: f32,
        glyphs: &[Glyph],
        color: crate::Color,
    ) -> Result<(), RenderError> {
        let paint = solid_paint(color);
        let font_ref = FontRef::from_index(font.data.as_ref(), font.index)
            .map_err(|e| RenderError::Glyph(e.to_string()))?;
        let outlines = font_ref.outline_glyphs();
        for glyph in glyphs {
            let Some(outline) = outlines.get(GlyphId::new(glyph.id)) else {
                continue;
            };
            let mut pen = GlyphPen::new(glyph.x, glyph.y);
            let drawn = outline.draw(
                DrawSettings::unhinted(Size::new(size), LocationRef::default()),
                &mut pen,
            );
            if drawn.is_err() {
                continue;
            }
            if let Some(path) = pen.finish() {
                let transform = self.transform;
                self.with_target(&paint, &path, transform);
            }
        }
        Ok(())
    }

    fn image(&mut self, image: &Image, rect: Rect) -> Result<(), RenderError> {
        let width = image.width();
        let height = image.height();
        let source = image.pixmap.data_as_u8_slice();
        let mut premultiplied = Vec::with_capacity(source.len());
        for pixel in source.chunks_exact(4) {
            let alpha = u32::from(pixel[3]);
            for channel in &pixel[..3] {
                premultiplied.push(((u32::from(*channel) * alpha + 127) / 255) as u8);
            }
            premultiplied.push(pixel[3]);
        }
        let Some(pixmap) = Pixmap::from_vec(
            premultiplied,
            tiny_skia::IntSize::from_wh(width, height).ok_or(RenderError::InvalidDimensions)?,
        ) else {
            return Err(RenderError::InvalidImage);
        };
        let sx = rect.width() as f32 / width as f32;
        let sy = rect.height() as f32 / height as f32;
        let local = Transform::from_translate(rect.x0 as f32, rect.y0 as f32)
            .pre_concat(Transform::from_scale(sx, sy));
        let total = self.transform.pre_concat(local);
        self.ensure_mask();
        let SkiaCanvas { targets, mask, .. } = self;
        let target = targets.last_mut().expect("render target exists");
        target.draw_pixmap(
            0,
            0,
            pixmap.as_ref(),
            &PixmapPaint {
                opacity: 1.0,
                blend_mode: BlendMode::SourceOver,
                quality: FilterQuality::Bilinear,
            },
            total,
            mask.as_ref(),
        );
        Ok(())
    }

    fn backdrop_blur(&mut self, bounds: Rect, sigma: f32, tint: crate::Color, transform: Affine) {
        if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
            return;
        }
        let Some(path) = path_from_bez(&rect_path(bounds)) else {
            return;
        };

        // Capture the current isolated target, not its parent opacity layers.
        let target = self.targets.last().expect("render target exists");
        let mut snapshot = vello_common::pixmap::Pixmap::new(self.width as u16, self.height as u16);
        snapshot
            .data_as_u8_slice_mut()
            .copy_from_slice(target.data());
        let mut filtered =
            crate::backdrop::blur_pixmap(snapshot, crate::backdrop::device_sigma(transform, sigma));
        crate::backdrop::tint_pixmap(&mut filtered, tint);
        let image =
            tiny_skia::PixmapRef::from_bytes(filtered.data_as_u8_slice(), self.width, self.height)
                .expect("filtered pixmap has the render target dimensions");

        self.ensure_mask();
        let mut mask = Mask::new(self.width, self.height).expect("valid mask size");
        mask.fill_path(&path, FillRule::Winding, true, self.transform);
        if let Some(clip) = self.mask.as_ref() {
            for (value, coverage) in mask.data_mut().iter_mut().zip(clip.data()) {
                *value = mul_div_255(*value, *coverage);
            }
        }
        let target = self.targets.last_mut().expect("render target exists");
        target.draw_pixmap(
            0,
            0,
            image,
            &PixmapPaint {
                opacity: 1.0,
                blend_mode: BlendMode::SourceOver,
                quality: FilterQuality::Nearest,
            },
            Transform::identity(),
            Some(&mask),
        );
    }

    fn shadow(&mut self, rect: &Rect, radius: f32, std_dev: f32, color: crate::Color) {
        let path = rect
            .to_rounded_rect(f64::from(radius.max(0.0)))
            .to_path(0.1);
        self.shadow_path(&path, std_dev, color);
    }

    fn shadow_path(&mut self, path: &BezPath, std_dev: f32, color: crate::Color) {
        let Some(path) = path_from_bez(path) else {
            return;
        };
        let Some(mut mask) = Mask::new(self.width, self.height) else {
            return;
        };
        mask.fill_path(&path, FillRule::Winding, true, self.transform);
        let radius = (std_dev * 1.5).round().clamp(0.0, 128.0) as usize;
        if radius > 0 {
            box_blur(
                mask.data_mut(),
                self.width as usize,
                self.height as usize,
                radius,
            );
        }
        self.ensure_mask();
        if let Some(clip) = self.mask.as_ref() {
            for (value, coverage) in mask.data_mut().iter_mut().zip(clip.data().iter()) {
                *value = mul_div_255(*value, *coverage);
            }
        }
        let (width, height) = (self.width, self.height);
        let paint = solid_paint(color);
        let target = self.targets.last_mut().expect("render target exists");
        if let Some(full) = tiny_skia::Rect::from_xywh(0.0, 0.0, width as f32, height as f32) {
            target.fill_rect(full, &paint, Transform::identity(), Some(&mask));
        }
    }

    fn finish(self) -> Result<Pixmap, RenderError> {
        self.targets
            .into_iter()
            .next()
            .ok_or(RenderError::UnbalancedScope)
    }
}

fn mul_div_255(a: u8, b: u8) -> u8 {
    let value = u32::from(a) * u32::from(b) + 128;
    ((value + (value >> 8)) >> 8) as u8
}

/// Three-pass separable box blur approximating a Gaussian of the given radius.
fn box_blur(data: &mut [u8], width: usize, height: usize, radius: usize) {
    let mut scratch = vec![0u8; data.len()];
    for _ in 0..3 {
        blur_horizontal(data, &mut scratch, width, height, radius);
        blur_vertical(&scratch, data, width, height, radius);
    }
}

fn blur_horizontal(src: &[u8], dst: &mut [u8], width: usize, height: usize, radius: usize) {
    for y in 0..height {
        let row = y * width;
        for x in 0..width {
            let start = x.saturating_sub(radius);
            let end = (x + radius).min(width - 1);
            let mut sum = 0u32;
            for sx in start..=end {
                sum += u32::from(src[row + sx]);
            }
            dst[row + x] = (sum / (end - start + 1) as u32) as u8;
        }
    }
}

fn blur_vertical(src: &[u8], dst: &mut [u8], width: usize, height: usize, radius: usize) {
    for x in 0..width {
        for y in 0..height {
            let start = y.saturating_sub(radius);
            let end = (y + radius).min(height - 1);
            let mut sum = 0u32;
            for sy in start..=end {
                sum += u32::from(src[sy * width + x]);
            }
            dst[y * width + x] = (sum / (end - start + 1) as u32) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Shape;

    fn pixel(buffer: &PixelBuffer, x: usize, y: usize) -> [u8; 4] {
        let pos = (y * buffer.width as usize + x) * 4;
        buffer.rgba[pos..pos + 4].try_into().unwrap()
    }

    #[test]
    fn renders_solid_gradient_clip_and_image() {
        let mut renderer = SkiaCpuRenderer::new();
        let mut scene = Scene::default();
        scene.fill_rect(
            Rect::new(0.0, 0.0, 64.0, 48.0),
            0.0,
            crate::Color::rgb(255, 255, 255),
        );
        scene.push_clip_path(Rect::new(0.0, 0.0, 6.0, 6.0).to_path(0.1));
        scene.fill_rect(
            Rect::new(0.0, 0.0, 12.0, 12.0),
            0.0,
            crate::Color::rgb(220, 10, 10),
        );
        scene.pop_clip();
        scene.fill_linear_gradient(
            Rect::new(16.0, 0.0, 32.0, 12.0).to_path(0.1),
            Point::new(16.0, 0.0),
            Point::new(32.0, 12.0),
            &[
                (0.0, crate::Color::rgb(255, 0, 0)),
                (1.0, crate::Color::rgb(0, 0, 255)),
            ],
        );
        let image = Image::from_rgba(
            2,
            2,
            vec![
                0, 100, 230, 255, 240, 200, 0, 255, 0, 180, 0, 255, 200, 0, 140, 255,
            ],
        )
        .unwrap();
        scene.draw_image(image, Rect::new(36.0, 0.0, 46.0, 10.0));
        scene.push_opacity(0.5);
        scene.fill_rect(
            Rect::new(36.0, 16.0, 44.0, 24.0),
            0.0,
            crate::Color::rgb(0, 0, 0),
        );
        scene.fill_rect(
            Rect::new(40.0, 16.0, 48.0, 24.0),
            0.0,
            crate::Color::rgb(0, 0, 0),
        );
        scene.push_opacity(0.5);
        scene.fill_rect(
            Rect::new(52.0, 16.0, 60.0, 24.0),
            0.0,
            crate::Color::rgb(0, 0, 0),
        );
        scene.pop_opacity();
        scene.pop_opacity();
        scene.push_clip(Rect::new(0.5, 30.0, 6.5, 36.0));
        scene.push_opacity(0.5);
        scene.fill_rect(
            Rect::new(0.0, 30.0, 7.0, 36.0),
            0.0,
            crate::Color::rgb(0, 0, 0),
        );
        scene.pop_opacity();
        scene.pop_clip();
        let pixels = renderer.render(&scene, 64, 48, 1.0).unwrap();
        assert_eq!(pixels, renderer.render(&scene, 64, 48, 1.0).unwrap());
        assert_eq!(pixel(&pixels, 4, 4), [220, 10, 10, 255]);
        assert_eq!(pixel(&pixels, 14, 4), [255, 255, 255, 255]);
        assert_eq!(pixel(&pixels, 37, 2), [0, 100, 230, 255]);
        assert_eq!(pixel(&pixels, 37, 20), [128, 128, 128, 255]);
        assert_eq!(pixel(&pixels, 42, 20), [128, 128, 128, 255]);
        assert_eq!(pixel(&pixels, 55, 20), [191, 191, 191, 255]);
        assert_eq!(pixel(&pixels, 0, 31), [191, 191, 191, 255]);
        assert_eq!(pixel(&pixels, 1, 31), [128, 128, 128, 255]);
    }
}
