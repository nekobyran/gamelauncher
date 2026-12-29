//! Native Skia CPU replay for the shared scene display list.
//!
//! This backend uses rust-skia 0.153.2 (MIT) and Skia (BSD-3-Clause).
//! Pixel parity is established independently for each reference environment.

use crate::{
    Color, Path, PathElement, PixelBuffer, RenderError,
    cpu::{dimensions, draw_glyph_runs, validate_scale, validate_text_size},
    path::ShapePrimitive,
    scene::{Command, Image, PlatformLeading, Scene},
    text::{TextDirection, TextEngine, TextMetrics, TextStyle},
};
use kurbo::{Affine, Point, Rect};
use parley::{FontData, Layout};
use skia_safe as skia;
use skrifa::MetadataProvider;
use vello_cpu::Glyph;

#[derive(Debug, thiserror::Error)]
pub enum NativeSkiaError {
    #[error(transparent)]
    Render(#[from] RenderError),
    #[error("Skia could not create the raster canvas")]
    RasterCanvas,
    #[error("Skia could not read the raster canvas pixels")]
    ReadPixels,
    #[error("Skia could not create the gradient")]
    Gradient,
    #[error("Skia could not create the image")]
    Image,
    #[error("Skia could not compile or configure the fragment shader: {0}")]
    Shader(String),
    #[error("Skia could not create the shadow filter")]
    Shadow,
    #[error("invalid sigma or Skia could not create the backdrop blur filter")]
    BackdropBlur,
}

#[derive(Default)]
struct FontResolver {
    manager: skia::FontMgr,
    collections: std::collections::HashMap<u64, skia::Data>,
    mapped_sources: std::collections::HashMap<u64, u64>,
    faces: std::collections::HashMap<(u64, u32), skia::Typeface>,
    #[cfg(target_os = "windows")]
    memory_faces: bool,
    #[cfg(target_os = "windows")]
    system_faces: std::collections::HashMap<(u64, u32), skia::Typeface>,
}

impl FontResolver {
    fn source_id(&mut self, font: &FontData) -> u64 {
        // After a fontique idle prune the same mapped TTC may have a new
        // blob ID. Skia strikes can outlive the mapping. Keep one immutable
        // copy per distinct font, shared by all of its collection indices.
        let source = font.data.id();
        let collections = &self.collections;
        *self.mapped_sources.entry(source).or_insert_with(|| {
            let bytes = font.data.as_ref();
            collections
                .iter()
                .find_map(|(id, data)| (data.as_bytes() == bytes).then_some(*id))
                .unwrap_or(source)
        })
    }

    fn from_bytes(&mut self, font: &FontData) -> Result<skia::Typeface, RenderError> {
        let source = self.source_id(font);
        let key = (source, font.index);
        if let Some(face) = self.faces.get(&key) {
            return Ok(face.clone());
        }
        let data = self
            .collections
            .entry(source)
            .or_insert_with(|| skia::Data::new_copy(font.data.as_ref()));
        let face = self
            .manager
            .new_from_data(data.clone(), Some(font.index))
            .ok_or_else(|| RenderError::Glyph("Skia could not load the shaped font".into()))?;
        self.faces.insert(key, face.clone());
        Ok(face)
    }

    #[cfg(target_os = "windows")]
    fn windows_face(&mut self, font: &FontData) -> Result<skia::Typeface, RenderError> {
        let key = (self.source_id(font), font.index);
        if let Some(face) = self.system_faces.get(&key) {
            return Ok(face.clone());
        }
        // DirectWrite rasterizes a system face differently from an in-memory
        // copy. A family name alone is insufficient for app-provided fonts.
        let loaded = self.from_bytes(font)?;
        let selected = self
            .manager
            .match_family_style(loaded.family_name(), loaded.font_style())
            .filter(|system| identical_face(system, &loaded))
            .unwrap_or(loaded);
        self.system_faces.insert(key, selected.clone());
        Ok(selected)
    }
}

#[cfg(target_os = "windows")]
fn identical_face(a: &skia::Typeface, b: &skia::Typeface) -> bool {
    let (Some(mut left), Some(mut right)) = (a.read_table_tags(), b.read_table_tags()) else {
        return false;
    };
    left.sort_unstable();
    right.sort_unstable();
    !left.is_empty()
        && left == right
        && left.iter().all(
            |&tag| match (a.copy_table_data(tag), b.copy_table_data(tag)) {
                (Some(x), Some(y)) => x.as_bytes() == y.as_bytes(),
                _ => false,
            },
        )
}

/// CPU renderer using Skia's native raster and glyph engines.
#[derive(Default)]
pub struct NativeSkiaRenderer {
    text: TextEngine,
    fonts: FontResolver,
    #[cfg(windows)]
    spot: spot::SpotCache,
}

impl NativeSkiaRenderer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Keep the shaped font bytes as the Skia typeface, even when Windows
    /// has a matching system face. Mirrors Flutter FontLoader assets.
    #[cfg(target_os = "windows")]
    pub fn with_memory_typefaces(mut self) -> Self {
        self.fonts.memory_faces = true;
        self
    }

    pub fn register_font(&mut self, bytes: Vec<u8>) -> Result<(), RenderError> {
        self.text.register_font(bytes)
    }

    pub fn release_idle_resources(&mut self) {
        self.text.release_paint_cache();
        self.fonts.mapped_sources.clear();
        #[cfg(windows)]
        self.spot.clear();
    }

    /// Rasterize directly into a window-owned BGRA surface. Keep translucent
    /// edges premultiplied throughout the desktop compositing path.
    pub fn render_bgra_surface(
        &mut self,
        pixels: &mut [u8],
        scene: &Scene,
        width: u32,
        height: u32,
        scale: f64,
    ) -> Result<(), NativeSkiaError> {
        let (w, h) = dimensions(width, height)?;
        validate_scale(scale)?;
        let info = skia::ImageInfo::new(
            (i32::from(w), i32::from(h)),
            skia::ColorType::BGRA8888,
            skia::AlphaType::Premul,
            skia::ColorSpace::new_srgb(),
        );
        let canvas = skia::Canvas::from_raster_direct(&info, pixels, None, None)
            .ok_or(NativeSkiaError::RasterCanvas)?;
        canvas.clear(skia::Color::TRANSPARENT);
        canvas.scale((scale as f32, scale as f32));
        replay(
            &canvas,
            &mut self.text,
            &mut self.fonts,
            #[cfg(windows)]
            &mut self.spot,
            scene,
            true,
            scale as f32,
            scale as f32,
        )
    }

    /// Paint an opaque softbuffer surface in its native 0x00RRGGBB format.
    pub fn render_rgb_surface(
        &mut self,
        pixels: &mut [u32],
        scene: &Scene,
        width: u32,
        height: u32,
        scale: f64,
    ) -> Result<(), NativeSkiaError> {
        self.render_bgra_surface(
            bytemuck::cast_slice_mut(pixels),
            scene,
            width,
            height,
            scale,
        )?;
        for pixel in pixels {
            *pixel = u32::from_le(*pixel) & 0x00ff_ffff;
        }
        Ok(())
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

    pub fn measure_styled_text_in_direction(
        &mut self,
        text: &str,
        style: TextStyle,
        width: Option<f32>,
        direction: TextDirection,
    ) -> TextMetrics {
        self.text
            .measure_styled_in_direction(text, style, width, direction)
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
    ) -> Result<PixelBuffer, NativeSkiaError> {
        self.render_internal(scene, width, height, scale, scale, false)
    }

    /// Render using a premultiplied working surface and return straight RGBA8.
    /// This supports transparent compositions which must retain the rounding
    /// behavior of a premultiplied raster target.
    pub fn render_with_premultiplied_compositing(
        &mut self,
        scene: &Scene,
        width: u32,
        height: u32,
        scale: f64,
    ) -> Result<PixelBuffer, NativeSkiaError> {
        self.render_internal(scene, width, height, scale, scale, true)
    }

    /// Export a recorded view at a different resolution from its source
    /// device. Flutter records the physical-shadow light height in the source
    /// view's device pixels, independently of RepaintBoundary.toImage scale.
    pub fn render_view_at_scale(
        &mut self,
        scene: &Scene,
        width: u32,
        height: u32,
        export_scale: f64,
        device_scale: f64,
    ) -> Result<PixelBuffer, NativeSkiaError> {
        self.render_internal(scene, width, height, export_scale, device_scale, true)
    }

    fn render_internal(
        &mut self,
        scene: &Scene,
        width: u32,
        height: u32,
        scale: f64,
        device_scale: f64,
        premultiplied: bool,
    ) -> Result<PixelBuffer, NativeSkiaError> {
        let (w, h) = dimensions(width, height)?;
        validate_scale(scale)?;
        validate_scale(device_scale)?;
        let row_bytes = usize::from(w) * 4;
        let mut pixels = vec![0; row_bytes * usize::from(h)];
        let mut rgba = if premultiplied {
            vec![0; pixels.len()]
        } else {
            Vec::new()
        };
        let info = skia::ImageInfo::new(
            (i32::from(w), i32::from(h)),
            if premultiplied {
                skia::ColorType::BGRA8888
            } else {
                skia::ColorType::RGBA8888
            },
            if premultiplied {
                skia::AlphaType::Premul
            } else {
                skia::AlphaType::Unpremul
            },
            skia::ColorSpace::new_srgb(),
        );
        {
            let canvas = skia::Canvas::from_raster_direct(&info, &mut pixels, None, None)
                .ok_or(NativeSkiaError::RasterCanvas)?;
            canvas.clear(skia::Color::TRANSPARENT);
            canvas.scale((scale as f32, scale as f32));
            replay(
                &canvas,
                &mut self.text,
                &mut self.fonts,
                #[cfg(windows)]
                &mut self.spot,
                scene,
                premultiplied,
                scale as f32,
                device_scale as f32,
            )?;
            if premultiplied {
                let output_info = skia::ImageInfo::new(
                    (i32::from(w), i32::from(h)),
                    skia::ColorType::RGBA8888,
                    skia::AlphaType::Unpremul,
                    skia::ColorSpace::new_srgb(),
                );
                if !canvas.read_pixels(&output_info, &mut rgba, row_bytes, (0, 0)) {
                    return Err(NativeSkiaError::ReadPixels);
                }
            }
        }
        if !premultiplied {
            rgba = pixels;
        }
        Ok(PixelBuffer {
            width,
            height,
            rgba,
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Scope {
    Clip,
    Transform,
    Opacity,
    DistributedOpacity(f32),
    #[cfg(windows)]
    RoundedLayer(Rect, f64),
}

fn distributed_opacity(scopes: &[Scope]) -> Option<f32> {
    let mut opacity = 1.0_f32;
    let mut active = false;
    for scope in scopes.iter().rev() {
        match scope {
            Scope::DistributedOpacity(alpha) => {
                opacity *= *alpha;
                active = true;
            }
            Scope::Clip | Scope::Transform => {}
            #[cfg(windows)]
            Scope::RoundedLayer(..) => break,
            Scope::Opacity => break,
        }
    }
    active.then_some(opacity)
}

fn apply_distributed_opacity(paint: &mut skia::Paint, scopes: &[Scope]) {
    if let Some(opacity) = distributed_opacity(scopes) {
        paint.set_alpha_f(paint.alpha_f() * opacity);
    }
}

const SHADOW_LIGHT: (f32, f32, f32) = (0.0, -1.0, 1.0);
const SHADOW_RADIUS_RATIO: f32 = 800.0 / 600.0;

fn replay(
    canvas: &skia::Canvas,
    text: &mut TextEngine,
    fonts: &mut FontResolver,
    #[cfg(windows)] spot: &mut spot::SpotCache,
    scene: &Scene,
    distribute_opacity: bool,
    export_scale: f32,
    device_pixel_ratio: f32,
) -> Result<(), NativeSkiaError> {
    let mut scopes = Vec::new();
    let mut label_index = 0;
    // Flutter retains the display list through the entire frame. Skia ties
    // cached shadow meshes to the originating path's generation listener.
    let mut shadow_paths = Vec::new();
    let mut coverage_mask = Vec::new();
    #[cfg(windows)]
    let mut stencil_edges = Vec::new();
    let mut commands = scene.commands.iter().enumerate();
    while let Some((index, command)) = commands.next() {
        match command {
            Command::Fill(path, color) => {
                let mut paint = solid_paint(*color);
                apply_distributed_opacity(&mut paint, &scopes);
                #[cfg(windows)]
                if let Some(Command::PushClipPath(clip, true)) = scene.commands.get(index + 1)
                    && clip.as_bez_path() == path.as_bez_path()
                    && clip_coverage::fill(canvas, path, &paint, &mut stencil_edges)
                {
                    continue;
                }
                #[cfg(windows)]
                if shape_coverage::draw(canvas, path, &paint)? {
                    continue;
                }
                #[cfg(any(target_os = "android", windows))]
                if paint.alpha_f() < 1.0 {
                    paint.set_blender(precise_src_over().map_err(NativeSkiaError::Shader)?);
                }
                if distribute_opacity
                    && let Some(ShapePrimitive::Circle { center, radius }) = path.primitive()
                    && state_layer::draw_circle(canvas, center, radius, &paint, &mut coverage_mask)
                {
                    continue;
                }
                #[cfg(windows)]
                if clip_coverage::composite_scrim(canvas, path, &paint, &mut stencil_edges) {
                    continue;
                }
                draw_shape(canvas, path, &paint);
            }
            Command::Stroke(path, color, width, style) => {
                let mut paint = solid_paint(*color);
                paint.set_style(skia::paint::Style::Stroke);
                paint.set_stroke_width(*width as f32);
                paint.set_stroke_cap(if style.round_caps() {
                    skia::paint::Cap::Round
                } else if style.square_caps() {
                    skia::paint::Cap::Square
                } else {
                    skia::paint::Cap::Butt
                });
                paint.set_stroke_join(if style.round_joins() {
                    skia::paint::Join::Round
                } else {
                    skia::paint::Join::Miter
                });
                apply_distributed_opacity(&mut paint, &scopes);
                #[cfg(windows)]
                if shape_coverage::draw(canvas, path, &paint)? {
                    continue;
                }
                draw_shape(canvas, path, &paint);
            }
            Command::LinearGradient(_, _, _, _, crate::scene::GradientBlend::Backdrop) => {
                // Already drawn inside the preceding backdrop layer.
            }
            Command::LinearGradient(path, start, end, stops, blend) => {
                let (start, end) = match path.primitive() {
                    Some(ShapePrimitive::AttachedCard {
                        recording_origin, ..
                    }) => (
                        *start - recording_origin.to_vec2(),
                        *end - recording_origin.to_vec2(),
                    ),
                    _ => (*start, *end),
                };
                let mut paint = gradient_paint(start, end, stops)?;
                if *blend == crate::scene::GradientBlend::AlphaMask {
                    // Flutter RenderParagraph applies a white fade to the
                    // premultiplied glyphs, including their alpha channel.
                    paint.set_blend_mode(skia::BlendMode::Modulate);
                }
                apply_distributed_opacity(&mut paint, &scopes);
                draw_shape(canvas, path, &paint);
            }
            Command::FragmentShader(bounds, shader) => {
                if let Some(band) = shader.0.sweep_band() {
                    let mut paint = sweep_paint(*bounds, band)?;
                    apply_distributed_opacity(&mut paint, &scopes);
                    canvas.draw_rect(sk_rect(*bounds), &paint);
                } else if let Some(source) = shader.0.sksl() {
                    draw_runtime_shader(canvas, *bounds, source)?;
                } else {
                    let image =
                        shader.rasterize(*bounds, Affine::scale(f64::from(export_scale)))?;
                    draw_image(canvas, &image, *bounds)?;
                }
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
                let paint = solid_paint(*color);
                if let Some(leading) = *platform_leading {
                    draw_platform_lines(
                        canvas,
                        fonts,
                        &layout,
                        *origin,
                        *style,
                        value,
                        leading,
                        &paint,
                        scene.windows_ui_fonts,
                    )?;
                } else {
                    draw_glyph_runs(&layout, *origin, |run, glyphs| {
                        let sk_font = make_skia_run_font(fonts, run, scene.windows_ui_fonts)?;
                        draw_skia_positioned_glyphs(canvas, &sk_font, &glyphs, &paint)
                    })?;
                }
            }
            Command::Glyphs {
                font,
                size,
                glyphs,
                color,
            } => {
                validate_text_size(*size)?;
                draw_skia_glyphs(
                    canvas,
                    fonts,
                    &font.data,
                    *size,
                    glyphs,
                    &solid_paint(*color),
                )?;
            }
            Command::Image(image, rect) => draw_image(canvas, image, *rect)?,
            Command::Shadow(rect, radii, sigma, color) => {
                let mut paint = solid_paint(*color);
                if *sigma > 0.0 {
                    let filter = skia::MaskFilter::blur(skia::BlurStyle::Normal, *sigma, true)
                        .ok_or(NativeSkiaError::Shadow)?;
                    paint.set_mask_filter(filter);
                }
                apply_distributed_opacity(&mut paint, &scopes);
                if *radii == [radii[0]; 4] {
                    canvas.draw_round_rect(sk_rect(*rect), radii[0], radii[0], &paint);
                } else {
                    canvas.draw_rrect(sk_rrect_corners(*rect, radii.map(f64::from)), &paint);
                }
            }
            Command::PhysicalShadow(path, elevation, color, transparent_occluder) => {
                use skia::utils::shadow_utils::{ShadowFlags, compute_tonal_colors};
                let [r, g, b, a] = color.to_rgba8();
                #[cfg(windows)]
                if r | g | b == 0
                    && spot.draw(canvas, path, *elevation, a, device_pixel_ratio)?
                {
                    continue;
                }
                let source = skia::Color::from_argb(a, r, g, b);
                // Flutter's engine truncates these two alpha components before tonal mapping.
                let ambient = source.with_a((0.039_f32 * f32::from(a)) as u8);
                let spot = source.with_a((0.25_f32 * f32::from(a)) as u8);
                let (ambient, spot) = compute_tonal_colors(ambient, spot);
                let mut flags = ShadowFlags::DIRECTIONAL_LIGHT;
                if *transparent_occluder {
                    flags |= ShadowFlags::TRANSPARENT_OCCLUDER;
                }
                with_recorded_attached_path(canvas, path, |path| {
                    shadow_paths.push(path.clone());
                    canvas.draw_shadow(
                        path,
                        (0.0, 0.0, device_pixel_ratio * *elevation),
                        SHADOW_LIGHT,
                        SHADOW_RADIUS_RATIO,
                        ambient,
                        spot,
                        flags,
                    );
                });
            }
            Command::BackdropBlur {
                bounds,
                sigma,
                tint,
            } => draw_backdrop_blur(
                canvas,
                *bounds,
                *sigma,
                *tint,
                scene.commands.get(index + 1),
            )?,
            Command::PushClip(rect, antialias) => {
                canvas.save();
                canvas.clip_rect(sk_rect(*rect), skia::ClipOp::Intersect, *antialias);
                scopes.push(Scope::Clip);
            }
            Command::PushClipPath(path, antialias) => {
                #[cfg(windows)]
                if *antialias
                    && let Some(Scope::RoundedLayer(outer, radius)) = scopes.last()
                    && let Some(consumed) = texture::clipped_image(
                        canvas, *outer, *radius, path, &scene.commands[index + 1..],
                    )?
                {
                    commands.nth(consumed - 1);
                    continue;
                }
                canvas.save();
                #[cfg(windows)]
                if *antialias
                    && let Some(Command::PushOpacity(opacity, Some(bounds))) = scene.commands.get(index + 1)
                    && let Some(ShapePrimitive::RoundedRect { rect, radius, .. }) = path.primitive()
                    && texture::clip_layer(canvas, rect, radius)?
                {
                    scopes.push(Scope::Clip);
                    let alpha = distributed_opacity(&scopes).unwrap_or(1.0) * opacity.clamp(0.0, 1.0);
                    canvas.save_layer_alpha_f(sk_rect(*bounds), alpha);
                    scopes.push(Scope::RoundedLayer(rect, radius));
                    commands.next();
                    continue;
                }
                if let Some(ShapePrimitive::RoundedRect {
                    rect,
                    radius,
                    draw_as_path: false,
                    ..
                }) = path.primitive()
                {
                    let rounded =
                        skia::RRect::new_rect_xy(sk_rect(rect), radius as f32, radius as f32);
                    canvas.clip_rrect(rounded, skia::ClipOp::Intersect, *antialias);
                } else if let Some((origin, path)) = recorded_attached_path(path) {
                    let matrix = canvas.local_to_device();
                    canvas.translate((origin.x as f32, origin.y as f32));
                    canvas.clip_path(&path, skia::ClipOp::Intersect, *antialias);
                    canvas.set_matrix(&matrix);
                } else {
                    canvas.clip_path(
                        &to_skia_primitive_path(path),
                        skia::ClipOp::Intersect,
                        *antialias,
                    );
                }
                scopes.push(Scope::Clip);
            }
            Command::PopClip => pop_scope(canvas, &mut scopes, Scope::Clip)?,
            Command::PushTransform(transform) => {
                canvas.save();
                canvas.concat(&sk_matrix(*transform));
                scopes.push(Scope::Transform);
            }
            Command::PopTransform => pop_scope(canvas, &mut scopes, Scope::Transform)?,
            Command::PushImageBlur(sigma, opacity) => {
                let filter = skia::image_filters::blur(
                    (*sigma, *sigma),
                    skia::TileMode::Decal,
                    None::<skia::ImageFilter>,
                    skia::image_filters::CropRect::NO_CROP_RECT,
                )
                .ok_or(NativeSkiaError::BackdropBlur)?;
                let mut paint = skia::Paint::default();
                paint.set_image_filter(filter);
                paint.set_alpha_f(*opacity * distributed_opacity(&scopes).unwrap_or(1.));
                canvas.save_layer(&skia::canvas::SaveLayerRec::default().paint(&paint));
                scopes.push(Scope::Opacity);
            }
            Command::PushOpacity(opacity, bounds) => {
                let opacity = opacity.clamp(0.0, 1.0);
                let combined = distributed_opacity(&scopes).unwrap_or(1.0) * opacity;
                if bounds.is_none()
                    && distribute_opacity
                    && opacity > 0.0
                    && opacity < 1.0
                    && has_single_fill(&scene.commands[index + 1..])
                {
                    canvas.save();
                    scopes.push(Scope::DistributedOpacity(opacity));
                } else if bounds.is_none() && opacity >= 1.0 {
                    canvas.save();
                    scopes.push(Scope::Opacity);
                } else {
                    let layer = bounds.map(sk_rect).or_else(|| {
                        attached_layer_bounds(
                            &scene.commands[index + 1..],
                            canvas,
                            device_pixel_ratio,
                        )
                    });
                    canvas.save_layer_alpha_f(layer, combined);
                    scopes.push(Scope::Opacity);
                }
            }
            Command::PopOpacity => match scopes.pop() {
                #[cfg(windows)]
                Some(Scope::RoundedLayer(..)) => {
                    canvas.restore();
                }
                Some(Scope::Opacity | Scope::DistributedOpacity(_)) => {
                    canvas.restore();
                }
                _ => return Err(RenderError::UnbalancedScope.into()),
            },
        }
    }
    text.finish_paint(label_index);
    if !scopes.is_empty() {
        return Err(RenderError::UnbalancedScope.into());
    }
    Ok(())
}

// Flutter resolves an unspecified BackdropFilter blur's tile mode to Mirror.
// Its Skia dispatcher uses that mode for both the filter and the save layer.
// BSD-3-Clause, see assets/Flutter-Engine-LICENSE.txt.
// https://github.com/flutter/flutter/blob/cf636b1dfb818dd6a3ff16e390e93b1a036969c8/engine/src/flutter/lib/ui/compositing/scene_builder.cc#L181-L196
// https://github.com/flutter/flutter/blob/cf636b1dfb818dd6a3ff16e390e93b1a036969c8/engine/src/flutter/display_list/skia/dl_sk_dispatcher.cc#L53-L84
fn draw_backdrop_blur(
    canvas: &skia::Canvas,
    bounds: Rect,
    sigma: f32,
    tint: Color,
    child: Option<&Command>,
) -> Result<(), NativeSkiaError> {
    if !sigma.is_finite() || sigma < 0.0 {
        return Err(NativeSkiaError::BackdropBlur);
    }
    let filter = if sigma < 1.0 / 4096.0 {
        None
    } else {
        Some(
            skia::image_filters::blur(
                (sigma, sigma),
                skia::TileMode::Mirror,
                None::<skia::ImageFilter>,
                skia::image_filters::CropRect::NO_CROP_RECT,
            )
            .ok_or(NativeSkiaError::BackdropBlur)?,
        )
    };
    let bounds = sk_rect(bounds);
    let layer = skia::canvas::SaveLayerRec::default()
        .bounds(&bounds)
        .backdrop_tile_mode(skia::TileMode::Mirror);
    let layer = if let Some(filter) = &filter {
        layer.backdrop(filter)
    } else {
        layer
    };
    canvas.save();
    canvas.clip_rect(bounds, skia::ClipOp::Intersect, true);
    canvas.save_layer(&layer);
    if let Some(Command::LinearGradient(
        path,
        start,
        end,
        stops,
        crate::scene::GradientBlend::Backdrop,
    )) = child
    {
        draw_shape(canvas, path, &gradient_paint(*start, *end, stops)?);
    } else {
        canvas.draw_rect(bounds, &solid_paint(tint));
    }
    canvas.restore();
    canvas.restore();
    Ok(())
}

fn draw_skia_glyphs(
    canvas: &skia::Canvas,
    fonts: &mut FontResolver,
    font: &FontData,
    size: f32,
    glyphs: &[Glyph],
    paint: &skia::Paint,
) -> Result<(), RenderError> {
    let sk_font = make_skia_font(fonts, font, size, &[], false)?;
    draw_skia_positioned_glyphs(canvas, &sk_font, glyphs, paint)
}

fn make_skia_run_font(
    fonts: &mut FontResolver,
    run: parley::Run<'_, ()>,
    use_system: bool,
) -> Result<skia::Font, RenderError> {
    let synthesis = run.synthesis();
    let mut variations = synthesis
        .variation_settings()
        .map(|(tag, value)| (skrifa::Tag::new(&tag.to_bytes()), value))
        .collect::<Vec<_>>();
    let shaped = run.normalized_coords();
    if !shaped.is_empty() || !variations.is_empty() {
        let font = skrifa::FontRef::from_index(run.font().data.as_ref(), run.font().index)
            .map_err(|error| RenderError::Glyph(error.to_string()))?;
        let optical = skrifa::Tag::new(b"opsz");
        if font.axes().get_by_tag(optical).is_some() {
            variations.retain(|(tag, _)| *tag != optical);
            variations.push((optical, TextStyle::new(run.font_size()).optical_size()));
        }
        let location = font.axes().location(variations.iter().copied());
        let matches = if shaped.is_empty() {
            location.coords().iter().all(|coord| coord.to_bits() == 0)
        } else {
            location
                .coords()
                .iter()
                .map(|coord| coord.to_bits())
                .eq(bytemuck::cast_slice::<_, i16>(shaped).iter().copied())
        };
        if !matches {
            return Err(RenderError::Glyph(
                "native Skia cannot reproduce the shaped font variation coordinates".into(),
            ));
        }
    }
    // Parley applies synthesis variations before any explicit variations.
    // https://github.com/linebender/parley/blob/v0.14.0/parley_engine/src/shape/shaper.rs
    let coordinates = variations
        .iter()
        .map(
            |(tag, value)| skia::font_arguments::variation_position::Coordinate {
                axis: u32::from_be_bytes(tag.to_be_bytes()).into(),
                value: *value,
            },
        )
        .collect::<Vec<_>>();
    let font = make_skia_font(fonts, run.font(), run.font_size(), &coordinates, use_system)?;
    #[cfg(target_os = "android")]
    let font = {
        // Android images often ship a single regular CJK collection. Respect
        // the shaper's requested synthetic weight when no bold face exists.
        let mut font = font;
        font.set_embolden(synthesis.embolden());
        font
    };
    Ok(font)
}

fn make_skia_font(
    fonts: &mut FontResolver,
    font: &FontData,
    size: f32,
    coordinates: &[skia::font_arguments::variation_position::Coordinate],
    _use_system: bool,
) -> Result<skia::Font, RenderError> {
    #[cfg(target_os = "windows")]
    let mut typeface = if _use_system && !fonts.memory_faces && coordinates.is_empty() {
        fonts.windows_face(font)?
    } else {
        fonts.from_bytes(font)?
    };
    #[cfg(not(target_os = "windows"))]
    let mut typeface = fonts.from_bytes(font)?;
    if !coordinates.is_empty() {
        let mut args = skia::FontArguments::new()
            .set_variation_design_position(skia::font_arguments::VariationPosition { coordinates });
        args.set_collection_index(font.index as usize);
        typeface = typeface.clone_with_arguments(&args).ok_or_else(|| {
            RenderError::Glyph("Skia could not apply the shaped font variations".into())
        })?;
    }
    let mut sk_font = skia::Font::from_typeface(typeface, size);
    sk_font.set_edging(skia::font::Edging::AntiAlias);
    sk_font.set_hinting(skia::FontHinting::Slight);
    sk_font.set_subpixel(true);
    Ok(sk_font)
}

// Impeller rasterizes monochrome glyphs in black and tints them at draw time.
// Android can skip the mask for Skia's black luminance bucket. Windows also
// adjusts coverage before blending, including for dark gray text.
// https://github.com/flutter/flutter/blob/master/engine/src/flutter/impeller/typographer/font_glyph_pair.h
// https://github.com/google/skia/blob/main/src/core/SkColorData.h
#[cfg(any(windows, target_os = "android"))]
fn needs_glyph_mask(font: &skia::Font, color: skia::Color) -> bool {
    let [r, g, b] = [color.r(), color.g(), color.b()].map(u32::from);
    let luminance = (r * 54 + g * 183 + b * 19) >> 8;
    if cfg!(target_os = "android") && luminance < 32 {
        return false;
    }
    let face = font.typeface();
    ![b"CBDT", b"COLR", b"sbix", b"SVG "]
        .into_iter()
        .any(|tag| face.get_table_size(u32::from_be_bytes(*tag)).is_some())
}

// Impeller blends the premultiplied foreground and destination before
// rounding to RGBA8. Skia's optimized integer SrcOver path can round both
// terms separately. Use the float pipeline for text and translucent fills.
#[cfg(any(target_os = "android", windows))]
fn precise_src_over() -> Result<skia::Blender, String> {
    thread_local! {
        static BLENDER: Result<skia::Blender, String> = skia::RuntimeEffect::make_for_blender(
            if cfg!(windows) {
                "half4 main(half4 src, half4 dst) {
                    float4 fixedColor = floor(src * 4096.0) / 4096.0;
                    float4 pixel = ceil(fixedColor * 255.0 - 0.5);
                    return half4((pixel + dst * (255.0 - pixel.a)) / 255.0);
                }"
            } else {
                "half4 main(half4 src, half4 dst) { return src + dst * (1.0 - src.a); }"
            },
            None,
        ).and_then(|effect| effect.make_blender(skia::Data::new_empty(), None)
            .ok_or_else(|| "Could not create Skia source-over blender".to_owned()));
    }
    BLENDER.with(Clone::clone)
}

// Flutter Impeller uses Rec. 709 luminance to choose the coverage exponent.
// https://github.com/flutter/flutter/blob/master/engine/src/flutter/impeller/entity/contents/text_contents.cc
// https://github.com/flutter/flutter/blob/master/engine/src/flutter/impeller/entity/shaders/glyph_atlas.frag
#[cfg(windows)]
fn windows_glyph_blender(color: skia::Color4f) -> Result<skia::Blender, RenderError> {
    use std::cell::RefCell;
    thread_local! {
        static EFFECT: Result<skia::RuntimeEffect, String> = skia::RuntimeEffect::make_for_blender(
            "uniform shader ramp;
             half4 main(half4 mask, half4 dst) {
                 half4 src = ramp.eval(float2(mask.a * 255.0 + 0.5, 0.5));
                 return src + dst * (1.0 - src.a);
             }",
            None,
        );
        static CACHE: RefCell<Vec<(skia::Color4f, skia::Blender)>> = const { RefCell::new(Vec::new()) };
    }
    if let Some(found) = CACHE.with_borrow(|entries| {
        entries
            .iter()
            .find(|entry| entry.0 == color)
            .map(|entry| entry.1.clone())
    }) {
        return Ok(found);
    }
    // Use the A8 mask as the index. The approximate pow in the raster
    // pipeline can cross an intermediate fixed-point boundary near a tie.
    let luma = 0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b;
    let contrast = 1.0 + 1.2 * luma;
    let mut ramp = [[0u8; 4]; 256];
    for (i, pixel) in ramp.iter_mut().enumerate() {
        let alpha = color.a * (1.0 - (1.0 - i as f32 / 255.0).powf(contrast));
        *pixel = [color.r, color.g, color.b, 1.0].map(|channel| {
            let fixed = (channel * alpha * 4096.0).floor();
            (fixed * (255.0 / 4096.0)).round() as u8
        });
    }
    let info = skia::ImageInfo::new(
        (256, 1),
        skia::ColorType::RGBA8888,
        skia::AlphaType::Premul,
        None,
    );
    let shader = skia::images::raster_from_data(
        &info,
        skia::Data::new_copy(bytemuck::cast_slice(&ramp)),
        info.min_row_bytes(),
    )
    .and_then(|image| image.to_shader(None, skia::SamplingOptions::default(), None))
    .ok_or_else(|| RenderError::Glyph("Cannot create the glyph coverage ramp".into()))?;
    let blender = EFFECT.with(|effect| {
        effect
            .as_ref()
            .map_err(|error| RenderError::Glyph(error.clone()))?
            .make_blender(skia::Data::new_empty(), &[shader.into()][..])
            .ok_or_else(|| RenderError::Glyph("Cannot create the Windows glyph blender".into()))
    })?;
    CACHE.with_borrow_mut(|entries| {
        if entries.len() == 32 {
            entries.remove(0);
        }
        entries.push((color, blender.clone()));
    });
    Ok(blender)
}

fn draw_skia_positioned_glyphs(
    canvas: &skia::Canvas,
    sk_font: &skia::Font,
    glyphs: &[Glyph],
    paint: &skia::Paint,
) -> Result<(), RenderError> {
    let ids = glyphs
        .iter()
        .map(|glyph| u16::try_from(glyph.id).map_err(|error| RenderError::Glyph(error.to_string())))
        .collect::<Result<Vec<_>, _>>()?;
    let positions = glyphs
        .iter()
        .map(|glyph| skia::Point::new(glyph.x, glyph.y))
        .collect::<Vec<_>>();
    #[cfg(any(windows, target_os = "android"))]
    if !ids.is_empty() && needs_glyph_mask(sk_font, paint.color()) {
        let mut tint = skia::Paint::default();
        #[cfg(windows)]
        tint.set_blender(windows_glyph_blender(paint.color4f())?);
        #[cfg(target_os = "android")]
        tint.set_blender(precise_src_over().map_err(RenderError::Glyph)?);
        #[cfg(target_os = "android")]
        tint.set_color_filter(skia::color_filters::blend(
            paint.color(),
            skia::BlendMode::SrcIn,
        ));
        let draw = |ids: &[u16], positions: &[skia::Point]| -> Result<(), RenderError> {
            let mut bounds = skia::Rect::default();
            bounds.set_bounds(positions);
            bounds.outset((sk_font.size() * 2.0, sk_font.size() * 2.0));
            // Impeller rasterizes the atlas upright before reflecting it.
            // DirectWrite hinting is not invariant under negative scales.
            #[cfg(windows)]
            {
                let matrix = canvas.local_to_device_as_3x3();
                let sx = matrix.scale_x();
                let sy = matrix.scale_y();
                if (sx < 0.0 || sy < 0.0)
                    && matrix.skew_x().abs() < f32::EPSILON
                    && matrix.skew_y().abs() < f32::EPSILON
                    && !matrix.has_perspective()
                    && sx.abs() == sy.abs()
                {
                    let scale = sx.abs();
                    let x = (bounds.left * scale).floor();
                    let y = (bounds.top * scale).floor();
                    let width = (bounds.right * scale).ceil() - x;
                    let height = (bounds.bottom * scale).ceil() - y;
                    let info = skia::ImageInfo::new_a8((width as i32, height as i32));
                    let mut pixels = vec![0; info.compute_min_byte_size()];
                    {
                        let atlas =
                            skia::Canvas::from_raster_direct(&info, &mut pixels, None, None)
                                .ok_or_else(|| {
                                    RenderError::Glyph("Cannot rasterize reflected glyphs".into())
                                })?;
                        atlas.translate((-x, -y));
                        atlas.scale((scale, scale));
                        let mut ink = skia::Paint::default();
                        ink.set_anti_alias(true);
                        atlas.draw_glyphs_at(ids, positions, (0., 0.), sk_font, &ink);
                    }
                    let image = skia::images::raster_from_data(
                        &info,
                        skia::Data::new_copy(&pixels),
                        info.min_row_bytes(),
                    )
                    .ok_or_else(|| RenderError::Glyph("Cannot create glyph atlas".into()))?;
                    let dst =
                        skia::Rect::from_xywh(x / scale, y / scale, width / scale, height / scale);
                    canvas.draw_image_rect(&image, None, dst, &tint);
                    return Ok(());
                }
            }
            let layer = skia::canvas::SaveLayerRec::default()
                .bounds(&bounds)
                .paint(&tint);
            // An arbitrary blender can affect transparent pixels, so saveLayer's
            // bounds alone are not a clip. Limit the coverage pass to this run.
            #[cfg(windows)]
            {
                canvas.save();
                canvas.clip_rect(bounds, None, false);
            }
            canvas.save_layer(&layer);
            let mut mask = skia::Paint::default();
            mask.set_anti_alias(true);
            canvas.draw_glyphs_at(ids, positions, (0.0, 0.0), sk_font, &mask);
            canvas.restore();
            #[cfg(windows)]
            canvas.restore();
            Ok(())
        };
        #[cfg(windows)]
        {
            // Impeller blends glyph atlas quads in order. Combining overlapping
            // masks before applying nonlinear coverage alters their shared edge.
            let mut boxes = vec![skia::Rect::default(); ids.len()];
            sk_font.get_bounds(&ids, &mut boxes, None);
            let mut batch = skia::Rect::default();
            let mut start = 0;
            for (i, (mut ink, pos)) in boxes.into_iter().zip(&positions).enumerate() {
                if ink.is_empty() {
                    continue;
                }
                ink.offset((pos.x, pos.y));
                ink.outset((0.5, 0.5));
                if batch.intersects(ink) {
                    draw(&ids[start..i], &positions[start..i])?;
                    start = i;
                    batch = ink;
                } else {
                    batch.join(ink);
                }
            }
            draw(&ids[start..], &positions[start..])?;
        }
        #[cfg(target_os = "android")]
        draw(&ids, &positions)?;
        return Ok(());
    }
    #[cfg(target_os = "android")]
    let mut precise = paint.clone();
    #[cfg(target_os = "android")]
    let paint = precise.set_blender(precise_src_over().map_err(RenderError::Glyph)?);
    canvas.draw_glyphs_at(&ids, positions.as_slice(), (0.0, 0.0), sk_font, paint);
    Ok(())
}

fn draw_platform_lines(
    canvas: &skia::Canvas,
    fonts: &mut FontResolver,
    layout: &Layout<()>,
    origin: Point,
    style: TextStyle,
    text: &str,
    leading: PlatformLeading,
    paint: &skia::Paint,
    use_system: bool,
) -> Result<(), RenderError> {
    crate::cpu::draw_platform_runs(
        layout,
        origin,
        style,
        text,
        leading,
        |run| {
            let font = make_skia_run_font(fonts, run, use_system)?;
            #[cfg(target_os = "android")]
            let font = {
                // SkParagraph includes the exact 400 -> 600 boundary.
                // https://github.com/google/skia/blob/main/modules/skparagraph/src/OneLineShaper.cpp
                let mut font = font;
                if style.weight >= 600.0 {
                    let actual = *font.typeface().font_style().weight() as f32;
                    font.set_embolden(style.weight - actual >= 200.0);
                }
                font
            };
            let (_, metrics) = font.metrics();
            Ok((
                font,
                metrics.ascent - metrics.leading * 0.5,
                metrics.descent + metrics.leading * 0.5,
            ))
        },
        |font, glyphs| {
            #[cfg(target_os = "android")]
            let glyphs = {
                let mut glyphs = glyphs;
                // Parley expresses full-width advances as exactly one em.
                // Android Skia uses the FreeType face's scaled advance, which
                // can differ by a fraction of a 26.6 unit. Accumulate only
                // those advances, leaving the first glyph and kerning intact.
                let em = font.size();
                let mut drift = 0.0;
                let mut full_width = None;
                for i in 0..glyphs.len() {
                    let x = glyphs[i].x;
                    glyphs[i].x += drift;
                    if let Some(next) = glyphs.get(i + 1)
                        && next.x - x == em + style.letter_spacing
                    {
                        let id = u16::try_from(glyphs[i].id)
                            .map_err(|error| RenderError::Glyph(error.to_string()))?;
                        let width = full_width.get_or_insert_with(|| {
                            let mut widths = [0.0];
                            font.get_widths(&[id], &mut widths);
                            widths[0]
                        });
                        if (*width - em).abs() < 1.0 / 64.0 {
                            drift += *width - em;
                        }
                    }
                }
                glyphs
            };
            draw_skia_positioned_glyphs(canvas, &font, &glyphs, paint)
        },
    )
}

// Flutter distributes opacity when the contained drawing permits it.
// https://github.com/flutter/flutter/blob/cf636b1dfb818dd6a3ff16e390e93b1a036969c8/engine/src/flutter/display_list/skia/dl_sk_dispatcher.cc#L55-L75
// A group with multiple draws must retain its layer to preserve overlap semantics.
fn has_single_fill(commands: &[Command]) -> bool {
    let mut nested = Vec::new();
    let mut found = false;
    for command in commands {
        match command {
            Command::PushClip(_, _) | Command::PushClipPath(_, _) => nested.push(Scope::Clip),
            Command::PushTransform(_) => nested.push(Scope::Transform),
            Command::PopClip if nested.pop() == Some(Scope::Clip) => {}
            Command::PopTransform if nested.pop() == Some(Scope::Transform) => {}
            Command::Fill(_, _) if !found => found = true,
            Command::PopOpacity if nested.is_empty() => return found,
            _ => return false,
        }
    }
    false
}

fn pop_scope(
    canvas: &skia::Canvas,
    scopes: &mut Vec<Scope>,
    expected: Scope,
) -> Result<(), RenderError> {
    if scopes.pop() != Some(expected) {
        return Err(RenderError::UnbalancedScope);
    }
    canvas.restore();
    Ok(())
}

// Adapted from Flutter's DisplayListBuilder::DiffRoundRectToRoundRect.
// BSD-3-Clause, see assets/Flutter-Engine-LICENSE.txt.
// https://github.com/flutter/flutter/blob/cf636b1dfb818dd6a3ff16e390e93b1a036969c8/engine/src/flutter/display_list/dl_builder.cc#L41-L111
fn equivalent_border_stroke(
    outer: &skia::RRect,
    inner: &skia::RRect,
) -> Option<(skia::RRect, f32)> {
    let outer_bounds = outer.rect();
    let inner_bounds = inner.rect();
    let width = inner_bounds.left - outer_bounds.left;
    let nearly_equal = |a: f32, b: f32| (a - b).abs() <= 1e-3;
    let outer_radii = outer.simple_radii();
    let inner_radii = inner.simple_radii();
    if width <= 0.0
        || !nearly_equal(inner_bounds.top - outer_bounds.top, width)
        || !nearly_equal(outer_bounds.right - inner_bounds.right, width)
        || !nearly_equal(outer_bounds.bottom - inner_bounds.bottom, width)
        || !nearly_equal(outer_radii.x, outer_radii.y)
        || !nearly_equal(inner_radii.x, inner_radii.y)
        || !nearly_equal(outer_radii.x - inner_radii.x, width)
    {
        return None;
    }
    let half_width = width * 0.5;
    let bounds = inner_bounds.with_outset((half_width, half_width));
    let radius = inner_radii.x + half_width;
    Some((skia::RRect::new_rect_xy(bounds, radius, radius), width))
}

mod state_layer;
#[cfg(windows)]
mod clip_coverage;
#[cfg(windows)]
mod shape_coverage;
#[cfg(windows)]
mod spot;

fn draw_shape(canvas: &skia::Canvas, path: &Path, paint: &skia::Paint) {
    match path.primitive() {
        Some(ShapePrimitive::AttachedCard { .. }) => {
            with_recorded_attached_path(canvas, path, |local| {
                canvas.draw_path(local, paint);
            });
        }
        Some(
            ShapePrimitive::RoundedRect {
                draw_as_path: true, ..
            }
            | ShapePrimitive::RoundedRectCorners {
                draw_as_path: true, ..
            },
        ) => {
            canvas.draw_path(&to_skia_primitive_path(path), paint);
        }
        Some(ShapePrimitive::RoundedRect { rect, radius, .. }) => {
            let rect = sk_rect(rect);
            if radius == 0.0 {
                canvas.draw_rect(rect, paint);
                return;
            }
            let rounded = skia::RRect::new_rect_xy(&rect, radius as f32, radius as f32);
            canvas.draw_rrect(&rounded, paint);
        }
        Some(ShapePrimitive::RoundedRectCorners { rect, radii, .. }) => {
            canvas.draw_rrect(sk_rrect_corners(rect, radii), paint);
        }
        Some(ShapePrimitive::RoundedRectBorder {
            outer,
            inner,
            outer_radius,
            inner_radius,
        }) => {
            let outer =
                skia::RRect::new_rect_xy(sk_rect(outer), outer_radius as f32, outer_radius as f32);
            let inner =
                skia::RRect::new_rect_xy(sk_rect(inner), inner_radius as f32, inner_radius as f32);
            if paint.style() == skia::paint::Style::Fill {
                if let Some((middle, width)) = equivalent_border_stroke(&outer, &inner) {
                    let mut stroke = paint.clone();
                    stroke.set_style(skia::paint::Style::Stroke);
                    stroke.set_stroke_width(width);
                    canvas.draw_rrect(middle, &stroke);
                    return;
                }
            }
            canvas.draw_drrect(outer, inner, paint);
        }
        Some(ShapePrimitive::Circle { center, radius }) => {
            canvas.draw_circle(sk_point(center), radius as f32, paint);
        }
        Some(ShapePrimitive::PieSlice { .. }) => {
            canvas.draw_path(&to_skia_primitive_path(path), paint);
        }
        Some(ShapePrimitive::Arc {
            center,
            radius,
            start,
            sweep,
        }) => {
            let oval = skia::Rect::from_xywh(
                (center.x - radius) as f32,
                (center.y - radius) as f32,
                (radius * 2.0) as f32,
                (radius * 2.0) as f32,
            );
            let degrees = |angle: f64| angle as f32 * 180.0 / std::f32::consts::PI;
            canvas.draw_arc(oval, degrees(start), degrees(sweep), false, paint);
        }
        None => {
            canvas.draw_path(&to_skia_path(path), paint);
        }
    }
}

// Flutter's OpacityLayer composites the paint bounds of its children, not
// the whole viewport. For a single attached surface the shadow determines
// those bounds when every other draw is its fill or clipped to that path.
// See flutter/flow/layers/opacity_layer.cc and display_list/dl_canvas.cc.
fn attached_layer_bounds(
    commands: &[Command],
    canvas: &skia::Canvas,
    dpr: f32,
) -> Option<skia::Rect> {
    use skia::utils::shadow_utils::{ShadowFlags, local_bounds};
    let first = commands
        .iter()
        .position(|op| !matches!(op, Command::PushClip(..)))?;
    let Command::PhysicalShadow(path, elevation, _, _) = &commands[first] else {
        return None;
    };
    let shape @ ShapePrimitive::AttachedCard { .. } = path.primitive()? else {
        return None;
    };
    let mut depth = first;
    let mut surface_clip = None;
    for op in &commands[first + 1..] {
        match op {
            Command::PushClip(..) => depth += 1,
            Command::PushClipPath(clip, _) => {
                depth += 1;
                if surface_clip.is_none() && clip.primitive() == Some(shape) {
                    surface_clip = Some(depth);
                }
            }
            Command::PopClip => {
                if surface_clip == Some(depth) {
                    surface_clip = None;
                }
                depth = depth.checked_sub(1)?;
            }
            _ if surface_clip.is_some() => {}
            Command::Fill(fill, _) if fill.primitive() == Some(shape) => {}
            Command::PopOpacity if depth == 0 => {
                let (origin, local) = recorded_attached_path(path)?;
                let bounds = local_bounds(
                    &canvas.local_to_device_as_3x3(),
                    &local,
                    (0.0, 0.0, dpr * *elevation),
                    SHADOW_LIGHT,
                    SHADOW_RADIUS_RATIO,
                    ShadowFlags::DIRECTIONAL_LIGHT.bits(),
                )?;
                return Some(skia::Rect::new(
                    bounds.left + origin.x as f32,
                    bounds.top + origin.y as f32,
                    bounds.right + origin.x as f32,
                    bounds.bottom + origin.y as f32,
                ));
            }
            _ => return None,
        }
    }
    None
}

fn recorded_attached_path(path: &Path) -> Option<(Point, skia::Path)> {
    let ShapePrimitive::AttachedCard {
        rect,
        connection_radius,
        bottom_radius,
        connect_left,
        connect_right,
        recording_origin,
    } = path.primitive()?
    else {
        return None;
    };
    let local = Rect::new(
        rect.x0 - recording_origin.x,
        rect.y0 - recording_origin.y,
        rect.x1 - recording_origin.x,
        rect.y1 - recording_origin.y,
    );
    let local = Path::attached_card(
        local,
        connection_radius,
        bottom_radius,
        connect_left,
        connect_right,
    );
    Some((recording_origin, to_skia_path(&local)))
}

fn with_recorded_attached_path(canvas: &skia::Canvas, path: &Path, draw: impl FnOnce(&skia::Path)) {
    if let Some((origin, local)) = recorded_attached_path(path) {
        canvas.save();
        canvas.translate((origin.x as f32, origin.y as f32));
        draw(&local);
        canvas.restore();
    } else {
        draw(&to_skia_primitive_path(path));
    }
}

fn sk_rrect_corners(rect: Rect, radii: [f64; 4]) -> skia::RRect {
    let corners = radii.map(|r| skia::Vector::new(r as f32, r as f32));
    skia::RRect::new_rect_radii(sk_rect(rect), &corners)
}

fn to_skia_primitive_path(path: &Path) -> skia::Path {
    let mut builder = skia::PathBuilder::new();
    match path.primitive() {
        Some(
            ShapePrimitive::RoundedRect {
                rect,
                endpoint_arcs: true,
                ..
            }
            | ShapePrimitive::RoundedRectCorners {
                rect,
                endpoint_arcs: true,
                ..
            },
        ) => {
            let [tl, tr, br, bl] = match path.primitive() {
                Some(ShapePrimitive::RoundedRectCorners { radii, .. }) => radii,
                Some(ShapePrimitive::RoundedRect { radius, .. }) => [radius; 4],
                _ => unreachable!(),
            };
            let kurbo::Rect {
                x0: x,
                y0: y,
                x1: right,
                y1: bottom,
            } = rect;
            builder.move_to(((x + tl) as f32, y as f32));
            for ((a, b), (c, d), radius) in [
                ((right - tr, y), (right, y + tr), tr),
                ((right, bottom - br), (right - br, bottom), br),
                ((x + bl, bottom), (x, bottom - bl), bl),
                ((x, y + tl), (x + tl, y), tl),
            ] {
                builder.line_to((a as f32, b as f32));
                let r = radius as f32;
                builder.arc_to_radius(
                    (r, r),
                    0.,
                    skia::path_builder::ArcSize::Small,
                    skia::PathDirection::CW,
                    (c as f32, d as f32),
                );
            }
            builder.close();
        }
        Some(ShapePrimitive::RoundedRect { rect, radius, .. }) => {
            let rounded = skia::RRect::new_rect_xy(sk_rect(rect), radius as f32, radius as f32);
            builder.add_rrect(rounded, None, None);
        }
        Some(ShapePrimitive::RoundedRectCorners { rect, radii, .. }) => {
            builder.add_rrect(sk_rrect_corners(rect, radii), None, None);
        }
        Some(ShapePrimitive::PieSlice {
            center,
            radius,
            start,
            sweep,
        }) => {
            let oval = skia::Rect::new(
                (center.x - radius) as f32,
                (center.y - radius) as f32,
                (center.x + radius) as f32,
                (center.y + radius) as f32,
            );
            let degrees = |angle: f64| angle as f32 * 180.0 / std::f32::consts::PI;
            if sweep.abs() >= std::f64::consts::TAU {
                builder.add_arc(oval, degrees(start), degrees(sweep * 0.5));
                builder.arc_to(
                    oval,
                    degrees(start + sweep * 0.5),
                    degrees(sweep * 0.5),
                    false,
                );
            } else {
                builder.move_to(sk_point(center));
                builder.line_to((
                    (center.x + radius * start.cos()) as f32,
                    (center.y + radius * start.sin()) as f32,
                ));
                builder.arc_to(oval, degrees(start), degrees(sweep), false);
            }
            builder.close();
        }
        Some(ShapePrimitive::Circle { center, radius }) => {
            builder.add_circle(sk_point(center), radius as f32, None);
        }
        _ => return to_skia_path(path),
    }
    builder.detach()
}

fn to_skia_path(path: &Path) -> skia::Path {
    let mut builder = skia::PathBuilder::new();
    for element in path.elements() {
        match element {
            PathElement::MoveTo(p) => {
                builder.move_to(sk_point(p));
            }
            PathElement::LineTo(p) => {
                builder.line_to(sk_point(p));
            }
            PathElement::QuadTo(c, p) => {
                builder.quad_to(sk_point(c), sk_point(p));
            }
            PathElement::CurveTo(c0, c1, p) => {
                builder.cubic_to(sk_point(c0), sk_point(c1), sk_point(p));
            }
            PathElement::ConicTo {
                control,
                to,
                weight,
            } => {
                builder.conic_to(sk_point(control), sk_point(to), weight as f32);
            }
            PathElement::ClosePath => {
                builder.close();
            }
        }
    }
    builder.detach()
}

fn color4f(color: Color) -> skia::Color4f {
    let [r, g, b, a] = color.srgba();
    skia::Color4f::new(r, g, b, a)
}

fn solid_paint(color: Color) -> skia::Paint {
    let mut paint = skia::Paint::default();
    paint.set_anti_alias(true);
    // dart:ui Paint stores the inverse alpha in a Float32 slot. The
    // display list reconstructs it before Skia blends antialiased edges.
    // Shader stops follow the separate packed ARGB conversion below.
    let mut rgba = color4f(color);
    let inverse_alpha = 1.0_f32 - rgba.a;
    rgba.a = 1.0_f32 - inverse_alpha;
    paint.set_color4f(rgba, None);
    paint
}

fn draw_runtime_shader(
    canvas: &skia::Canvas,
    bounds: Rect,
    source: crate::ShaderSource,
) -> Result<(), NativeSkiaError> {
    use std::{cell::RefCell, collections::HashMap};
    thread_local! {
        static PROGRAMS: RefCell<HashMap<&'static str, skia::RuntimeEffect>> = RefCell::new(HashMap::new());
    }
    let effect = PROGRAMS.with(|programs| -> Result<skia::RuntimeEffect, NativeSkiaError> {
        let mut programs = programs.borrow_mut();
        if let Some(effect) = programs.get(source.source) {
            return Ok(effect.clone());
        }
        let effect = skia::RuntimeEffect::make_for_shader(source.source, None)
            .map_err(NativeSkiaError::Shader)?;
        programs.insert(source.source, effect.clone());
        Ok(effect)
    })?;
    let mut bytes = vec![0_u8; effect.uniform_size()];
    for (name, values) in &source.uniforms {
        let uniform = effect
            .find_uniform(name)
            .ok_or_else(|| NativeSkiaError::Shader(format!("missing uniform {name}")))?;
        let values = bytemuck::cast_slice::<f32, u8>(values);
        if values.len() != uniform.size_in_bytes() {
            return Err(NativeSkiaError::Shader(format!(
                "wrong size for uniform {name}"
            )));
        }
        let start = uniform.offset();
        bytes[start..start + values.len()].copy_from_slice(values);
    }
    let shader = effect
        .make_shader(skia::Data::new_copy(&bytes), &[], None)
        .ok_or_else(|| NativeSkiaError::Shader("could not instantiate fragment shader".into()))?;
    let mut paint = skia::Paint::default();
    paint.set_shader(shader);
    canvas.save();
    canvas.translate((bounds.x0 as f32, bounds.y0 as f32));
    canvas.draw_rect(
        skia::Rect::from_xywh(0.0, 0.0, bounds.width() as f32, bounds.height() as f32),
        &paint,
    );
    canvas.restore();
    Ok(())
}

fn sweep_paint(bounds: Rect, band: &crate::SweepBand) -> Result<skia::Paint, NativeSkiaError> {
    let [r, g, b, a] = band.color.to_rgba8();
    let colors =
        [0, a, 0, 0].map(|alpha| skia::Color4f::from(skia::Color::from_argb(alpha, r, g, b)));
    let positions = band.stops();
    let colors =
        skia::gradient::Colors::new(&colors, Some(&positions), skia::TileMode::Clamp, None);
    let gradient = skia::gradient::Gradient::new(colors, skia::gradient::Interpolation::default());
    let center = sk_point(band.center + bounds.origin().to_vec2());
    let local = skia::Matrix::rotate_deg_pivot(band.rotation.to_degrees() as f32, center);
    let shader =
        skia::gradient::shaders::sweep_gradient(center, (0., 360.), &gradient, Some(&local))
            .ok_or(NativeSkiaError::Gradient)?;
    let mut paint = skia::Paint::default();
    paint.set_anti_alias(true);
    paint.set_dither(true);
    paint.set_shader(shader);
    Ok(paint)
}

fn gradient_paint(
    start: Point,
    end: Point,
    stops: &[(f32, Color)],
) -> Result<skia::Paint, NativeSkiaError> {
    if stops.len() == 1 {
        return Ok(solid_paint(stops[0].1));
    }
    if stops.is_empty() {
        return Err(NativeSkiaError::Gradient);
    }
    let colors = stops
        .iter()
        // Flutter display_list/skia/dl_sk_conversions.cc converts
        // gradient stops through DlColor::argb before SkColor4f.
        .map(|(_, color)| {
            let [r, g, b, a] = color.to_rgba8();
            skia::Color4f::from(skia::Color::from_argb(a, r, g, b))
        })
        .collect::<Vec<_>>();
    let positions = stops.iter().map(|(offset, _)| *offset).collect::<Vec<_>>();
    let colors =
        skia::gradient::Colors::new(&colors, Some(&positions), skia::TileMode::Clamp, None);
    let gradient = skia::gradient::Gradient::new(colors, skia::gradient::Interpolation::default());
    let shader =
        skia::gradient::shaders::linear_gradient((sk_point(start), sk_point(end)), &gradient, None)
            .ok_or(NativeSkiaError::Gradient)?;
    let mut paint = skia::Paint::default();
    paint.set_anti_alias(true);
    // Match Flutter's Skia display list policy for gradient shaders.
    paint.set_dither(true);
    paint.set_shader(shader);
    Ok(paint)
}

#[cfg(windows)]
mod texture;
#[cfg(windows)]
pub use texture::draw_linear_image;

fn draw_image(canvas: &skia::Canvas, image: &Image, dest: Rect) -> Result<(), NativeSkiaError> {
    let width = image.width();
    let height = image.height();
    if let Some(fragments) = &image.fragments {
        let info = skia::ImageInfo::new(
            (width as i32, height as i32),
            skia::ColorType::RGBAF32,
            skia::AlphaType::Premul,
            None,
        );
        let data = skia::Data::new_copy(bytemuck::cast_slice(fragments.as_ref()));
        let source = skia::images::raster_from_data(&info, data, width as usize * 16)
            .ok_or(NativeSkiaError::Image)?;
        let sampling = skia::SamplingOptions::new(skia::FilterMode::Linear, skia::MipmapMode::None);
        canvas.draw_image_rect_with_sampling_options(
            &source,
            None,
            sk_rect(dest),
            sampling,
            &skia::Paint::default(),
        );
        return Ok(());
    }
    let source = raster_image(image)?;
    let sampling = skia::SamplingOptions::new(skia::FilterMode::Linear, skia::MipmapMode::None);
    canvas.draw_image_rect_with_sampling_options(
        &source,
        None,
        sk_rect(dest),
        sampling,
        &skia::Paint::default(),
    );
    Ok(())
}

fn raster_image(image: &Image) -> Result<skia::Image, NativeSkiaError> {
    let info = skia::ImageInfo::new(
        (image.width() as i32, image.height() as i32),
        skia::ColorType::RGBA8888,
        skia::AlphaType::Unpremul,
        skia::ColorSpace::new_srgb(),
    );
    let data = skia::Data::new_copy(image.pixmap.data_as_u8_slice());
    skia::images::raster_from_data(&info, data, info.min_row_bytes())
        .ok_or(NativeSkiaError::Image)
}

fn sk_point(p: Point) -> skia::Point {
    skia::Point::new(p.x as f32, p.y as f32)
}

fn sk_rect(r: Rect) -> skia::Rect {
    skia::Rect::new(r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32)
}

fn sk_matrix(a: Affine) -> skia::Matrix {
    let [a, b, c, d, e, f] = a.as_coeffs();
    skia::Matrix::new_all(
        a as f32, c as f32, e as f32, b as f32, d as f32, f as f32, 0.0, 0.0, 1.0,
    )
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;
    use crate::cpu::draw_glyphs;

    #[test]
    #[ignore = "requires Windows Segoe UI Variable for optical-size acceptance"]
    fn native_variable_face_receives_shaped_axes() {
        let mut engine = crate::text::variable_test_engine();
        let style = TextStyle {
            weight: 700.0,
            ..TextStyle::new(20.0)
        };
        let layout = engine.shape("Axis", style, None, TextDirection::LeftToRight);
        let line = layout.lines().next().unwrap();
        let run = line.runs().next().unwrap();
        let font = make_skia_run_font(&mut FontResolver::default(), run, false).unwrap();
        let axes = font.typeface().variation_design_position().unwrap();
        for (tag, expected) in [(b"opsz", 20.0), (b"wght", 700.0)] {
            let axis = axes
                .iter()
                .find(|item| item.axis == u32::from_be_bytes(*tag).into())
                .unwrap();
            assert_eq!(axis.value, expected);
        }
    }

    #[test]
    #[ignore = "requires the Noto Sans SC variable font used for Windows acceptance"]
    fn variable_font_scene_renders_the_shaped_weight() {
        const TEXT: &str = "暂无项目";
        const WIDTH: u32 = 180;
        const HEIGHT: u32 = 56;
        let bytes = std::fs::read(r"C:\Windows\Fonts\NotoSansSC-VF.ttf").unwrap();
        let mut renderer = NativeSkiaRenderer::new();
        renderer.register_font(bytes.clone()).unwrap();
        let style = TextStyle::new(32.0);
        let origin = Point::new(4.0, 4.0);
        let layout = renderer.text.shape(TEXT, style, None, TextDirection::Auto);
        let mut expected = vec![0; WIDTH as usize * HEIGHT as usize * 4];
        let info = skia::ImageInfo::new(
            (WIDTH as i32, HEIGHT as i32),
            skia::ColorType::RGBA8888,
            skia::AlphaType::Unpremul,
            skia::ColorSpace::new_srgb(),
        );
        let mut saw_variable_font = false;
        {
            let canvas =
                skia::Canvas::from_raster_direct(&info, &mut expected, None, None).unwrap();
            canvas.clear(skia::Color::TRANSPARENT);
            draw_glyphs(&layout, origin, None, |font, size, coords, glyphs| {
                assert!(
                    font.data.as_ref() == bytes.as_slice(),
                    "unexpected shaped font"
                );
                assert!(coords.iter().any(|coord| *coord != 0));
                saw_variable_font = true;
                let face = renderer
                    .fonts
                    .manager
                    .new_from_data(skia::Data::new_copy(font.data.as_ref()), Some(font.index))
                    .unwrap();
                let coordinates = [skia::font_arguments::variation_position::Coordinate {
                    axis: skia::font_arguments::variation_position::Coordinate::wght,
                    value: 400.0,
                }];
                let mut args = skia::FontArguments::new().set_variation_design_position(
                    skia::font_arguments::VariationPosition {
                        coordinates: &coordinates,
                    },
                );
                args.set_collection_index(font.index as usize);
                let face = face.clone_with_arguments(&args).unwrap();
                let mut reference_font = skia::Font::from_typeface(face, size);
                reference_font.set_edging(skia::font::Edging::AntiAlias);
                reference_font.set_hinting(skia::FontHinting::Slight);
                reference_font.set_subpixel(true);
                draw_skia_positioned_glyphs(
                    &canvas,
                    &reference_font,
                    &glyphs,
                    &solid_paint(Color::rgb(0, 0, 0)),
                )
            })
            .unwrap();
        }
        assert!(saw_variable_font);

        for platform_metrics in [false, true] {
            let draw = |weight: f32| {
                let mut style = style;
                style.weight = weight;
                let mut scene = Scene::default();
                if platform_metrics {
                    scene.styled_text_in_direction_with_platform_even_leading(
                        origin,
                        TEXT,
                        style,
                        None,
                        TextDirection::Auto,
                        Color::rgb(0, 0, 0),
                    );
                } else {
                    scene.styled_text(origin, TEXT, style, Color::rgb(0, 0, 0));
                }
                scene
            };
            let regular = renderer.render(&draw(400.0), WIDTH, HEIGHT, 1.0).unwrap();
            let thin = renderer.render(&draw(100.0), WIDTH, HEIGHT, 1.0).unwrap();
            assert!(
                regular
                    .rgba
                    .iter()
                    .skip(3)
                    .step_by(4)
                    .any(|alpha| *alpha != 0)
            );
            assert_ne!(regular.rgba, thin.rgba);
            if !platform_metrics {
                assert_eq!(regular.rgba, expected);
            }
            if let Some(folder) = std::env::var_os("RUSTUI_VARIABLE_FONT_EVIDENCE") {
                let name = if platform_metrics {
                    "platform-even.png"
                } else {
                    "ordinary.png"
                };
                regular
                    .write_png(std::path::PathBuf::from(folder).join(name))
                    .unwrap();
            }
            println!("platform_even={platform_metrics}, non_default_weight_rendered=true");
        }
    }

    /// Flutter's sliver items are RepaintBoundary layers recorded in local
    /// coordinates. An animated card therefore rasterizes as "translate layer
    /// offset, draw the local fractional rect", which differs by one rounding
    /// step from drawing the same device rectangle directly. At the low
    /// coverage corner of `interrupted-176` in the responsive-grid matrix that
    /// step decides blue 241 (Flutter) versus 242 (direct device rect).
    #[test]
    fn fractional_card_corner_matches_flutter_repaint_boundary_layering() {
        fn corner(buffer: &PixelBuffer) -> (u8, u8, u8, u8) {
            let index = ((185 * 600 + 137) * 4) as usize;
            (
                buffer.rgba[index],
                buffer.rgba[index + 1],
                buffer.rgba[index + 2],
                buffer.rgba[index + 3],
            )
        }
        let pink = Color::from_srgba([163.0 / 255.0, 86.0 / 255.0, 104.0 / 255.0, 1.0]);
        let white = Color::from_srgba([1.0, 1.0, 1.0, 1.0]);
        let mut renderer = NativeSkiaRenderer::new();
        let background = Rect::new(0.0, 0.0, 600.0, 300.0);
        let mut absolute = Scene::default();
        absolute.fill_rounded_rect(background, 0.0, white);
        absolute.fill_rounded_rect(
            Rect::new(
                f64::from(12.514286041259766_f32),
                f64::from(185.89764404296875_f32),
                f64::from(137.88475036621094_f32),
                f64::from(265.89764404296875_f32),
            ),
            0.0,
            pink,
        );
        let direct = renderer.render(&absolute, 600, 300, 1.0).unwrap();
        assert_eq!(corner(&direct), (247, 240, 242, 255));
        let delta_x: f64 = 2.5142863950378551;
        let delta_y: f64 = -4.102362613499764;
        let width: f64 = 125.37046939535773;
        let mut local = Scene::default();
        local.fill_rounded_rect(background, 0.0, white);
        local.push_transform(Affine::translate((10.0, 190.0)));
        local.fill_rounded_rect(
            Rect::new(
                f64::from(delta_x as f32),
                f64::from(delta_y as f32),
                f64::from((delta_x + width) as f32),
                f64::from((delta_y + 80.0) as f32),
            ),
            0.0,
            pink,
        );
        local.pop_transform();
        let layered = renderer.render(&local, 600, 300, 1.0).unwrap();
        assert_eq!(corner(&layered), (247, 240, 241, 255));
    }
}
