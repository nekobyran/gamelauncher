mod bands;
#[cfg(test)]
mod bench;
mod clip_damage;
mod images;
mod native_target;
mod pixel;
pub use pixel::{
    straight_rgba_to_premultiplied_opaque_rgba, straight_rgba_to_premultiplied_opaque_rgba_uninit,
};
#[cfg(feature = "vello-reference")]
mod reference;

use crate::{
    backdrop::{blur_pixmap, device_sigma, tint_pixmap},
    scene::{Color, Command, Image, PlatformLeading, Scene},
    text::{TextDirection, TextEngine, TextMetrics, TextStyle},
};
use kurbo::{Affine, BezPath, Cap, Join, PathEl, Point, Rect, Shape, Stroke};
use parley::{FontData, Layout, PositionedLayoutItem};
use std::{
    fs::File,
    io::{BufWriter, Write},
    path::Path,
    sync::Arc,
    time::Instant,
};
use vello_common::{
    filter_effects::{EdgeMode, Filter, FilterPrimitive},
    paint::{Image as VelloImage, ImageSource, PaintType},
    peniko::{ColorStop, ColorStops, Gradient, ImageQuality, ImageSampler, LinearGradientPosition},
    pixmap::PixmapMut,
};
use vello_cpu::{Glyph, Pixmap, RenderContext, RenderSettings, Resources, TargetInit};

// Interactive windows spend most frames in replay, strip generation and
// fine rasterization. Four workers cut those phases without the startup and
// synchronization cost of Vello's default eight-worker pool; full-window
// card reflow still benefits over three while narrow dirty bands stay cheap.
#[cfg(not(target_arch = "wasm32"))]
const MAX_RENDER_WORKERS: u16 = 4;

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("image dimensions must be nonzero and at most 65535 pixels")]
    InvalidDimensions,
    #[error("scale must be finite and positive")]
    InvalidScale,
    #[error("RGBA image data does not match its dimensions")]
    InvalidImage,
    #[error("display list has unbalanced or incorrectly nested scopes")]
    UnbalancedScope,
    #[error("backdrop sigma must be finite and nonnegative")]
    InvalidBackdropSigma,
    #[error("font data contains no usable fonts")]
    InvalidFont,
    #[error("invalid text size")]
    InvalidTextSize,
    #[error("glyph rendering failed: {0}")]
    Glyph(String),
    #[error("GPU error: {0}")]
    Gpu(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Png(#[from] png::EncodingError),
}

/// Width and height are physical pixels; rgba is straight-alpha sRGB.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PixelBuffer {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Owner-tagged retained-memory accounting for one [`CpuRenderer`].
///
/// The text fields cover the shaped-label paint cache owned by its
/// `TextEngine`. The raster fields describe the reusable render context and
/// previous-scene command buffer owned by its `CpuCache`; raster scratch
/// allocated inside `vello_cpu` is bounded by this lifetime and released with
/// `release_idle_resources`, while `raster_extent_bytes` is the nominal RGBA8
/// surface size for the retained extent. `raster_previous_buffer_bytes` counts
/// the inline `Command` vector capacity only, not payloads owned by paths or
/// strings inside commands. `layout_context_resets` counts completed resets of
/// the thread-local Parley scratch shared by renderers on this thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuCacheStats {
    pub text_label_entries: usize,
    pub text_label_text_bytes: usize,
    pub text_label_store_bytes: usize,
    pub font_source_prunes: u64,
    pub layout_context_resets: u64,
    pub raster_cache_active: bool,
    pub raster_width: u16,
    pub raster_height: u16,
    pub raster_extent_bytes: usize,
    pub raster_previous_commands: usize,
    pub raster_previous_buffer_bytes: usize,
}

/// Convert straight RGBA to premultiplied BGRA for an alpha-composited window.
/// Keep this pass in the optimized raster crate, including for size-tuned hosts.
pub fn rgba_to_premultiplied_bgra(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let [r, g, b, a] = *pixel;
        // Round c*a/255 to nearest. The largest intermediate fits in 16 bits.
        let scale = |c: u8| {
            let v = u16::from(c) * u16::from(a) + 128;
            ((v + (v >> 8)) >> 8) as u8
        };
        *pixel = [scale(b), scale(g), scale(r), a];
    }
}

impl PixelBuffer {
    /// Drop retained pixel storage and reset the reported size.
    pub fn release(&mut self) {
        self.width = 0;
        self.height = 0;
        self.rgba = Vec::new();
    }

    pub fn write_png(&self, path: impl AsRef<Path>) -> Result<(), RenderError> {
        let mut file = BufWriter::new(File::create(path)?);
        self.write_png_to(&mut file)?;
        file.flush()?;
        Ok(())
    }

    pub fn encode_png(&self) -> Result<Vec<u8>, RenderError> {
        let mut output = Vec::new();
        self.write_png_to(&mut output)?;
        Ok(output)
    }

    fn write_png_to(&self, output: impl Write) -> Result<(), RenderError> {
        let mut encoder = png::Encoder::new(output, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&self.rgba)?;
        writer.finish()?;
        Ok(())
    }
}

pub(crate) fn dimensions(width: u32, height: u32) -> Result<(u16, u16), RenderError> {
    if width == 0 || height == 0 {
        return Err(RenderError::InvalidDimensions);
    }
    Ok((
        width
            .try_into()
            .map_err(|_| RenderError::InvalidDimensions)?,
        height
            .try_into()
            .map_err(|_| RenderError::InvalidDimensions)?,
    ))
}
pub(crate) fn validate_scale(scale: f64) -> Result<(), RenderError> {
    if !scale.is_finite() || scale <= 0.0 {
        Err(RenderError::InvalidScale)
    } else {
        Ok(())
    }
}
pub(crate) fn validate_text_size(size: f32) -> Result<(), RenderError> {
    if !size.is_finite() || size <= 0.0 {
        Err(RenderError::InvalidTextSize)
    } else {
        Ok(())
    }
}

/// CPU renderer retaining its rendering and typography resources across frames.
pub struct CpuRenderer {
    text: TextEngine,
    images: images::ImageCache,
    cached: Option<CpuCache>,
    page_cache_enabled: bool,
}

impl Default for CpuRenderer {
    fn default() -> Self {
        Self {
            text: TextEngine::default(),
            images: images::ImageCache::default(),
            cached: None,
            page_cache_enabled: true,
        }
    }
}

struct CachedOpacityLayer {
    bounds: Rect,
    body: Vec<Command>,
    outer_clips: Vec<Command>,
    pixmap: Arc<Pixmap>,
}

const SHADOW_CACHE_ENTRY_BYTES: usize = 512 * 1024;
const SHADOW_CACHE_TOTAL_BYTES: usize = 2 * 1024 * 1024;
const SHADOW_CACHE_ENTRIES: usize = 12;

struct CachedShadow {
    path: BezPath,
    transform: Affine,
    sigma_bits: u32,
    color: Color,
    bounds: Rect,
    image: Image,
    bytes: usize,
}

struct CachedOverlay {
    pixmap: Arc<Pixmap>,
    opacity: f32,
}

struct CachedPaintPass {
    scene: Scene,
    label_start: usize,
    clear: bool,
}

enum CachedStep {
    Paint(CachedPaintPass),
    Overlay(CachedOverlay),
}

struct CachedScene {
    steps: Vec<CachedStep>,
    total_labels: usize,
}

struct LayerSpan {
    push_index: usize,
    pop_index: usize,
    bounds: Rect,
    label_start: usize,
    label_end: usize,
    outer_clips: Vec<Command>,
}

struct CpuCache {
    previous: Option<bands::Previous>,
    width: u16,
    height: u16,
    context: RenderContext,
    resources: Resources,
    cached_layers: Vec<CachedOpacityLayer>,
    cached_layer_scale: f64,
    cached_layer_windows_fonts: bool,
    page_cache_warm_deferred: bool,
    shadow_cache: Vec<CachedShadow>,
    shadow_cache_bytes: usize,
    shadow_scale: f64,
    shadow_cache_hits: u64,
    shadow_cache_misses: u64,
}

impl CpuCache {
    fn with_settings(width: u16, height: u16, settings: RenderSettings) -> Self {
        Self {
            previous: None,
            width,
            height,
            context: RenderContext::new_with(width, height, settings),
            resources: Resources::new(),
            cached_layers: Vec::new(),
            cached_layer_scale: 0.0,
            cached_layer_windows_fonts: false,
            page_cache_warm_deferred: false,
            shadow_cache: Vec::new(),
            shadow_cache_bytes: 0,
            shadow_scale: 0.0,
            shadow_cache_hits: 0,
            shadow_cache_misses: 0,
        }
    }

    fn clear_shadow_cache(&mut self) {
        self.shadow_cache.clear();
        self.shadow_cache_bytes = 0;
    }

    fn cached_shadow(
        &mut self,
        path: &BezPath,
        transform: Affine,
        sigma_bits: u32,
        color: Color,
        bounds: Rect,
    ) -> Option<Image> {
        let index = self.shadow_cache.iter().position(|entry| {
            entry.transform == transform
                && entry.sigma_bits == sigma_bits
                && entry.color == color
                && entry.bounds == bounds
                && entry.path == *path
        })?;
        let entry = self.shadow_cache.remove(index);
        let image = entry.image.clone();
        self.shadow_cache.push(entry);
        self.shadow_cache_hits += 1;
        Some(image)
    }

    fn remember_shadow(
        &mut self,
        path: &BezPath,
        transform: Affine,
        sigma_bits: u32,
        color: Color,
        bounds: Rect,
        image: Image,
        bytes: usize,
    ) {
        if bytes > SHADOW_CACHE_ENTRY_BYTES {
            return;
        }
        while !self.shadow_cache.is_empty()
            && (self.shadow_cache.len() >= SHADOW_CACHE_ENTRIES
                || self.shadow_cache_bytes + bytes > SHADOW_CACHE_TOTAL_BYTES)
        {
            let oldest = self.shadow_cache.remove(0);
            self.shadow_cache_bytes -= oldest.bytes;
        }
        self.shadow_cache_bytes += bytes;
        self.shadow_cache.push(CachedShadow {
            path: path.clone(),
            transform,
            sigma_bits,
            color,
            bounds,
            image,
            bytes,
        });
    }

    fn without_workers(width: u16, height: u16) -> Self {
        let mut settings = RenderSettings::default();
        settings.num_threads = 0;
        Self::with_settings(width, height, settings)
    }

    fn new(width: u16, height: u16) -> Self {
        let settings = RenderSettings::default();
        // Process-local benchmark override, capped at Vello's normal maximum.
        #[cfg(not(target_arch = "wasm32"))]
        let workers = std::env::var("RUSTUI_CPU_WORKERS")
            .ok()
            .and_then(|value| value.parse::<u16>().ok())
            .map(|workers| workers.min(8))
            .unwrap_or_else(|| settings.num_threads.min(MAX_RENDER_WORKERS));
        #[cfg(not(target_arch = "wasm32"))]
        let settings = RenderSettings {
            num_threads: workers,
            ..settings
        };
        Self::with_settings(width, height, settings)
    }

    fn capture_pixmap(&mut self) -> Pixmap {
        self.context.flush();
        let mut snapshot = Pixmap::new(self.width, self.height);
        self.context.render(&mut snapshot, &mut self.resources);
        snapshot
    }
}

fn scan_opacity_body(
    commands: &[Command],
    start: usize,
    label_start: usize,
) -> Option<(usize, usize, usize)> {
    let mut depth = 0_i32;
    let mut opacity_depth = 0_i32;
    let mut text_count = 0_usize;
    let mut label_count = label_start;
    let mut index = start + 1;
    while index < commands.len() {
        match &commands[index] {
            Command::PopOpacity => {
                if opacity_depth != 0 {
                    opacity_depth -= 1;
                } else {
                    if depth != 0 {
                        return None;
                    }
                    return (index - start > 8 && text_count >= 4).then_some((
                        index,
                        label_start,
                        label_count,
                    ));
                }
            }
            Command::PushOpacity(..) | Command::PushImageBlur(..) => opacity_depth += 1,
            Command::PushClip(..) | Command::PushClipPath(..) | Command::PushTransform(..) => {
                depth += 1
            }
            Command::PopClip | Command::PopTransform => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
            }
            Command::Fill(..) | Command::Stroke(..) | Command::Glyphs { .. } => {}
            Command::Text { value, .. } => {
                text_count += 1;
                if TextEngine::cacheable_label(label_count, value) {
                    label_count += 1;
                }
            }
            _ => return None,
        }
        index += 1;
    }
    None
}

fn cacheable_layer_spans(scene: &Scene) -> Vec<LayerSpan> {
    let commands = &scene.commands;
    let mut spans = Vec::new();
    let mut label_index = 0_usize;
    let mut transform_depth = 0_i32;
    let mut nested_layer_depth = 0_i32;
    let mut outer_clips: Vec<Command> = Vec::new();
    let mut index = 0_usize;
    while index < commands.len() {
        match &commands[index] {
            Command::Text { value, .. } => {
                if TextEngine::cacheable_label(label_index, value) {
                    label_index += 1;
                }
            }
            Command::PushTransform(..) => transform_depth += 1,
            Command::PopTransform => transform_depth -= 1,
            Command::PushClip(..) | Command::PushClipPath(..) => {
                outer_clips.push(commands[index].clone());
            }
            Command::PopClip => {
                outer_clips.pop();
            }
            Command::PushOpacity(_, Some(bounds))
                if transform_depth == 0 && nested_layer_depth == 0 =>
            {
                if let Some((pop_index, label_start, label_end)) =
                    scan_opacity_body(commands, index, label_index)
                {
                    spans.push(LayerSpan {
                        push_index: index,
                        pop_index,
                        bounds: *bounds,
                        label_start,
                        label_end,
                        outer_clips: outer_clips.clone(),
                    });
                    label_index = label_end;
                    index = pop_index + 1;
                    continue;
                }
                nested_layer_depth += 1;
            }
            Command::PushOpacity(..) | Command::PushImageBlur(..) => nested_layer_depth += 1,
            Command::PopOpacity => nested_layer_depth -= 1,
            _ => {}
        }
        index += 1;
    }
    spans
}

fn same_layer_command(old: &Command, new: &Command) -> bool {
    use Command::*;
    match (old, new) {
        (Fill(a, b), Fill(c, d)) => a == c && b == d,
        (Stroke(a, b, c, d), Stroke(e, f, g, h)) => a == e && b == f && c == g && d == h,
        (
            Text {
                origin: a,
                value: b,
                style: c,
                width: d,
                direction: e,
                color: f,
                platform_leading: g,
            },
            Text {
                origin: h,
                value: i,
                style: j,
                width: k,
                direction: l,
                color: m,
                platform_leading: n,
            },
        ) => a == h && b == i && c == j && d == k && e == l && f == m && g == n,
        (
            Glyphs {
                font: a,
                size: b,
                glyphs: c,
                color: d,
            },
            Glyphs {
                font: e,
                size: f,
                glyphs: g,
                color: h,
            },
        ) => a.data == e.data && b == f && c == g && d == h,
        (PushClip(a, b), PushClip(c, d)) => a == c && b == d,
        (PushClipPath(a, b), PushClipPath(c, d)) => a == c && b == d,
        (PopClip, PopClip) => true,
        (PushTransform(a), PushTransform(b)) => a == b,
        (PopTransform, PopTransform) => true,
        (PushOpacity(a, b), PushOpacity(c, d)) => a == c && b == d,
        (PushImageBlur(a, b), PushImageBlur(c, d)) => a == c && b == d,
        (PopOpacity, PopOpacity) => true,
        _ => false,
    }
}

fn same_layer_body(old: &[Command], new: &[Command]) -> bool {
    old.len() == new.len()
        && old
            .iter()
            .zip(new)
            .all(|(old, new)| same_layer_command(old, new))
}

fn same_outer_clips(old: &[Command], new: &[Command]) -> bool {
    old.len() == new.len()
        && old
            .iter()
            .zip(new)
            .all(|(old, new)| same_layer_command(old, new))
}

fn advance_cached_label_cursor(commands: &[Command], mut cursor: usize) -> usize {
    for command in commands {
        if let Command::Text { value, .. } = command
            && TextEngine::cacheable_label(cursor, value)
        {
            cursor += 1;
        }
    }
    cursor
}

fn reads_existing_target(command: &Command) -> bool {
    matches!(command, Command::BackdropBlur { .. })
}

fn build_cached_pass(
    commands: &[Command],
    active_clips: &mut Vec<Command>,
    label_start: usize,
    clear: bool,
    windows_ui_fonts: bool,
) -> CachedPaintPass {
    let mut pass_commands = Vec::with_capacity(active_clips.len() * 2 + commands.len());
    pass_commands.extend(active_clips.iter().cloned());
    pass_commands.extend(commands.iter().cloned());
    for command in commands {
        match command {
            Command::PushClip(..) | Command::PushClipPath(..) => {
                active_clips.push(command.clone());
            }
            Command::PopClip => {
                active_clips.pop();
            }
            _ => {}
        }
    }
    pass_commands.extend(std::iter::repeat_n(Command::PopClip, active_clips.len()));
    CachedPaintPass {
        scene: Scene {
            commands: pass_commands,
            windows_ui_fonts,
        },
        label_start,
        clear,
    }
}

impl CpuCache {
    fn prepare_cached_scene(
        &mut self,
        scene: &Scene,
        scale: f64,
        text: &mut TextEngine,
    ) -> Result<Option<CachedScene>, RenderError> {
        if self.cached_layer_scale != scale
            || self.cached_layer_windows_fonts != scene.windows_ui_fonts
        {
            self.cached_layers.clear();
            self.page_cache_warm_deferred = false;
            self.cached_layer_scale = scale;
            self.cached_layer_windows_fonts = scene.windows_ui_fonts;
        }
        let mut spans = cacheable_layer_spans(scene);
        if spans.is_empty() {
            self.cached_layers.clear();
            self.page_cache_warm_deferred = false;
            return Ok(None);
        }
        // Each cached opacity layer owns a full-window pixmap. Keep only the
        // largest visible layer so a page crossfade retains one outgoing
        // snapshot while the incoming page stays on the direct paint path.
        // This avoids allocating two full-screen snapshots during the first
        // animation frames.
        if spans.len() > 1 {
            let viewport = Rect::new(0.0, 0.0, f64::from(self.width), f64::from(self.height));
            let largest = spans
                .iter()
                .enumerate()
                .max_by(|(_, left), (_, right)| {
                    let area = |span: &LayerSpan| {
                        let visible = span.bounds.intersect(viewport);
                        visible.width().max(0.0) * visible.height().max(0.0)
                    };
                    area(left).total_cmp(&area(right))
                })
                .map(|(index, _)| index)
                .expect("non-empty layer spans have a largest layer");
            spans.swap_remove(largest);
        }
        let positions: Vec<_> = spans
            .iter()
            .map(|span| {
                (
                    span.push_index,
                    span.pop_index,
                    span.label_start,
                    span.label_end,
                )
            })
            .collect();
        let mut continuation_start = 0_usize;
        for span in &spans {
            if scene.commands[continuation_start..span.push_index]
                .iter()
                .any(reads_existing_target)
            {
                self.cached_layers.clear();
                self.page_cache_warm_deferred = false;
                return Ok(None);
            }
            continuation_start = span.pop_index + 1;
        }
        if scene.commands[continuation_start..]
            .iter()
            .any(reads_existing_target)
        {
            self.cached_layers.clear();
            self.page_cache_warm_deferred = false;
            return Ok(None);
        }
        let mut previous = std::mem::take(&mut self.cached_layers);
        let resume_warm = self.page_cache_warm_deferred;
        self.page_cache_warm_deferred = false;
        let defer_build = previous.is_empty() && !resume_warm;
        let mut kept = Vec::with_capacity(spans.len());
        let mut overlays = Vec::with_capacity(spans.len());
        let mut hits = 0_usize;
        let mut rebuilt = 0_usize;
        let mut built_this_frame = false;
        let mut complete = true;
        for span in spans {
            let body = &scene.commands[span.push_index + 1..span.pop_index];
            let opacity = match &scene.commands[span.push_index] {
                Command::PushOpacity(opacity, _) => *opacity,
                _ => unreachable!("cached layer starts with an opacity scope"),
            };
            let existing = previous.iter().position(|entry| {
                entry.bounds == span.bounds
                    && same_outer_clips(&entry.outer_clips, &span.outer_clips)
                    && same_layer_body(&entry.body, body)
            });
            let entry = if let Some(index) = existing {
                hits += 1;
                Some(previous.remove(index))
            } else {
                rebuilt += 1;
                if built_this_frame || defer_build {
                    complete = false;
                    None
                } else {
                    built_this_frame = true;
                    // A single retained layer cannot reuse a mismatched old
                    // snapshot. Release it before allocating the replacement
                    // so old and new full-window pixmaps never coexist.
                    previous.clear();
                    let mut snapshot_commands =
                        Vec::with_capacity(body.len() + span.outer_clips.len() * 2);
                    snapshot_commands.extend(span.outer_clips.iter().cloned());
                    snapshot_commands.extend(body.iter().cloned());
                    snapshot_commands.extend(std::iter::repeat_n(
                        Command::PopClip,
                        span.outer_clips.len(),
                    ));
                    let snapshot_scene = Scene {
                        commands: snapshot_commands,
                        windows_ui_fonts: scene.windows_ui_fonts,
                    };
                    replay_scene(self, text, &snapshot_scene, scale, span.label_start, false)?;
                    let pixmap = Arc::new(self.capture_pixmap());
                    Some(CachedOpacityLayer {
                        bounds: span.bounds,
                        body: body.to_vec(),
                        outer_clips: span.outer_clips.clone(),
                        pixmap,
                    })
                }
            };
            if let Some(entry) = entry {
                overlays.push(CachedOverlay {
                    pixmap: entry.pixmap.clone(),
                    opacity,
                });
                kept.push(entry);
            }
        }
        self.cached_layers = kept;
        if bands::retain_trace_enabled() {
            eprintln!("rustui page cache resolve hits={hits} rebuilt={rebuilt}");
        }
        // The first fade frame renders directly and defers warming. Later
        // frames retain the largest visible layer and paint remaining
        // opacity scopes directly. Building this snapshot in the first frame
        // pushed the fade past 8 ms.
        if defer_build {
            self.page_cache_warm_deferred = true;
            return Ok(None);
        }
        if !complete {
            return Ok(None);
        }
        let mut steps = Vec::with_capacity(positions.len() * 2 + 2);
        let mut active_clips: Vec<Command> = Vec::new();
        let mut segment_start = 0_usize;
        let mut label_cursor = 0_usize;
        let mut first_pass = true;
        for ((push, pop, span_label_start, span_label_end), overlay) in
            positions.into_iter().zip(overlays)
        {
            let gap = &scene.commands[segment_start..push];
            if first_pass || !gap.is_empty() {
                steps.push(CachedStep::Paint(build_cached_pass(
                    gap,
                    &mut active_clips,
                    label_cursor,
                    first_pass,
                    scene.windows_ui_fonts,
                )));
            }
            first_pass = false;
            label_cursor = advance_cached_label_cursor(gap, label_cursor);
            debug_assert_eq!(label_cursor, span_label_start);
            steps.push(CachedStep::Overlay(overlay));
            label_cursor = span_label_end;
            segment_start = pop + 1;
        }
        let tail = &scene.commands[segment_start..];
        if !tail.is_empty() {
            steps.push(CachedStep::Paint(build_cached_pass(
                tail,
                &mut active_clips,
                label_cursor,
                false,
                scene.windows_ui_fonts,
            )));
            label_cursor = advance_cached_label_cursor(tail, label_cursor);
        }
        Ok(Some(CachedScene {
            steps,
            total_labels: label_cursor,
        }))
    }
}

impl CpuRenderer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Snapshot retained cache owners and their accounted bytes.
    pub fn cache_stats(&self) -> CpuCacheStats {
        let text = self.text.cache_stats();
        let (
            raster_cache_active,
            raster_width,
            raster_height,
            raster_extent_bytes,
            raster_previous_commands,
            raster_previous_buffer_bytes,
        ) = match &self.cached {
            Some(cache) => {
                let (commands, buffer_bytes) = cache.previous.as_ref().map_or((0, 0), |previous| {
                    (
                        previous.scene.commands.len(),
                        previous.scene.commands.capacity() * std::mem::size_of::<Command>(),
                    )
                });
                (
                    true,
                    cache.width,
                    cache.height,
                    usize::from(cache.width) * usize::from(cache.height) * 4,
                    commands,
                    buffer_bytes,
                )
            }
            None => (false, 0, 0, 0, 0, 0),
        };
        CpuCacheStats {
            text_label_entries: text.label_entries,
            text_label_text_bytes: text.label_text_bytes,
            text_label_store_bytes: text.label_store_bytes,
            font_source_prunes: text.font_source_prunes,
            layout_context_resets: text.layout_context_resets,
            raster_cache_active,
            raster_width,
            raster_height,
            raster_extent_bytes,
            raster_previous_commands,
            raster_previous_buffer_bytes,
        }
    }

    /// Use the same families for layout that Scene::with_windows_ui_fonts paints.
    pub fn with_windows_ui_fonts(mut self) -> Self {
        self.text.windows_ui_fonts = true;
        self
    }

    pub fn register_font(&mut self, bytes: Vec<u8>) -> Result<(), RenderError> {
        if let Some(cache) = &mut self.cached {
            cache.previous = None;
        }
        self.text.register_font(bytes)
    }

    pub fn measure_text(&mut self, text: &str, size: f32) -> TextMetrics {
        self.text.measure(text, size, None)
    }

    /// Keep neutral whitespace at a truncation boundary in its original run
    /// when that run reads in the opposite direction to the paragraph.
    pub fn ellipsis_direction_mark(
        &mut self,
        prefix: &str,
        style: TextStyle,
        direction: TextDirection,
    ) -> Option<char> {
        let content = prefix.trim_end();
        if content.is_empty() || content.len() == prefix.len() {
            return None;
        }
        let layout = self.text.shape(content, style, None, direction);
        for line in layout.lines() {
            for run in line.runs() {
                if run.text_range().end == content.len() && run.is_rtl() != layout.is_rtl() {
                    return Some(if run.is_rtl() { '\u{200f}' } else { '\u{200e}' });
                }
            }
        }
        None
    }

    pub fn measure_styled_text(&mut self, text: &str, style: TextStyle) -> TextMetrics {
        self.text.measure_styled(text, style, None)
    }

    /// Unrounded alphabetic baseline of the actual glyph runs. Paragraph
    /// struts can otherwise hide differences between the input and its hint.
    pub fn measure_even_baseline(&mut self, text: &str, style: TextStyle) -> f32 {
        let layout = self.text.shape(text, style, None, TextDirection::Auto);
        layout
            .lines()
            .next()
            .map_or(0.0, |line| platform_baseline(&line, PlatformLeading::Even))
    }

    /// Measure the same rounded lines that draw_platform_runs paints. Fallback
    /// faces share a baseline, but may contribute opposite edges of the line.
    pub fn measure_even_paragraph(
        &mut self,
        text: &str,
        style: TextStyle,
        width: Option<f32>,
        direction: TextDirection,
    ) -> (TextMetrics, usize) {
        let layout = self.text.shape(text, style, width, direction);
        let mut metrics = TextMetrics {
            width: layout.width(),
            height: 0.0,
            baseline: 0.0,
        };
        let mut count = 0;
        for line in layout.lines() {
            let height = line.metrics().line_height;
            let (above, below) = line
                .runs()
                .map(|run| {
                    let face = run.font_metrics();
                    let advance = style.line_height.map_or(height, |h| h * run.font_size());
                    let top = (advance + face.ascent - face.descent) * 0.5;
                    (top, advance - top)
                })
                .reduce(|(a, b), (c, d)| (a.max(c), b.max(d)))
                .unwrap_or_else(|| {
                    let top = line.metrics().baseline - line.metrics().block_min_coord;
                    (top, height - top)
                });
            if count == 0 {
                metrics.baseline = above;
            }
            metrics.height += if cfg!(target_os = "android") {
                (above + below).round()
            } else {
                height.round()
            };
            count += 1;
        }
        (metrics, count)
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

    /// Measure with the same style and wrapping width used by `Scene::styled_paragraph`.
    pub fn measure_styled_paragraph(
        &mut self,
        text: &str,
        style: TextStyle,
        width: f32,
    ) -> TextMetrics {
        self.text.measure_styled(text, style, Some(width))
    }

    /// Shape a selectable paragraph with the same fonts and style as painting.
    pub fn layout_selectable_paragraph(
        &mut self,
        text: &str,
        style: TextStyle,
        width: f32,
    ) -> crate::ParagraphLayout {
        crate::ParagraphLayout {
            layout: self.text.selectable(text, style, width),
            text_len: text.len(),
        }
    }

    /// Measure the intrinsic paragraph box within its parent's width and sum
    /// the individually rounded line heights. The baseline remains the shaped baseline.
    pub fn measure_parent_width_paragraph(
        &mut self,
        text: &str,
        style: TextStyle,
        max_width: f32,
        direction: TextDirection,
    ) -> TextMetrics {
        self.text
            .measure_parent_width_paragraph(text, style, max_width.max(0.0), direction)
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
        let mut output = PixelBuffer {
            width: 0,
            height: 0,
            rgba: Vec::new(),
        };
        self.render_into(&mut output, scene, width, height, scale)?;
        Ok(output)
    }

    /// Reference capture keeps the device scale for physical shadows while
    /// rasterizing at an independent export scale. The normal interactive
    /// renderer retains its byte pipeline and page cache.
    #[cfg(feature = "vello-reference")]
    pub fn render_view_at_scale(
        &mut self,
        scene: &Scene,
        width: u32,
        height: u32,
        export_scale: f64,
        device_scale: f64,
    ) -> Result<PixelBuffer, RenderError> {
        let (w, h) = dimensions(width, height)?;
        validate_scale(export_scale)?;
        validate_scale(device_scale)?;
        let mut capture = reference::Capture::new(
            &mut self.text,
            w,
            h,
            export_scale,
            device_scale,
            scene.windows_ui_fonts,
        );
        let mut rgba = capture.render(&scene.commands)?;
        // The reference surface reads premultiplied bytes through a
        // floating-point unpremultiply, then rounds to straight RGBA8.
        for pixel in rgba.chunks_exact_mut(4) {
            if (1..255).contains(&pixel[3]) {
                let inverse = (f32::from(pixel[3]) * (1. / 255.)).recip();
                for channel in &mut pixel[..3] {
                    *channel = (f32::from(*channel) * (1. / 255.) * inverse * 255.)
                        .round_ties_even() as u8;
                }
            }
        }
        Ok(PixelBuffer {
            width,
            height,
            rgba,
        })
    }

    /// Render into a reusable straight-alpha RGBA8 buffer.
    ///
    /// The renderer writes directly into `output.rgba`, reusing its allocation
    /// while the required size fits in its capacity. Frame bytes are the same as
    /// [`Self::render`].
    pub fn render_into(
        &mut self,
        output: &mut PixelBuffer,
        scene: &Scene,
        width: u32,
        height: u32,
        scale: f64,
    ) -> Result<(), RenderError> {
        self.rasterize_into(&mut output.rgba, scene, width, height, scale)?;
        vello_common::pixmap::unpremultiply_rgba8(&mut output.rgba);
        output.width = width;
        output.height = height;
        Ok(())
    }

    /// Native transparent surfaces consume premultiplied BGRA8. Vello already
    /// premultiplies while drawing, so do not divide and multiply again.
    pub fn render_premultiplied_bgra_into(
        &mut self,
        output: &mut Vec<u8>,
        scene: &Scene,
        width: u32,
        height: u32,
        scale: f64,
    ) -> Result<(), RenderError> {
        self.rasterize_into(output, scene, width, height, scale)?;
        swap_rgba_to_bgra(output);
        Ok(())
    }

    /// Draw into a retained premultiplied BGRA surface and return the rows
    /// rasterized this frame. The caller must keep `output` unchanged between
    /// calls with the same renderer and dimensions. Any previous-frame
    /// mismatch falls back to a full raster.
    pub fn render_premultiplied_bgra_retained(
        &mut self,
        output: &mut Vec<u8>,
        scene: Scene,
        width: u32,
        height: u32,
        scale: f64,
    ) -> Result<std::ops::Range<u16>, RenderError> {
        let (w, h) = dimensions(width, height)?;
        validate_scale(scale)?;
        let len = usize::from(w) * usize::from(h) * 4;
        let retained_output = output.len() == len;
        if !retained_output {
            output.resize(len, 0);
        }
        let previous = retained_output
            .then(|| {
                self.cached
                    .as_mut()
                    .filter(|cache| cache.width == w && cache.height == h)
                    .and_then(|cache| cache.previous.take())
            })
            .flatten();
        let rows = previous
            .as_ref()
            .and_then(|previous| previous.changed_rows(&scene, scale, h, &mut self.text))
            .unwrap_or(0..h);
        if rows.is_empty() {
            if let Some(cache) = &mut self.cached {
                cache.previous = previous;
            }
            return Ok(rows);
        }
        let index = |row: u16| usize::from(row) * usize::from(w) * 4;
        let band = &mut output[index(rows.start)..index(rows.end)];
        self.rasterize_surface(band, &scene, w, h, scale, rows.clone())?;
        swap_rgba_to_bgra(band);
        if let Some(cache) = &mut self.cached
            && retained_scene(&scene)
        {
            cache.previous = Some(bands::Previous { scene, scale });
        }
        Ok(rows)
    }

    /// Rasterize directly into an opaque softbuffer surface (0x00RRGGBB).
    /// Vello overwrites the full target, including uncovered transparent pixels.
    pub fn render_rgb_surface(
        &mut self,
        pixels: &mut [u32],
        scene: &Scene,
        width: u32,
        height: u32,
        scale: f64,
    ) -> Result<(), RenderError> {
        let (w, h) = dimensions(width, height)?;
        validate_scale(scale)?;
        if pixels.len() != usize::from(w) * usize::from(h) {
            return Err(RenderError::InvalidImage);
        }
        self.rasterize_surface(bytemuck::cast_slice_mut(pixels), scene, w, h, scale, 0..h)?;
        Self::convert_rgb(pixels);
        Ok(())
    }

    /// Draw into a retained opaque surface. Supply age one only if these pixels
    /// contain this window's immediately preceding frame. Returns rows repainted.
    pub fn render_retained_rgb_surface(
        &mut self,
        pixels: &mut [u32],
        scene: Scene,
        width: u32,
        height: u32,
        scale: f64,
        age: u8,
    ) -> Result<std::ops::Range<u16>, RenderError> {
        let (w, h) = dimensions(width, height)?;
        validate_scale(scale)?;
        if pixels.len() != usize::from(w) * usize::from(h) {
            return Err(RenderError::InvalidImage);
        }
        let rows = self
            .cached
            .as_mut()
            .filter(|cache| age == 1 && cache.width == w && cache.height == h)
            .and_then(|cache| cache.previous.take())
            .and_then(|previous| previous.changed_rows(&scene, scale, h, &mut self.text))
            .unwrap_or(0..h);
        if !rows.is_empty() {
            let index = |row: u16| usize::from(row) * usize::from(w);
            let band = &mut pixels[index(rows.start)..index(rows.end)];
            self.rasterize_surface(
                bytemuck::cast_slice_mut(band),
                &scene,
                w,
                h,
                scale,
                rows.clone(),
            )?;
            Self::convert_rgb(band);
        }
        // Bound retained command storage and never pin image/shader resources.
        if let Some(cache) = &mut self.cached {
            if retained_scene(&scene) {
                cache.previous = Some(bands::Previous { scene, scale });
            }
        }
        Ok(rows)
    }

    /// Draw straight-alpha RGBA into a reusable browser canvas buffer.
    /// Only the returned rows are refreshed when the previous frame is still
    /// resident in `output` and the scene can be retained.
    pub fn render_retained_rgba_surface(
        &mut self,
        output: &mut Vec<u8>,
        scene: Scene,
        width: u32,
        height: u32,
        scale: f64,
        retained: bool,
    ) -> Result<std::ops::Range<u16>, RenderError> {
        let (w, h) = dimensions(width, height)?;
        validate_scale(scale)?;
        let len = (usize::from(w) * usize::from(h))
            .checked_mul(4)
            .ok_or(RenderError::InvalidDimensions)?;
        let same_size = output.len() == len;
        if !same_size {
            output.resize(len, 0);
        }
        let rows = if retained && same_size {
            self.cached
                .as_mut()
                .filter(|cache| cache.width == w && cache.height == h)
                .and_then(|cache| cache.previous.take())
                .and_then(|previous| previous.changed_rows(&scene, scale, h, &mut self.text))
                .unwrap_or(0..h)
        } else {
            0..h
        };
        if !rows.is_empty() {
            let index = |row: u16| usize::from(row) * usize::from(w) * 4;
            let band = &mut output[index(rows.start)..index(rows.end)];
            self.rasterize_surface(band, &scene, w, h, scale, rows.clone())?;
            vello_common::pixmap::unpremultiply_rgba8(band);
        }
        if let Some(cache) = &mut self.cached
            && retained_scene(&scene)
        {
            cache.previous = Some(bands::Previous { scene, scale });
        }
        Ok(rows)
    }

    fn convert_rgb(pixels: &mut [u32]) {
        // Keep the previous straight-alpha rounding for translucent edges.
        // Opaque spans need only a channel shuffle and a cleared high byte.
        for span in pixels.chunks_mut(128) {
            if span.iter().all(|p| p.to_ne_bytes()[3] == 255) {
                for pixel in span {
                    let [r, g, b, _] = pixel.to_ne_bytes();
                    *pixel = u32::from_be_bytes([0, r, g, b]);
                }
            } else {
                vello_common::pixmap::unpremultiply_rgba8(bytemuck::cast_slice_mut(span));
                for pixel in span {
                    let [r, g, b, alpha] = pixel.to_ne_bytes();
                    let blend = |c| u32::from(c) * u32::from(alpha) / 255;
                    *pixel = (blend(r) << 16) | (blend(g) << 8) | blend(b);
                }
            }
        }
    }

    fn rasterize_into(
        &mut self,
        output: &mut Vec<u8>,
        scene: &Scene,
        width: u32,
        height: u32,
        scale: f64,
    ) -> Result<(), RenderError> {
        let (w, h) = dimensions(width, height)?;
        validate_scale(scale)?;
        let len = (usize::from(w) * usize::from(h))
            .checked_mul(4)
            .ok_or(RenderError::InvalidDimensions)?;
        output.resize(len, 0);
        self.rasterize_surface(output, scene, w, h, scale, 0..h)
    }

    fn rasterize_surface(
        &mut self,
        output: &mut [u8],
        scene: &Scene,
        w: u16,
        h: u16,
        scale: f64,
        rows: std::ops::Range<u16>,
    ) -> Result<(), RenderError> {
        if self
            .cached
            .as_ref()
            .is_none_or(|cache| cache.width != w || cache.height != h)
        {
            self.cached = Some(CpuCache::new(w, h));
        }
        let cache = self
            .cached
            .as_mut()
            .expect("CPU cache has just been initialized");
        cache.previous = None;
        if cache.shadow_scale != scale {
            cache.clear_shadow_cache();
            cache.shadow_scale = scale;
        }
        let profile = bands::retain_trace_enabled();
        let started = profile.then(Instant::now);
        // Cached overlay passes use dense row offsets. A strided surface
        // replays its scene directly, without copying it to a compact buffer.
        let packed_len = usize::from(w) * usize::from(rows.end - rows.start) * 4;
        let cached_scene = if self.page_cache_enabled && output.len() == packed_len {
            cache.prepare_cached_scene(scene, scale, &mut self.text)?
        } else {
            cache.cached_layers.clear();
            None
        };
        let cached_layers = cached_scene.is_some();
        let staged_commands = cached_scene.as_ref().map_or(0, |cached| {
            cached
                .steps
                .iter()
                .map(|step| match step {
                    CachedStep::Paint(pass) => pass.scene.commands.len(),
                    CachedStep::Overlay(_) => 1,
                })
                .sum()
        });
        if profile && cached_layers {
            eprintln!(
                "rustui page cache layers={} commands_before={} commands_after={}",
                cache.cached_layers.len(),
                scene.commands.len(),
                staged_commands,
            );
        }
        if let Some(cached) = cached_scene.as_ref() {
            for step in &cached.steps {
                match step {
                    CachedStep::Paint(pass) => {
                        replay_scene(
                            cache,
                            &mut self.text,
                            &pass.scene,
                            scale,
                            pass.label_start,
                            false,
                        )?;
                        cache.capture_into(output, rows.clone(), !pass.clear)?;
                    }
                    CachedStep::Overlay(overlay) => composite_cached_opacity_layer(
                        output,
                        w,
                        rows.start,
                        &overlay.pixmap,
                        overlay.opacity,
                    ),
                }
            }
            self.text.finish_paint(cached.total_labels);
        } else {
            replay_scene(cache, &mut self.text, scene, scale, 0, true)?;
            cache.capture_into(output, rows.clone(), false)?;
        }
        let replayed = profile.then(Instant::now);
        if cached_layers && page_cache_verify_enabled() {
            let mut reference = vec![0_u8; output.len()];
            replay_scene(cache, &mut self.text, scene, scale, 0, true)?;
            cache.capture_into(&mut reference, rows.clone(), false)?;
            let diff = output
                .iter()
                .zip(&reference)
                .filter(|(left, right)| left != right)
                .count();
            let max = output
                .iter()
                .zip(&reference)
                .map(|(left, right)| left.abs_diff(*right))
                .max()
                .unwrap_or(0);
            eprintln!(
                "rustui page cache verify old_commands={} new_commands={} diff_bytes={} max_diff={} rows={}..{}",
                scene.commands.len(),
                staged_commands,
                diff,
                max,
                rows.start,
                rows.end,
            );
        }
        if let (Some(started), Some(replayed)) = (started, replayed) {
            let finished = Instant::now();
            eprintln!(
                "rustui raster detail replay_us={} capture_us={} commands={}",
                replayed.saturating_duration_since(started).as_micros(),
                finished.saturating_duration_since(replayed).as_micros(),
                scene.commands.len(),
            );
        }
        Ok(())
    }

    /// Release raster scratch, cached glyph preparation data and any worker pool.
    ///
    /// Call after a window has been idle with no pending redraw for a short
    /// grace period, or immediately when it is minimized, occluded or suspended.
    /// Registered fonts remain available; the next render rebuilds lazily.
    pub fn release_idle_resources(&mut self) {
        self.cached = None;
        self.images = images::ImageCache::default();
        self.text.release_paint_cache();
    }
}

fn replay_scene(
    cache: &mut CpuCache,
    text: &mut TextEngine,
    scene: &Scene,
    scale: f64,
    label_start: usize,
    finish_labels: bool,
) -> Result<(), RenderError> {
    cache.context.reset();
    let mut canvas = CpuCanvas { cache };
    replay_with_label(
        &mut canvas,
        text,
        scene,
        scale,
        scale,
        label_start,
        finish_labels,
    )
}

fn composite_cached_opacity_layer(
    target: &mut [u8],
    width: u16,
    first_row: u16,
    source: &Pixmap,
    opacity: f32,
) {
    let mask = opacity.clamp(0.0, 1.0).mul_add(255.0, 0.5) as u32;
    if mask == 0 {
        return;
    }
    let row_bytes = usize::from(width) * 4;
    let source_start = usize::from(first_row) * row_bytes;
    let source = source.data_as_u8_slice();
    let source = &source[source_start..source_start + target.len()];
    #[cfg(target_arch = "x86_64")]
    if target.len() >= 16 && is_x86_feature_detected!("avx2") {
        // SAFETY: both slices are valid for `target.len()` bytes, AVX2 was
        // detected above, and the kernel reads and writes only those bytes.
        unsafe {
            composite_opacity_lowp_avx2(
                source.as_ptr(),
                target.as_mut_ptr(),
                target.len(),
                mask as u16,
            );
        }
        return;
    }
    composite_opacity_lowp_scalar(source, target, mask);
}

fn composite_opacity_lowp_scalar(source: &[u8], target: &mut [u8], mask: u32) {
    for (destination, source) in target.chunks_exact_mut(4).zip(source.chunks_exact(4)) {
        let scale = |channel: u8| (u32::from(channel) * mask + 255) >> 8;
        let sr = scale(source[0]);
        let sg = scale(source[1]);
        let sb = scale(source[2]);
        let sa = scale(source[3]);
        let inverse = 255 - sa;
        let behind = |channel: u8| (u32::from(channel) * inverse + 255) >> 8;
        destination[0] = (behind(destination[0]) + sr) as u8;
        destination[1] = (behind(destination[1]) + sg) as u8;
        destination[2] = (behind(destination[2]) + sb) as u8;
        destination[3] = (behind(destination[3]) + sa) as u8;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn composite_opacity_lowp_avx2(source: *const u8, target: *mut u8, len: usize, mask: u16) {
    use std::arch::x86_64::{
        __m128i, _mm_loadu_si128, _mm_packus_epi16, _mm_storeu_si128, _mm256_add_epi16,
        _mm256_castsi256_si128, _mm256_cvtepu8_epi16, _mm256_extracti128_si256, _mm256_mullo_epi16,
        _mm256_set1_epi16, _mm256_shufflehi_epi16, _mm256_shufflelo_epi16, _mm256_srli_epi16,
        _mm256_sub_epi16,
    };
    let multiplier = _mm256_set1_epi16(mask as i16);
    let round = _mm256_set1_epi16(255);
    let mut offset = 0_usize;
    while offset + 16 <= len {
        // SAFETY: the loop condition bounds both 16-byte loads and stores.
        unsafe {
            let source8 = _mm_loadu_si128(source.add(offset).cast::<__m128i>());
            let scaled = _mm256_srli_epi16(
                _mm256_add_epi16(
                    _mm256_mullo_epi16(_mm256_cvtepu8_epi16(source8), multiplier),
                    round,
                ),
                8,
            );
            let alpha = _mm256_shufflehi_epi16::<0xFF>(_mm256_shufflelo_epi16::<0xFF>(scaled));
            let inverse = _mm256_sub_epi16(round, alpha);
            let target8 = _mm_loadu_si128(target.add(offset).cast::<__m128i>());
            let target16 = _mm256_cvtepu8_epi16(target8);
            let behind = _mm256_srli_epi16(
                _mm256_add_epi16(_mm256_mullo_epi16(target16, inverse), round),
                8,
            );
            let composed = _mm256_add_epi16(behind, scaled);
            let packed = _mm_packus_epi16(
                _mm256_castsi256_si128(composed),
                _mm256_extracti128_si256::<1>(composed),
            );
            _mm_storeu_si128(target.add(offset).cast::<__m128i>(), packed);
        }
        offset += 16;
    }
    if offset < len {
        let mask = u32::from(mask);
        // SAFETY: `offset..len` is the remaining whole pixels of both buffers.
        let tail = unsafe {
            (
                std::slice::from_raw_parts(source.add(offset), len - offset),
                std::slice::from_raw_parts_mut(target.add(offset), len - offset),
            )
        };
        composite_opacity_lowp_scalar(tail.0, tail.1, mask);
    }
}

fn retained_scene(scene: &Scene) -> bool {
    if scene.commands.len() > 4096 {
        if bands::retain_trace_enabled() {
            eprintln!(
                "rustui retained disabled reason=commands count={}",
                scene.commands.len()
            );
        }
        return false;
    }
    // Do not keep large external textures alive just to compare two frames.
    let mut budget = images::RETAIN_BYTES as u64;
    for command in &scene.commands {
        if let Command::Image(image, _) = command {
            let bytes = u64::from(image.width()) * u64::from(image.height()) * 4;
            let Some(left) = budget.checked_sub(bytes) else {
                return false;
            };
            budget = left;
        }
    }
    true
}

fn render_pixmap(
    cache: &mut CpuCache,
    text: &mut TextEngine,
    scene: &Scene,
    scale: f64,
) -> Result<Pixmap, RenderError> {
    replay_scene(cache, text, scene, scale, 0, true)?;
    Ok(cache.capture_pixmap())
}

fn page_cache_verify_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("RUSTUI_PAGE_CACHE_VERIFY").is_some())
}

pub(crate) struct BackdropDraw<'a> {
    pub bounds: Rect,
    pub sigma: f32,
    pub tint: Color,
    pub transform: Affine,
    pub scale: f64,
    scopes: &'a [Scope],
    scene: &'a Scene,
    end: usize,
}

impl BackdropDraw<'_> {
    fn opacity_prefix(&self) -> Option<Scene> {
        Scope::backdrop_prefix(self.scopes, self.scene, self.end)
    }

    #[cfg(feature = "gpu")]
    pub fn snapshot_scene(&self) -> Scene {
        self.opacity_prefix().unwrap_or_else(|| {
            let mut prefix = Scene {
                commands: self.scene.commands[..self.end].to_vec(),
                windows_ui_fonts: self.scene.windows_ui_fonts,
            };
            for scope in self.scopes.iter().rev() {
                scope.close(&mut prefix);
            }
            prefix
        })
    }
}

// Flutter's directional light uses (0,-1,1) and radius 800/600.
// Approximate Skia's ambient and spot falloffs with device-space Gaussians.
pub(crate) fn shadow_layers(
    transform: Affine,
    scale: f64,
    elevation: f32,
    color: Color,
) -> impl Iterator<Item = (Affine, f32, Color)> {
    let z = elevation * scale as f32;
    let ambient_radius = (z * 0.5).min(150.0) * 0.5 * (1.0 + z / 128.0);
    let spot = Affine::translate((0.0, f64::from(z))) * transform;
    let alpha = f32::from(color.to_rgba8()[3]);
    [
        (transform, ambient_radius, 0.039),
        (spot, z * (800.0 / 600.0), 0.25),
    ]
    .into_iter()
    .filter_map(move |(matrix, radius, opacity)| {
        let a = (alpha * opacity) as u8;
        (a > 0 && z > 0.0).then(|| {
            (
                matrix,
                radius * 0.57735 + 0.5,
                color.with_alpha(f32::from(a) / 255.0),
            )
        })
    })
}

pub(crate) fn shadow_bounds(
    path: &BezPath,
    transform: Affine,
    sigma: f32,
    size: (u16, u16),
) -> Rect {
    let margin = (3.0 * f64::from(sigma)).ceil();
    let viewport = Rect::new(0.0, 0.0, f64::from(size.0), f64::from(size.1));
    transform
        .transform_rect_bbox(path.bounding_box())
        .inflate(margin, margin)
        .intersect(viewport.inflate(margin, margin))
        .expand()
}

pub(crate) fn shadow_filter(sigma: f32) -> Filter {
    Filter::from_primitive(FilterPrimitive::gaussian_blur(sigma, EdgeMode::None))
}

pub(crate) trait Canvas {
    fn set_transform(&mut self, transform: Affine);
    fn set_paint(&mut self, paint: PaintType);
    fn fill_path(&mut self, path: &BezPath);
    fn stroke_path(&mut self, path: &BezPath, stroke: Stroke, antialias: bool);
    fn clip(&mut self, rect: &Rect);
    fn clip_path(&mut self, path: &BezPath, antialias: bool);
    fn unclip(&mut self);
    fn opacity(&mut self, value: f32);
    fn image_blur(&mut self, sigma: f32, opacity: f32);
    fn push_alpha_mask(&mut self, path: &BezPath);
    fn pop_layer(&mut self);
    fn shadow(&mut self, rect: &Rect, radius: f32, std_dev: f32);
    fn shadow_path(
        &mut self,
        path: &BezPath,
        transform: Affine,
        sigma: f32,
        color: Color,
    ) -> Result<(), RenderError>;
    fn backdrop_blur(
        &mut self,
        draw: BackdropDraw<'_>,
        text: &mut TextEngine,
    ) -> Result<(), RenderError>;
    fn image(&mut self, image: &Image, rect: Rect) -> Result<(), RenderError>;
    fn glyphs(
        &mut self,
        layout: &Layout<()>,
        origin: Point,
        leading: Option<PlatformLeading>,
    ) -> Result<(), RenderError>;
    fn positioned_glyphs(
        &mut self,
        font: &FontData,
        size: f32,
        glyphs: &[Glyph],
    ) -> Result<(), RenderError>;
}

#[derive(Clone, Copy)]
enum Scope {
    Clip(usize),
    Transform(usize),
    Opacity(usize),
}

impl Scope {
    fn close(self, scene: &mut Scene) {
        match self {
            Self::Clip(_) => scene.pop_clip(),
            Self::Transform(_) => scene.pop_transform(),
            Self::Opacity(_) => {}
        }
    }

    fn backdrop_prefix(scopes: &[Self], scene: &Scene, end: usize) -> Option<Scene> {
        let group = scopes
            .iter()
            .rposition(|scope| matches!(scope, Self::Opacity(_)))?;
        let Self::Opacity(start) = scopes[group] else {
            unreachable!()
        };
        let mut prefix = Scene {
            windows_ui_fonts: scene.windows_ui_fonts,
            ..Scene::default()
        };
        for scope in &scopes[..group] {
            if let Self::Clip(index) | Self::Transform(index) = *scope {
                prefix.commands.push(scene.commands[index].clone());
            }
        }
        prefix
            .commands
            .extend_from_slice(&scene.commands[start + 1..end]);
        for (index, scope) in scopes.iter().enumerate().rev() {
            if index == group {
                continue;
            }
            scope.close(&mut prefix);
        }
        Some(prefix)
    }
}

fn platform_baseline(line: &parley::Line<'_, ()>, leading: PlatformLeading) -> f32 {
    let metrics = line.metrics();
    let height = metrics.line_height;
    line.runs()
        .map(|run| {
            let font = run.font_metrics();
            let ascent = font.ascent + font.leading * 0.5;
            let intrinsic = font.ascent + font.descent + font.leading;
            match leading {
                PlatformLeading::Proportional if intrinsic > 0.0 => height * ascent / intrinsic,
                _ => ascent + (height - intrinsic) * 0.5,
            }
        })
        .reduce(f32::max)
        .unwrap_or(metrics.baseline - metrics.block_min_coord)
}

#[cfg(any(feature = "native-skia", feature = "vello-reference"))]
pub(crate) fn platform_half_spacing(
    layout: &Layout<()>,
    line: &parley::Line<'_, ()>,
    letter_spacing: f32,
    text: &str,
) -> f64 {
    let metrics = line.metrics();
    let free_space =
        metrics.inline_max_coord - metrics.inline_min_coord - metrics.indent - metrics.advance
            + metrics.hanging_advance;
    // SkParagraph takes half the letter spacing from the first non-cursive cluster.
    // Alignment to the right consumes that initial shift when space remains.
    if (!layout.is_rtl() || free_space <= 0.0)
        && letter_spacing.abs() > 1.0 / 4096.0
        && has_non_cursive_text(&text[line.text_range()])
    {
        f64::from(letter_spacing) * 0.5
    } else {
        0.0
    }
}

#[cfg(any(feature = "native-skia", feature = "vello-reference"))]
fn has_non_cursive_text(text: &str) -> bool {
    use icu_properties::{CodePointMapData, props::Script};
    if text.is_ascii() {
        return true;
    }
    let scripts = CodePointMapData::<Script>::new();
    text.chars().any(|c| {
        !matches!(
            scripts.get(c),
            Script::Common
                | Script::Inherited
                | Script::Unknown
                | Script::Arabic
                | Script::HanifiRohingya
                | Script::Mandaic
                | Script::Mongolian
                | Script::Nko
                | Script::PhagsPa
                | Script::Syriac
        )
    })
}

#[cfg(any(
    feature = "native-skia",
    all(feature = "vello-reference", target_os = "windows")
))]
pub(crate) fn draw_platform_runs<F>(
    layout: &Layout<()>,
    origin: Point,
    style: TextStyle,
    text: &str,
    leading: PlatformLeading,
    mut resolve: impl FnMut(parley::Run<'_, ()>) -> Result<(F, f32, f32), RenderError>,
    mut draw: impl FnMut(F, Vec<Glyph>) -> Result<(), RenderError>,
) -> Result<(), RenderError> {
    let mut line_top = origin.y as f32;
    for line in layout.lines() {
        let metrics = line.metrics();
        let half_spacing = platform_half_spacing(layout, &line, style.letter_spacing, text);
        let mut ascent = f32::INFINITY;
        let mut descent = f32::NEG_INFINITY;
        let mut runs = Vec::new();
        draw_line_glyph_runs(
            line,
            Point::new(origin.x + half_spacing, 0.0),
            |run, glyphs| {
                let size = run.font_size();
                let (face, mut run_ascent, mut run_descent) = resolve(run)?;
                if let Some(height) = style
                    .line_height
                    .filter(|height| height.abs() > 1.0 / 4096.0)
                {
                    let intrinsic = run_descent - run_ascent;
                    match leading {
                        PlatformLeading::Even => {
                            let extra = (height * size - intrinsic) / 2.0;
                            run_ascent -= extra;
                            run_descent += extra;
                        }
                        PlatformLeading::Proportional if intrinsic > 0.0 => {
                            // SkParagraph Run::calculateMetrics scales ascent and descent together.
                            // https://github.com/google/skia/blob/c9c3c5a91e9d74181a2ca34de81d78fef9b4d2b6/modules/skparagraph/src/Run.cpp#L64-L84
                            let scale = height * size / intrinsic;
                            run_ascent *= scale;
                            run_descent *= scale;
                        }
                        PlatformLeading::Proportional => {}
                    }
                }
                ascent = ascent.min(run_ascent);
                descent = descent.max(run_descent);
                runs.push((face, glyphs));
                Ok(())
            },
        )?;
        if runs.is_empty() {
            line_top += metrics.line_height.round();
            continue;
        }
        // SkParagraph rounds the baseline within each line and rounds the line advance.
        let delta = line_top + (-ascent + 0.5).floor() - metrics.baseline;
        for (face, mut glyphs) in runs {
            for glyph in &mut glyphs {
                glyph.y += delta;
            }
            draw(face, glyphs)?;
        }
        line_top += (descent - ascent).round();
    }
    Ok(())
}

pub(crate) fn draw_glyphs(
    layout: &Layout<()>,
    origin: Point,
    leading: Option<PlatformLeading>,
    mut render: impl FnMut(&FontData, f32, &[i16], Vec<Glyph>) -> Result<(), RenderError>,
) -> Result<(), RenderError> {
    let mut draw = |run: parley::Run<'_, ()>, glyphs| {
        render(
            run.font(),
            run.font_size(),
            bytemuck::cast_slice(run.normalized_coords()),
            glyphs,
        )
    };
    let Some(leading) = leading else {
        return draw_glyph_runs(layout, origin, draw);
    };

    // SkParagraph rounds each baseline and line advance in logical units.
    // Use Parley's shaped content extents so fallback fonts share a baseline.
    let mut top = origin.y;
    for line in layout.lines() {
        let m = line.metrics();
        let baseline = platform_baseline(&line, leading);
        let y = top + f64::from(baseline.round() - m.baseline);
        draw_line_glyph_runs(line, Point::new(origin.x, y), &mut draw)?;
        top += f64::from(m.line_height.round());
    }
    Ok(())
}

pub(crate) fn draw_glyph_runs(
    layout: &Layout<()>,
    origin: Point,
    mut render: impl FnMut(parley::Run<'_, ()>, Vec<Glyph>) -> Result<(), RenderError>,
) -> Result<(), RenderError> {
    for line in layout.lines() {
        draw_line_glyph_runs(line, origin, &mut render)?;
    }
    Ok(())
}

pub(crate) fn draw_line_glyph_runs(
    line: parley::Line<'_, ()>,
    origin: Point,
    mut render: impl FnMut(parley::Run<'_, ()>, Vec<Glyph>) -> Result<(), RenderError>,
) -> Result<(), RenderError> {
    for item in line.items() {
        if let PositionedLayoutItem::GlyphRun(glyph_run) = item {
            let glyphs = glyph_run
                .positioned_glyphs()
                .map(|glyph| Glyph {
                    id: glyph.id,
                    x: glyph.x + origin.x as f32,
                    y: glyph.y + origin.y as f32,
                })
                .collect();
            render(*glyph_run.run(), glyphs)?;
        }
    }
    Ok(())
}

// A one-device-pixel hairline through pixel centers covers a single run
// of samples in Skia. Area rasterization would widen a 45-degree line to
// three partially covered diagonals. Keep subpixel and curved paths smooth.
fn pixel_center_diagonal(path: &BezPath, width: f64, transform: Affine) -> bool {
    let [kurbo::PathEl::MoveTo(start), kurbo::PathEl::LineTo(end)] = path.elements() else {
        return false;
    };
    let [sx, skew_y, skew_x, sy, _, _] = transform.as_coeffs();
    if skew_x != 0.0 || skew_y != 0.0 || sx.abs() != sy.abs() || width * sx.abs() != 1.0 {
        return false;
    }
    let a = transform * *start;
    let b = transform * *end;
    let d = b - a;
    d.x != 0.0
        && d.x.abs() == d.y.abs()
        && [a.x, a.y, b.x, b.y].into_iter().all(|v| v.fract() == 0.0)
}

#[cfg(feature = "gpu")]
pub(crate) fn replay<C: Canvas + ?Sized>(
    canvas: &mut C,
    text: &mut TextEngine,
    scene: &Scene,
    scale: f64,
) -> Result<(), RenderError> {
    replay_with_label(canvas, text, scene, scale, scale, 0, true)
}

fn replay_with_label<C: Canvas + ?Sized>(
    canvas: &mut C,
    text: &mut TextEngine,
    scene: &Scene,
    scale: f64,
    device_scale: f64,
    label_start: usize,
    finish_labels: bool,
) -> Result<(), RenderError> {
    let profile = bands::retain_trace_enabled();
    let mut timings = [0_u128; 15];
    let mut counts = [0_u32; 15];
    let mut text_layout_micros = 0_u128;
    let mut text_glyphs_micros = 0_u128;
    let mut scopes = Vec::new();
    let mut label_index = label_start;
    let mut transforms = vec![Affine::scale(scale)];
    canvas.set_transform(transforms[0]);
    for (index, command) in scene.commands.iter().enumerate() {
        let started = profile.then(Instant::now);
        match command {
            Command::Fill(path, color) => {
                canvas.set_paint(color.peniko().into());
                canvas.fill_path(path.as_bez_path());
            }
            Command::Stroke(path, color, width, style) => {
                canvas.set_paint(color.peniko().into());
                let cap = if style.round_caps() {
                    Cap::Round
                } else if style.square_caps() {
                    Cap::Square
                } else {
                    Cap::Butt
                };
                let mut stroke = Stroke::new(*width).with_caps(cap);
                if style.round_joins() {
                    stroke = stroke.with_join(Join::Round);
                }
                let path = path.as_bez_path();
                let antialias = style.round_caps()
                    || !pixel_center_diagonal(
                        path,
                        *width,
                        *transforms.last().expect("root transform"),
                    );
                canvas.stroke_path(path, stroke, antialias);
            }
            Command::LinearGradient(path, start, end, stops, blend) => {
                let stops: Vec<ColorStop> = stops
                    .iter()
                    .map(|(offset, color)| ColorStop::from((*offset, color.peniko())))
                    .collect();
                let gradient = Gradient {
                    kind: LinearGradientPosition {
                        start: *start,
                        end: *end,
                    }
                    .into(),
                    stops: ColorStops::from(stops.as_slice()),
                    ..Default::default()
                };
                let mask = *blend == crate::scene::GradientBlend::AlphaMask;
                if mask {
                    canvas.push_alpha_mask(path.as_bez_path());
                }
                canvas.set_paint(gradient.into());
                canvas.fill_path(path.as_bez_path());
                if mask {
                    canvas.pop_layer();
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
                let layout_done = profile.then(Instant::now);
                canvas.set_paint(color.peniko().into());
                canvas.glyphs(&layout, *origin, *platform_leading)?;
                if let (Some(started), Some(layout_done)) = (started, layout_done) {
                    let glyphs_done = Instant::now();
                    text_layout_micros +=
                        layout_done.saturating_duration_since(started).as_micros();
                    text_glyphs_micros += glyphs_done
                        .saturating_duration_since(layout_done)
                        .as_micros();
                }
            }
            Command::Glyphs {
                font,
                size,
                glyphs,
                color,
            } => {
                validate_text_size(*size)?;
                canvas.set_paint(color.peniko().into());
                canvas.positioned_glyphs(&font.data, *size, glyphs)?;
            }
            Command::Image(image, rect) => canvas.image(image, *rect)?,
            Command::Shadow(rect, radii, std_dev, color) => {
                if *radii == [radii[0]; 4] {
                    canvas.set_paint(color.peniko().into());
                    canvas.shadow(rect, radii[0], *std_dev);
                } else {
                    let path = crate::Path::rounded_rect_corners(*rect, radii.map(f64::from));
                    let matrix = *transforms.last().expect("root transform exists");
                    let [sx, sy, ..] = matrix.as_coeffs();
                    canvas.shadow_path(
                        path.as_bez_path(),
                        matrix,
                        *std_dev * sx.hypot(sy) as f32,
                        *color,
                    )?;
                    canvas.set_transform(matrix);
                }
            }
            Command::BackdropBlur {
                bounds,
                sigma,
                tint,
            } => {
                if !sigma.is_finite() || *sigma < 0.0 {
                    return Err(RenderError::InvalidBackdropSigma);
                }
                canvas.backdrop_blur(
                    BackdropDraw {
                        bounds: *bounds,
                        sigma: *sigma,
                        tint: *tint,
                        transform: *transforms.last().expect("root transform exists"),
                        scale,
                        scopes: &scopes,
                        scene,
                        end: index,
                    },
                    text,
                )?;
            }
            Command::PhysicalShadow(path, elevation, color, _) => {
                let transform = *transforms.last().expect("root transform exists");
                for (matrix, sigma, tint) in
                    shadow_layers(transform, device_scale, *elevation, *color)
                {
                    canvas.shadow_path(path.as_bez_path(), matrix, sigma, tint)?;
                }
                canvas.set_transform(transform);
            }
            Command::PushClip(rect, antialias) => {
                scopes.push(Scope::Clip(index));
                let transform = transforms
                    .last()
                    .expect("root transform exists")
                    .as_coeffs();
                let [sx, syx, sxy, sy, dx, dy] = transform;
                if !antialias && syx == 0.0 && sxy == 0.0 && sx != 0.0 && sy != 0.0 {
                    let snap = |value: f64, scale: f64, offset: f64| {
                        ((value * scale + offset + 0.5).floor() - offset) / scale
                    };
                    canvas.clip(&Rect::new(
                        snap(rect.x0, sx, dx),
                        snap(rect.y0, sy, dy),
                        snap(rect.x1, sx, dx),
                        snap(rect.y1, sy, dy),
                    ));
                } else {
                    canvas.clip(rect);
                }
            }
            Command::PushClipPath(path, antialias) => {
                scopes.push(Scope::Clip(index));
                canvas.clip_path(path.as_bez_path(), *antialias);
            }
            Command::PopClip => {
                if !matches!(scopes.pop(), Some(Scope::Clip(_))) {
                    return Err(RenderError::UnbalancedScope);
                }
                canvas.unclip();
            }
            Command::PushImageBlur(sigma, opacity) => {
                scopes.push(Scope::Opacity(index));
                canvas.image_blur(*sigma, *opacity);
            }
            Command::PushOpacity(opacity, _bounds) => {
                // Vello has no bounds hint for opacity layers. Keep the layer
                // unbounded rather than clipping valid overflow.
                scopes.push(Scope::Opacity(index));
                canvas.opacity(opacity.clamp(0.0, 1.0));
            }
            Command::PopOpacity => {
                if !matches!(scopes.pop(), Some(Scope::Opacity(_))) {
                    return Err(RenderError::UnbalancedScope);
                }
                canvas.pop_layer();
            }
            Command::PushTransform(transform) => {
                scopes.push(Scope::Transform(index));
                let next = *transforms.last().expect("root transform exists") * *transform;
                transforms.push(next);
                canvas.set_transform(next);
            }
            Command::PopTransform => {
                if !matches!(scopes.pop(), Some(Scope::Transform(_))) {
                    return Err(RenderError::UnbalancedScope);
                }
                transforms.pop();
                canvas.set_transform(*transforms.last().expect("root transform exists"));
            }
        }
        if let Some(started) = started {
            let slot = match command {
                Command::Fill(..) => 0,
                Command::Stroke(..) => 1,
                Command::LinearGradient(..) => 2,
                Command::FragmentShader(..) => 3,
                Command::Text { .. } => 4,
                Command::Glyphs { .. } => 5,
                Command::Image(..) => 6,
                Command::Shadow(..) => 7,
                Command::BackdropBlur { .. } => 8,
                Command::PhysicalShadow(..) => 9,
                Command::PushClip(..) => 10,
                Command::PushClipPath(..) => 11,
                Command::PopClip => 12,
                Command::PushTransform(..) | Command::PopTransform => 13,
                Command::PushOpacity(..) | Command::PushImageBlur(..) | Command::PopOpacity => 14,
            };
            timings[slot] += started.elapsed().as_micros();
            counts[slot] += 1;
        }
    }
    if finish_labels {
        text.finish_paint(label_index);
    }
    if !scopes.is_empty() {
        return Err(RenderError::UnbalancedScope);
    }
    if profile {
        if counts[4] != 0 {
            eprintln!(
                "rustui replay profile kind=text_layout count={} us={}",
                counts[4], text_layout_micros,
            );
            eprintln!(
                "rustui replay profile kind=text_glyphs count={} us={}",
                counts[4], text_glyphs_micros,
            );
        }
        let names = [
            "fill",
            "stroke",
            "gradient",
            "shader",
            "text",
            "glyphs",
            "image",
            "shadow",
            "backdrop",
            "physical",
            "clip_rect",
            "clip_path",
            "pop_clip",
            "transform",
            "opacity",
        ];
        for index in 0..names.len() {
            if counts[index] != 0 {
                eprintln!(
                    "rustui replay profile kind={} count={} us={}",
                    names[index], counts[index], timings[index],
                );
            }
        }
    }
    Ok(())
}

struct CpuCanvas<'a> {
    cache: &'a mut CpuCache,
}

impl Canvas for CpuCanvas<'_> {
    fn set_transform(&mut self, transform: Affine) {
        self.cache.context.set_transform(transform);
    }
    fn set_paint(&mut self, paint: PaintType) {
        self.cache.context.set_paint(paint);
    }
    fn fill_path(&mut self, path: &BezPath) {
        if let Some(rect) = axis_aligned_rect(path) {
            self.cache.context.fill_rect(&rect);
        } else {
            self.cache.context.fill_path(path);
        }
    }
    fn stroke_path(&mut self, path: &BezPath, stroke: Stroke, antialias: bool) {
        self.cache.context.set_stroke(stroke);
        if !antialias {
            self.cache.context.set_aliasing_threshold(Some(127));
        }
        self.cache.context.stroke_path(path);
        if !antialias {
            self.cache.context.set_aliasing_threshold(None);
        }
    }
    fn clip(&mut self, rect: &Rect) {
        self.cache.context.push_clip_rect(rect);
    }
    fn clip_path(&mut self, path: &BezPath, antialias: bool) {
        self.cache
            .context
            .set_aliasing_threshold(if antialias { None } else { Some(127) });
        self.cache.context.push_clip_path(path);
        self.cache.context.set_aliasing_threshold(None);
    }
    fn unclip(&mut self) {
        self.cache.context.pop_clip();
    }
    fn image_blur(&mut self, sigma: f32, opacity: f32) {
        let filter = shadow_filter(sigma);
        self.cache
            .context
            .push_layer(None, None, Some(opacity), None, Some(filter));
    }
    fn opacity(&mut self, value: f32) {
        self.cache.context.push_opacity_layer(value);
    }
    fn push_alpha_mask(&mut self, path: &BezPath) {
        let mode = vello_common::peniko::Compose::DestIn.into();
        self.cache
            .context
            .push_layer(Some(path), Some(mode), None, None, None);
    }
    fn pop_layer(&mut self) {
        self.cache.context.pop_layer();
    }
    fn shadow_path(
        &mut self,
        path: &BezPath,
        transform: Affine,
        sigma: f32,
        color: Color,
    ) -> Result<(), RenderError> {
        // Filters cannot run on a multithreaded Vello 0.4 context. Bound a
        // single-threaded layer to the caster and its visible blur footprint.
        let bounds = shadow_bounds(
            path,
            transform,
            sigma,
            (self.cache.width, self.cache.height),
        );
        if bounds.is_zero_area() {
            return Ok(());
        }
        let sigma_bits = sigma.to_bits();
        if let Some(image) = self
            .cache
            .cached_shadow(path, transform, sigma_bits, color, bounds)
        {
            self.set_transform(Affine::IDENTITY);
            return self.image(&image, bounds);
        }
        self.cache.shadow_cache_misses += 1;
        let (width, height) = dimensions(bounds.width() as u32, bounds.height() as u32)?;
        let mut layer = RenderContext::new_with(
            width,
            height,
            RenderSettings {
                num_threads: 0,
                ..Default::default()
            },
        );
        layer.push_filter_layer(shadow_filter(sigma));
        layer.set_transform(Affine::translate((-bounds.x0, -bounds.y0)) * transform);
        layer.set_paint(color.peniko());
        layer.fill_path(path);
        layer.pop_layer();
        let mut pixels = Pixmap::new(width, height);
        layer.render(&mut pixels, &mut self.cache.resources);
        let bytes = usize::from(width) * usize::from(height) * 4;
        let image = Image::from_pixmap(pixels);
        self.cache.remember_shadow(
            path,
            transform,
            sigma_bits,
            color,
            bounds,
            image.clone(),
            bytes,
        );
        self.set_transform(Affine::IDENTITY);
        self.image(&image, bounds)
    }
    fn shadow(&mut self, rect: &Rect, radius: f32, std_dev: f32) {
        self.cache
            .context
            .fill_blurred_rounded_rect(rect, radius, std_dev);
    }
    fn backdrop_blur(
        &mut self,
        draw: BackdropDraw<'_>,
        text: &mut TextEngine,
    ) -> Result<(), RenderError> {
        if draw.sigma == 0.0 {
            self.set_paint(draw.tint.peniko().into());
            self.cache.context.fill_rect(&draw.bounds);
            return Ok(());
        }
        let (width, height) = (self.cache.width, self.cache.height);
        // Vello can render with open clips, but requires all opacity layers to
        // be closed. In an isolated layer, replay only its own prior content.
        let snapshot = if let Some(prefix) = draw.opacity_prefix() {
            let mut isolated = CpuCache::without_workers(width, height);
            render_pixmap(&mut isolated, text, &prefix, draw.scale)?
        } else {
            self.cache.capture_pixmap()
        };
        let mut filtered = blur_pixmap(snapshot, device_sigma(draw.transform, draw.sigma));
        tint_pixmap(&mut filtered, draw.tint);
        let image = Image::from_pixmap(filtered);
        self.clip(&draw.bounds);
        self.set_transform(Affine::IDENTITY);
        self.image(
            &image,
            Rect::new(0.0, 0.0, f64::from(width), f64::from(height)),
        )?;
        self.set_transform(draw.transform);
        self.unclip();
        Ok(())
    }
    fn image(&mut self, image: &Image, rect: Rect) -> Result<(), RenderError> {
        let source = ImageSource::Pixmap(image.pixmap.clone());
        self.cache.context.set_paint(VelloImage {
            image: source,
            sampler: ImageSampler {
                quality: ImageQuality::Medium,
                ..ImageSampler::default()
            },
        });
        self.cache
            .context
            .set_paint_transform(image_transform(image, rect));
        self.cache.context.fill_rect(&rect);
        self.cache.context.reset_paint_transform();
        Ok(())
    }
    fn glyphs(
        &mut self,
        layout: &Layout<()>,
        origin: Point,
        leading: Option<PlatformLeading>,
    ) -> Result<(), RenderError> {
        draw_glyphs(layout, origin, leading, |font, size, coords, glyphs| {
            self.cache
                .context
                .glyph_run(&mut self.cache.resources, font)
                .font_size(size)
                .normalized_coords(coords)
                .fill_glyphs(glyphs.into_iter())
                .map_err(|e| RenderError::Glyph(e.to_string()))
        })
    }
    fn positioned_glyphs(
        &mut self,
        font: &FontData,
        size: f32,
        glyphs: &[Glyph],
    ) -> Result<(), RenderError> {
        self.cache
            .context
            .glyph_run(&mut self.cache.resources, font)
            .font_size(size)
            .fill_glyphs(glyphs.iter().copied())
            .map_err(|e| RenderError::Glyph(e.to_string()))
    }
}

fn axis_aligned_rect(path: &BezPath) -> Option<Rect> {
    let [
        PathEl::MoveTo(a),
        PathEl::LineTo(b),
        PathEl::LineTo(c),
        PathEl::LineTo(d),
        PathEl::ClosePath,
    ] = path.elements()
    else {
        return None;
    };
    let horizontal = |start: &Point, end: &Point| start.y == end.y && start.x != end.x;
    let vertical = |start: &Point, end: &Point| start.x == end.x && start.y != end.y;
    let rectangle = (horizontal(a, b) && vertical(b, c) && horizontal(c, d) && vertical(d, a))
        || (vertical(a, b) && horizontal(b, c) && vertical(c, d) && horizontal(d, a));
    rectangle.then(|| {
        Rect::new(
            a.x.min(b.x).min(c.x).min(d.x),
            a.y.min(b.y).min(c.y).min(d.y),
            a.x.max(b.x).max(c.x).max(d.x),
            a.y.max(b.y).max(c.y).max(d.y),
        )
    })
}

pub(crate) fn image_transform(image: &Image, rect: Rect) -> Affine {
    Affine::translate((rect.x0, rect.y0))
        * Affine::scale_non_uniform(
            rect.width() / f64::from(image.width()),
            rect.height() / f64::from(image.height()),
        )
}

fn swap_rgba_to_bgra(pixels: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") {
        // SAFETY: AVX2 support was checked at runtime and both slices are
        // bounded to whole pixels.
        unsafe { swap_rgba_to_bgra_avx2(pixels) };
        return;
    }
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn swap_rgba_to_bgra_avx2(pixels: &mut [u8]) {
    use std::arch::x86_64::{
        __m256i, _mm256_loadu_si256, _mm256_setr_epi8, _mm256_shuffle_epi8, _mm256_storeu_si256,
    };
    let mask: __m256i = _mm256_setr_epi8(
        2, 1, 0, 3, 6, 5, 4, 7, 10, 9, 8, 11, 14, 13, 12, 15, 2, 1, 0, 3, 6, 5, 4, 7, 10, 9, 8, 11,
        14, 13, 12, 15,
    );
    let (vector, tail) = pixels.split_at_mut(pixels.len() & !31);
    let mut ptr = vector.as_mut_ptr();
    let end = unsafe { ptr.add(vector.len()) };
    while ptr < end {
        unsafe {
            let value = _mm256_loadu_si256(ptr.cast::<__m256i>());
            let swapped = _mm256_shuffle_epi8(value, mask);
            _mm256_storeu_si256(ptr.cast::<__m256i>(), swapped);
            ptr = ptr.add(32);
        }
    }
    for pixel in tail.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
}

#[cfg(test)]
mod memory_ownership_tests {
    use super::*;
    use crate::{Color, Point, Rect, Scene};

    #[test]
    fn cache_stats_account_text_and_raster_then_release_owners() {
        let mut renderer = CpuRenderer::new();
        assert_eq!(renderer.cache_stats(), CpuCacheStats::default());

        let mut scene = Scene::default().with_windows_ui_fonts();
        scene.fill_rect(
            Rect::new(0., 0., 120., 80.),
            0.,
            Color::rgba(250, 250, 255, 255),
        );
        scene.text(
            Point::new(8., 24.),
            "Cache owner 测试",
            14.,
            Color::rgba(8, 8, 8, 255),
        );
        let (width, height) = (120_u32, 80_u32);
        let mut pixels = vec![0_u32; (width * height) as usize];
        renderer
            .render_retained_rgb_surface(&mut pixels, scene.clone(), width, height, 1.0, 0)
            .unwrap();
        let baseline_pixels = pixels.clone();
        let metrics_before = renderer.measure_text("Cache 度量", 14.0);

        let active = renderer.cache_stats();
        assert!(active.raster_cache_active);
        assert_eq!((active.raster_width, active.raster_height), (120, 80));
        assert_eq!(active.raster_extent_bytes, 120 * 80 * 4);
        assert_eq!(active.layout_context_resets, 0);
        assert!(active.text_label_entries > 0);
        assert!(active.text_label_text_bytes >= "Cache owner 测试".len());
        assert!(active.text_label_store_bytes > 0);
        assert_eq!(active.raster_previous_commands, scene.commands.len());
        assert!(
            active.raster_previous_buffer_bytes
                >= active.raster_previous_commands * std::mem::size_of::<Command>()
        );

        renderer
            .render_retained_rgb_surface(&mut pixels, scene.clone(), width, height, 1.0, 1)
            .unwrap();
        let retained = renderer.cache_stats();
        assert_eq!(retained.raster_previous_commands, scene.commands.len());
        assert!(
            retained.raster_previous_buffer_bytes
                >= retained.raster_previous_commands * std::mem::size_of::<Command>()
        );
        assert_eq!(retained.font_source_prunes, 0);
        assert_eq!(retained.layout_context_resets, 0);

        renderer.release_idle_resources();
        let released = renderer.cache_stats();
        assert!(!released.raster_cache_active);
        assert_eq!(released.raster_width, 0);
        assert_eq!(released.raster_height, 0);
        assert_eq!(released.raster_extent_bytes, 0);
        assert_eq!(released.raster_previous_commands, 0);
        assert_eq!(released.raster_previous_buffer_bytes, 0);
        assert_eq!(released.text_label_entries, 0);
        assert_eq!(released.text_label_text_bytes, 0);
        assert_eq!(released.text_label_store_bytes, 0);
        assert_eq!(released.font_source_prunes, 1);
        assert_eq!(released.layout_context_resets, 1);
        assert_eq!(renderer.measure_text("Cache 度量", 14.0), metrics_before);

        pixels.fill(0);
        renderer
            .render_retained_rgb_surface(&mut pixels, scene, width, height, 1.0, 0)
            .unwrap();
        assert_eq!(
            pixels, baseline_pixels,
            "pixels changed after layout context reset"
        );
        let reloaded = renderer.cache_stats();
        assert!(reloaded.raster_cache_active);
        assert!(reloaded.text_label_entries > 0);
        assert_eq!(reloaded.font_source_prunes, 1);
        assert_eq!(reloaded.layout_context_resets, 1);
        assert_eq!(reloaded.text_label_entries, active.text_label_entries);
        assert_eq!(reloaded.text_label_text_bytes, active.text_label_text_bytes);
        assert_eq!(
            reloaded.text_label_store_bytes,
            active.text_label_store_bytes
        );
        assert_eq!(
            reloaded.raster_previous_commands,
            active.raster_previous_commands
        );
        assert!(reloaded.raster_previous_buffer_bytes >= active.raster_previous_buffer_bytes);
        assert!(
            reloaded.raster_previous_buffer_bytes
                >= reloaded.raster_previous_commands * std::mem::size_of::<Command>()
        );

        renderer.release_idle_resources();
        let released_again = renderer.cache_stats();
        assert_eq!(released_again.text_label_entries, 0);
        assert_eq!(released_again.font_source_prunes, 2);
        assert_eq!(released_again.layout_context_resets, 2);
    }

    #[test]
    fn shared_layout_context_reset_keeps_other_renderer_cache_valid() {
        let mut first = CpuRenderer::new();
        let mut second = CpuRenderer::new();
        let scene = || {
            let mut scene = Scene::default().with_windows_ui_fonts();
            scene.text(
                Point::new(4., 20.),
                "shared 排版",
                14.,
                Color::rgba(8, 8, 8, 255),
            );
            scene
        };
        let (width, height) = (96_u32, 40_u32);
        let mut first_pixels = vec![0_u32; (width * height) as usize];
        let mut second_pixels = vec![0_u32; (width * height) as usize];
        first
            .render_retained_rgb_surface(&mut first_pixels, scene(), width, height, 1.0, 0)
            .unwrap();
        second
            .render_retained_rgb_surface(&mut second_pixels, scene(), width, height, 1.0, 0)
            .unwrap();
        let second_before = second.cache_stats();
        let expected_second_pixels = second_pixels.clone();
        assert!(first.cache_stats().text_label_entries > 0);
        assert!(second_before.text_label_entries > 0);

        first.release_idle_resources();
        let first_released = first.cache_stats();
        assert_eq!(first_released.text_label_entries, 0);
        assert_eq!(first_released.layout_context_resets, 1);
        // Resetting the shared scratch must not clear another renderer's cache.
        assert_eq!(second.cache_stats(), second_before);

        second_pixels.fill(0);
        second
            .render_retained_rgb_surface(&mut second_pixels, scene(), width, height, 1.0, 0)
            .unwrap();
        assert_eq!(second_pixels, expected_second_pixels);
        second.release_idle_resources();
        assert_eq!(second.cache_stats().layout_context_resets, 1);
        assert_eq!(first.cache_stats().layout_context_resets, 1);
    }

    #[test]
    fn retained_premultiplied_bgra_rows_match_full_raster() {
        let mut full = CpuRenderer::new();
        let mut retained = CpuRenderer::new();
        let (width, height) = (320_u32, 160_u32);
        let mut expected = Vec::new();
        let mut actual = Vec::new();
        let scene = |x: f64| {
            let mut scene = Scene::default();
            scene.fill_rect(Rect::new(0., 0., 320., 160.), 0., Color::rgb(246, 244, 250));
            scene.fill_linear_gradient(
                Rect::new(0., 0., 320., 24.).to_path(0.0),
                Point::new(0., 0.),
                Point::new(320., 0.),
                &[
                    (0.0, Color::rgb(40, 80, 180)),
                    (1.0, Color::rgb(180, 80, 40)),
                ],
            );
            scene.fill_rect(
                Rect::new(x, 120., x + 18., 138.),
                6.,
                Color::rgba(120, 30, 160, 220),
            );
            scene
        };
        for (index, x) in [20., 54., 54., 96.].into_iter().enumerate() {
            let current = scene(x);
            full.render_premultiplied_bgra_into(&mut expected, &current, width, height, 1.0)
                .unwrap();
            let rows = retained
                .render_premultiplied_bgra_retained(&mut actual, current, width, height, 1.0)
                .unwrap();
            assert_eq!(actual, expected, "frame {index}");
            match index {
                0 => assert_eq!(rows, 0..160),
                1 => assert!(!rows.is_empty() && rows.len() < 80),
                2 => assert!(rows.is_empty()),
                _ => assert!(!rows.is_empty() && rows.len() < 80),
            }
        }
        retained.release_idle_resources();
        actual.clear();
        let current = scene(140.);
        full.render_premultiplied_bgra_into(&mut expected, &current, width, height, 1.0)
            .unwrap();
        let rows = retained
            .render_premultiplied_bgra_retained(&mut actual, current, width, height, 1.0)
            .unwrap();
        assert_eq!(rows, 0..160);
        assert_eq!(actual, expected);
    }

    #[test]
    fn retained_translated_subtree_matches_full_raster() {
        let mut full = CpuRenderer::new();
        let mut retained = CpuRenderer::new();
        let (width, height) = (320_u32, 160_u32);
        let mut expected = Vec::new();
        let mut actual = Vec::new();
        let scene = |dx: f64, dy: f64| {
            let mut scene = Scene::default().with_windows_ui_fonts();
            scene.fill_rect(Rect::new(0., 0., 320., 160.), 0., Color::rgb(248, 247, 252));
            scene.push_transform(Affine::translate((dx, dy)));
            scene.fill_rect(Rect::new(40., 50., 130., 76.), 6., Color::rgb(80, 60, 160));
            scene.text(
                Point::new(48., 54.),
                "Animated label",
                14.,
                Color::rgb(250, 248, 255),
            );
            scene.pop_transform();
            scene
        };
        for (index, (dx, dy)) in [(0., 0.), (12., 3.), (-5., 9.)].into_iter().enumerate() {
            let current = scene(dx, dy);
            full.render_premultiplied_bgra_into(&mut expected, &current, width, height, 1.0)
                .unwrap();
            let rows = retained
                .render_premultiplied_bgra_retained(&mut actual, current, width, height, 1.0)
                .unwrap();
            assert_eq!(actual, expected, "translated frame {index}");
            if index == 0 {
                assert_eq!(rows, 0..160);
            } else {
                assert!(!rows.is_empty() && rows.len() < 80, "{rows:?}");
            }
        }
    }

    #[test]
    fn retained_changed_clip_path_matches_full_raster() {
        let mut full = CpuRenderer::new();
        let mut retained = CpuRenderer::new();
        let (width, height) = (320_u32, 160_u32);
        let mut expected = Vec::new();
        let mut actual = Vec::new();
        let scene = |x: f64| {
            let mut scene = Scene::default();
            scene.fill_rect(Rect::new(0., 0., 320., 160.), 0., Color::rgb(246, 244, 250));
            scene.push_clip_path(Rect::new(x, 90., x + 54., 132.).to_path(0.1));
            scene.fill_rect(Rect::new(0., 0., 320., 160.), 0., Color::rgb(70, 90, 180));
            scene.pop_clip();
            scene
        };
        for (index, x) in [20., 36., 36., 72.].into_iter().enumerate() {
            let current = scene(x);
            full.render_premultiplied_bgra_into(&mut expected, &current, width, height, 1.0)
                .unwrap();
            let rows = retained
                .render_premultiplied_bgra_retained(&mut actual, current, width, height, 1.0)
                .unwrap();
            assert_eq!(actual, expected, "clipped frame {index}");
            match index {
                0 => assert_eq!(rows, 0..160),
                1 => assert!(!rows.is_empty() && rows.len() < 80, "{rows:?}"),
                2 => assert!(rows.is_empty(), "{rows:?}"),
                _ => assert!(!rows.is_empty() && rows.len() < 80, "{rows:?}"),
            }
        }
    }

    #[test]
    fn premultiplied_bgra_output_orders_channels_for_gdi() {
        let mut renderer = CpuRenderer::new();
        let mut output = Vec::new();
        let mut scene = Scene::default();
        scene.fill_rect(Rect::new(0., 0., 8., 8.), 0., Color::rgb(1, 2, 3));
        renderer
            .render_premultiplied_bgra_into(&mut output, &scene, 8, 8, 1.0)
            .unwrap();
        let center = (4 * 8 + 4) * 4;
        assert_eq!(&output[center..center + 4], &[3, 2, 1, 255]);
    }

    #[test]
    fn cached_opacity_pages_match_uncached_raster_at_fractional_scales() {
        let (logical_w, logical_h) = (420_u32, 240_u32);
        let mut reference = CpuRenderer::new();
        reference.page_cache_enabled = false;
        let mut cached = CpuRenderer::new();
        let mut expected = Vec::new();
        let mut actual = Vec::new();
        let make_scene = |outgoing: f32, incoming: f32, changed: usize| {
            let mut scene = Scene::default();
            scene.fill_rect(
                Rect::new(0., 0., f64::from(logical_w), f64::from(logical_h)),
                0.,
                Color::rgb(246, 244, 250),
            );
            scene.push_clip(Rect::new(30., 14., 390., f64::from(logical_h) - 14.));
            for (x, alpha, changed_page) in [(12.0, outgoing, false), (206.0, incoming, true)] {
                let bounds = Rect::new(x - 8.0, 10.0, x + 190.0, f64::from(logical_h) - 10.0);
                scene.push_opacity_with_bounds(alpha, bounds);
                scene.fill_rounded_rect(
                    Rect::new(x, 18., x + 178., f64::from(logical_h) - 18.),
                    12.,
                    if changed_page {
                        Color::rgb(204, 214, 246)
                    } else {
                        Color::rgb(226, 210, 244)
                    },
                );
                scene.push_opacity(0.65);
                scene.fill_circle(Point::new(x + 152., 46.), 13., Color::rgb(92, 70, 170));
                scene.pop_opacity();
                scene.push_clip(Rect::new(x + 8., 26., x + 170., f64::from(logical_h) - 26.));
                for row in 0..5 {
                    let value = if changed_page && row == 2 {
                        format!("Changed page row {row} value {changed}")
                    } else {
                        format!("Static page row {row} sample text")
                    };
                    scene.text(
                        Point::new(x + 16., 52. + f64::from(row) * 28.),
                        &value,
                        15.,
                        Color::rgb(28, 24, 42),
                    );
                }
                scene.pop_clip();
                scene.pop_opacity();
            }
            scene.fill_circle(Point::new(210., 120.), 24., Color::rgba(40, 50, 90, 100));
            scene.stroke_rect(
                Rect::new(34., 18., 386., f64::from(logical_h) - 18.),
                8.,
                Color::rgba(90, 20, 40, 180),
                2.5,
            );
            scene.pop_clip();
            scene
        };
        for scale in [1.0_f64, 1.25] {
            let width = (f64::from(logical_w) * scale).round() as u32;
            let height = (f64::from(logical_h) * scale).round() as u32;
            for (frame, (outgoing, incoming, changed)) in [
                (0.25_f32, 0.75_f32, 0_usize),
                (0.5, 0.5, 0),
                (0.72, 0.28, 0),
                (0.9, 0.1, 0),
                (0.4, 0.6, 1),
            ]
            .into_iter()
            .enumerate()
            {
                let scene = make_scene(outgoing, incoming, changed);
                reference
                    .render_premultiplied_bgra_into(&mut expected, &scene, width, height, scale)
                    .unwrap();
                cached
                    .render_premultiplied_bgra_into(&mut actual, &scene, width, height, scale)
                    .unwrap();
                let diffs: Vec<_> = actual
                    .iter()
                    .zip(&expected)
                    .enumerate()
                    .filter(|(_, (left, right))| left != right)
                    .take(8)
                    .collect();
                assert!(
                    diffs.is_empty(),
                    "scale {scale} frame {frame} mismatches={diffs:?}"
                );
                if frame > 0 {
                    assert_eq!(
                        cached
                            .cached
                            .as_ref()
                            .expect("raster cache")
                            .cached_layers
                            .len(),
                        1
                    );
                }
            }
            let plain = Scene::default();
            reference
                .render_premultiplied_bgra_into(&mut expected, &plain, width, height, scale)
                .unwrap();
            cached
                .render_premultiplied_bgra_into(&mut actual, &plain, width, height, scale)
                .unwrap();
            assert_eq!(actual, expected);
            assert!(cached.cached.as_ref().unwrap().cached_layers.is_empty());
        }
        let mut guarded = make_scene(0.5, 0.5, 0);
        guarded.commands.push(Command::BackdropBlur {
            bounds: Rect::new(40., 40., 60., 60.),
            sigma: 1.0,
            tint: Color::rgba(0, 0, 0, 20),
        });
        reference
            .render_premultiplied_bgra_into(&mut expected, &guarded, logical_w, logical_h, 1.0)
            .unwrap();
        cached
            .render_premultiplied_bgra_into(&mut actual, &guarded, logical_w, logical_h, 1.0)
            .unwrap();
        assert_eq!(actual, expected);
        assert!(cached.cached.as_ref().unwrap().cached_layers.is_empty());
    }

    #[test]
    fn cached_shadows_match_fresh_raster_at_fractional_scales() {
        let make_scene = |marker: bool| {
            let mut scene = Scene::default();
            scene.fill_rect(Rect::new(0., 0., 240., 150.), 0., Color::rgb(238, 242, 248));
            scene.shadow_corners(
                Rect::new(20., 20., 132., 88.),
                [24.0, 12.0, 18.0, 10.0],
                3.25,
                Color::rgba(15, 20, 35, 170),
            );
            scene.fill_rounded_rect(
                Rect::new(20., 20., 132., 88.),
                12.,
                Color::rgb(250, 249, 255),
            );
            scene.physical_shadow(
                crate::Path::rounded_rect(Rect::new(82., 52., 214., 132.), 17.),
                4.0,
                Color::rgba(10, 18, 40, 190),
                false,
            );
            scene.fill_rounded_rect(
                Rect::new(82., 52., 214., 132.),
                17.,
                Color::rgb(186, 222, 214),
            );
            if marker {
                scene.fill_circle(Point::new(60., 62.), 18., Color::rgba(70, 45, 110, 145));
            }
            scene.stroke_rect(
                Rect::new(36., 106., 190., 140.),
                9.,
                Color::rgba(140, 38, 62, 135),
                3.5,
            );
            scene
        };
        for scale in [1.0_f64, 1.25] {
            let width = (240.0 * scale).round() as u32;
            let height = (150.0 * scale).round() as u32;
            let mut cached = CpuRenderer::new();
            for (frame, marker) in [false, true].into_iter().enumerate() {
                let scene = make_scene(marker);
                let mut expected = Vec::new();
                CpuRenderer::new()
                    .render_premultiplied_bgra_into(&mut expected, &scene, width, height, scale)
                    .unwrap();
                let mut actual = Vec::new();
                cached
                    .render_premultiplied_bgra_into(&mut actual, &scene, width, height, scale)
                    .unwrap();
                assert_eq!(actual, expected, "scale {scale} frame {frame}");
                let cache = cached.cached.as_ref().unwrap();
                assert_eq!(cache.shadow_cache.len(), 3);
                assert_eq!(cache.shadow_cache_misses, 3);
                assert_eq!(cache.shadow_cache_hits, if frame == 0 { 0 } else { 3 });
                assert!(cache.shadow_cache_bytes <= SHADOW_CACHE_TOTAL_BYTES);
            }
        }
    }
}
