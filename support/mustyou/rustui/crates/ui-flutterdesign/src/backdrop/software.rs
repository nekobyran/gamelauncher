use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use ui_render::{Color, Image, PixelBuffer, Rect, Scene};

use crate::controls::AppRgbaImage;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SoftwareBackdropError {
    InvalidSource,
    InvalidViewport,
    Render(String),
}

impl std::fmt::Display for SoftwareBackdropError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidSource => f.write_str("invalid supplied RGBA image"),
            Self::InvalidViewport => f.write_str("invalid backdrop viewport"),
            Self::Render(error) => write!(f, "could not create backdrop image: {error}"),
        }
    }
}
impl std::error::Error for SoftwareBackdropError {}

/// One host-side read. Clones share the request identity, not just the
/// filename. An A -> B -> A change creates a different allocation for A.
#[derive(Clone)]
pub struct WallpaperRequest(Arc<Path>);

impl WallpaperRequest {
    pub fn path(&self) -> &Path {
        &self.0
    }
}

/// Blurred thumbnail made only from an image supplied and authorized by the
/// caller. No file, wallpaper, screen, or network access is performed.
/// The source behavior uses a 320px thumbnail, sigma 10, and cover fitting.
#[derive(Default)]
pub struct WindowsBackdropMaterial {
    selected_path: Option<Arc<Path>>,
    source: Option<PreparedBackdrop>,
    raster_cache: Mutex<Option<RasterCache>>,
}

struct PreparedBackdrop {
    width: u32,
    height: u32,
    premultiplied: Vec<[f32; 4]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RasterKey {
    width: u32,
    height: u32,
    tint: [u8; 4],
    opacity: u32,
}

impl RasterKey {
    fn new(
        width: u32,
        height: u32,
        tint: Color,
        opacity: f32,
    ) -> Result<Self, SoftwareBackdropError> {
        pixel_len(width, height).ok_or(SoftwareBackdropError::InvalidViewport)?;
        if !opacity.is_finite() {
            return Err(SoftwareBackdropError::InvalidViewport);
        }
        Ok(Self {
            width,
            height,
            tint: tint.to_rgba8(),
            opacity: opacity.clamp(0.0, 1.0).to_bits(),
        })
    }
}

struct RasterCache {
    key: RasterKey,
    image: Image,
}

impl WindowsBackdropMaterial {
    pub(crate) const THUMBNAIL_MAX_WIDTH: u32 = 320;
    pub(crate) const BLUR_SIGMA: f64 = 10.0;

    /// Creates a material without an authorized source. Its fallback paints
    /// the child only.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_authorized_image(image: &AppRgbaImage) -> Result<Self, SoftwareBackdropError> {
        let mut material = Self::new();
        material.set_authorized_image(image)?;
        Ok(material)
    }

    /// Select a path without opening it. A new path or withdrawal immediately
    /// drops the previous thumbnail and raster. The host loads an authorized
    /// image only when this returns a request. Re-selecting the current path
    /// keeps the same pending request or displayed image.
    pub fn select_wallpaper(&mut self, path: Option<&Path>) -> Option<WallpaperRequest> {
        let path = path.filter(|p| !p.as_os_str().is_empty());
        if path.is_some() && self.selected_path.as_deref() == path {
            return None;
        }
        self.clear_source();
        let selected = Arc::<Path>::from(path?);
        self.selected_path = Some(Arc::clone(&selected));
        Some(WallpaperRequest(selected))
    }

    /// Finish a host read, including a missing or unreadable image (None).
    /// A stale, duplicate or foreign completion cannot alter the current
    /// selection. Failed reads leave the child visible and permit a retry.
    pub fn finish_wallpaper(
        &mut self,
        request: &WallpaperRequest,
        image: Option<&AppRgbaImage>,
    ) -> Result<bool, SoftwareBackdropError> {
        if self.source.is_some()
            || !self
                .selected_path
                .as_ref()
                .is_some_and(|p| Arc::ptr_eq(p, &request.0))
        {
            return Ok(false);
        }
        let Some(image) = image else {
            self.clear_source();
            return Ok(true);
        };
        match PreparedBackdrop::from_authorized_image(image) {
            Ok(source) => self.source = Some(source),
            Err(error) => {
                self.clear_source();
                return Err(error);
            }
        }
        Ok(true)
    }

    /// Installs or replaces the caller-authorized source and releases the
    /// previous thumbnail and rasterized scene image. Validation and sampling
    /// finish before replacement, so an invalid source leaves the current
    /// material intact.
    pub fn set_authorized_image(
        &mut self,
        image: &AppRgbaImage,
    ) -> Result<(), SoftwareBackdropError> {
        let source = PreparedBackdrop::from_authorized_image(image)?;
        self.selected_path = None;
        self.source = Some(source);
        self.clear_raster_cache();
        Ok(())
    }

    /// Mirrors a nullable host source. `None` clears the material and restores
    /// the child-only fallback without treating absence as an error.
    pub fn update_authorized_image(
        &mut self,
        image: Option<&AppRgbaImage>,
    ) -> Result<(), SoftwareBackdropError> {
        match image {
            Some(image) => self.set_authorized_image(image),
            None => {
                self.clear_source();
                Ok(())
            }
        }
    }

    /// Removes the supplied source and all derived resources, returning the
    /// material to its child-only fallback.
    pub fn clear_source(&mut self) {
        self.selected_path = None;
        self.source = None;
        self.clear_raster_cache();
    }

    /// Releases the last filtered scene image while retaining the source
    /// thumbnail. The next paint rebuilds the scene image from that thumbnail.
    /// Call `clear_source` to release the material itself.
    pub fn release_cache(&mut self) {
        self.clear_raster_cache();
    }

    pub fn has_source(&self) -> bool {
        self.source.is_some()
    }

    /// Dimensions of the prepared thumbnail bounded to 320 pixels wide.
    pub fn prepared_size(&self) -> Option<(u32, u32)> {
        self.source
            .as_ref()
            .map(|source| (source.width, source.height))
    }

    /// Viewport dimensions of the scene image retained for `paint` and
    /// `paint_with_child`, or `None` before the first paint or after release.
    pub fn cached_image_size(&self) -> Option<(u32, u32)> {
        self.raster_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .map(|cache| (cache.key.width, cache.key.height))
    }

    fn clear_raster_cache(&mut self) {
        self.raster_cache
            .get_mut()
            .unwrap_or_else(|error| error.into_inner())
            .take();
    }

    fn raster_image(
        &self,
        pixels: (u32, u32),
        tint: Color,
        opacity: f32,
    ) -> Result<Option<Image>, SoftwareBackdropError> {
        if !self.has_source() {
            return Ok(None);
        }
        let key = RasterKey::new(pixels.0, pixels.1, tint, opacity)?;
        let cached = self
            .raster_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .filter(|cache| cache.key == key)
            .map(|cache| cache.image.clone());
        if let Some(image) = cached {
            return Ok(Some(image));
        }
        let rendered = self.render(pixels.0, pixels.1, tint, opacity)?;
        let image = Image::from_rgba(rendered.width, rendered.height, rendered.rgba)
            .map_err(|error| SoftwareBackdropError::Render(error.to_string()))?;
        let mut cache = self
            .raster_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *cache = Some(RasterCache {
            key,
            image: image.clone(),
        });
        Ok(Some(image))
    }

    /// Returns straight RGBA. `tint` is composed source-over the blurred
    /// image; `opacity` controls the completed layer's alpha for transitions.
    /// Without a source every pixel is transparent.
    pub fn render(
        &self,
        width: u32,
        height: u32,
        tint: Color,
        opacity: f32,
    ) -> Result<PixelBuffer, SoftwareBackdropError> {
        let bytes = pixel_len(width, height).ok_or(SoftwareBackdropError::InvalidViewport)?;
        if !opacity.is_finite() {
            return Err(SoftwareBackdropError::InvalidViewport);
        }
        let Some(source) = self.source.as_ref() else {
            return Ok(PixelBuffer {
                width,
                height,
                rgba: vec![0; bytes],
            });
        };
        let mut rgba = Vec::with_capacity(bytes);
        let tint = tint.to_rgba8();
        let tint_alpha = f32::from(tint[3]) / 255.0;
        let opacity = opacity.clamp(0.0, 1.0);
        for pixel in source.filtered(width, height) {
            let alpha = tint_alpha + f32::from(pixel[3]) / 255.0 * (1.0 - tint_alpha);
            for channel in 0..3 {
                let premultiplied = f32::from(tint[channel]) * tint_alpha
                    + f32::from(pixel[channel]) * (1.0 - tint_alpha);
                let straight = if alpha > 0.0 {
                    premultiplied / alpha
                } else {
                    0.0
                };
                rgba.push(straight.clamp(0.0, 255.0).round() as u8);
            }
            rgba.push((alpha.clamp(0.0, 1.0) * opacity * 255.0).round() as u8);
        }
        Ok(PixelBuffer {
            width,
            height,
            rgba,
        })
    }

    /// Draws only the background layer. An absent source is a no-op.
    /// Physical dimensions let the caller retain control over display scaling.
    pub fn paint(
        &self,
        scene: &mut Scene,
        destination: Rect,
        pixels: (u32, u32),
        tint: Color,
        opacity: f32,
    ) -> Result<(), SoftwareBackdropError> {
        let Some(image) = self.raster_image(pixels, tint, opacity)? else {
            return Ok(());
        };
        scene.push_clip_hard(destination);
        scene.draw_image(image, destination);
        scene.pop_clip();
        Ok(())
    }

    /// Paints the root backdrop below `child` without changing the child's
    /// tint or opacity. With a source, both layers are hard-clipped to
    /// `destination`, matching the reference Stack. Without a source, `child`
    /// is called once with no added clip or background, matching the reference
    /// direct return of the child.
    pub fn paint_with_child(
        &self,
        scene: &mut Scene,
        destination: Rect,
        pixels: (u32, u32),
        tint: Color,
        opacity: f32,
        child: impl FnOnce(&mut Scene, Rect),
    ) -> Result<(), SoftwareBackdropError> {
        let Some(image) = self.raster_image(pixels, tint, opacity)? else {
            child(scene, destination);
            return Ok(());
        };
        scene.push_clip_hard(destination);
        scene.draw_image(image, destination);
        child(scene, destination);
        scene.pop_clip();
        Ok(())
    }
}

impl PreparedBackdrop {
    fn from_authorized_image(image: &AppRgbaImage) -> Result<Self, SoftwareBackdropError> {
        let Some(bytes) = pixel_len(image.width, image.height) else {
            return Err(SoftwareBackdropError::InvalidSource);
        };
        if image.rgba.len() != bytes {
            return Err(SoftwareBackdropError::InvalidSource);
        }
        let width = image
            .width
            .min(WindowsBackdropMaterial::THUMBNAIL_MAX_WIDTH);
        let height = ((u64::from(image.height) * u64::from(width) + u64::from(image.width) / 2)
            / u64::from(image.width))
        .max(1);
        let height = u32::try_from(height).map_err(|_| SoftwareBackdropError::InvalidSource)?;
        let count = pixel_len(width, height).ok_or(SoftwareBackdropError::InvalidSource)? / 4;
        let mut pixels = Vec::with_capacity(count);
        for y in 0..height {
            for x in 0..width {
                let sx = (f64::from(x) + 0.5) * f64::from(image.width) / f64::from(width) - 0.5;
                let sy = (f64::from(y) + 0.5) * f64::from(image.height) / f64::from(height) - 0.5;
                pixels.push(sample_source(image, sx, sy));
            }
        }
        Ok(Self {
            width,
            height,
            premultiplied: pixels,
        })
    }

    // FittedBox maps the image filter into device space. Project the source
    // past the viewport so a centre crop samples its actual neighbours.
    // Only the image boundary clamps. Never blur the child or the desktop.
    fn filtered(&self, width: u32, height: u32) -> Vec<[u8; 4]> {
        let scale = (f64::from(width) / f64::from(self.width))
            .max(f64::from(height) / f64::from(self.height));
        let left = (f64::from(width) - f64::from(self.width) * scale) * 0.5;
        let top = (f64::from(height) - f64::from(self.height) * scale) * 0.5;
        let sample = |data: &[[f32; 4]], x: f64, y: f64| {
            let sx = (x + 0.5 - left) / scale - 0.5;
            let sy = (y + 0.5 - top) / scale - 0.5;
            sample_float(data, self.width, self.height, sx, sy).map(|c| (c * 255.).round() as u8)
        };
        let sigma = WindowsBackdropMaterial::BLUR_SIGMA * scale;
        let w = width as usize;
        let h = height as usize;
        // Outside the raster three-box range, keep a bounded thumbnail
        // convolution rather than allocating a halo larger than the image.
        if !(2.0..=135.0).contains(&sigma) {
            let blurred = gaussian_blur(
                &self.premultiplied,
                self.width,
                self.height,
                WindowsBackdropMaterial::BLUR_SIGMA as f32,
            );
            return (0..w * h)
                .map(|i| sample(&blurred, (i % w) as f64, (i / w) as f64))
                .collect();
        }
        let filter = BoxFilter::new(sigma);
        let pad = filter.radius;
        let mut line = vec![[0u32; 4]; w.max(h) + 2 * pad];
        let mut rows = Vec::with_capacity(w * (h + 2 * pad));
        for y in 0..h + 2 * pad {
            let row = &mut line[..w + 2 * pad];
            for (x, pixel) in row.iter_mut().enumerate() {
                *pixel = sample(
                    &self.premultiplied,
                    x as f64 - pad as f64,
                    y as f64 - pad as f64,
                )
                .map(u32::from);
            }
            filter.apply(row);
            rows.extend(row[..w].iter().map(|p| p.map(|v| v as u8)));
        }
        for x in 0..w {
            let column = &mut line[..h + 2 * pad];
            for (y, pixel) in column.iter_mut().enumerate() {
                *pixel = rows[y * w + x].map(u32::from);
            }
            filter.apply(column);
            for (y, pixel) in column[..h].iter().enumerate() {
                rows[y * w + x] = pixel.map(|v| v as u8);
            }
        }
        rows.truncate(w * h);
        rows
    }
}

// Independent rolling sums for the raster algorithm described in
// google/skia chrome/m153, src/core/SkBlurEngine.cpp (ThreeBoxApproxPass)
// and SkVx.h (ScaledDividerU32), BSD-3-Clause. Round once per axis.
struct BoxFilter {
    windows: [usize; 3],
    radius: usize,
    half: u64,
    multiplier: u64,
}

impl BoxFilter {
    fn new(sigma: f64) -> Self {
        let n = (sigma * 3. * (2. * std::f64::consts::PI).sqrt() / 4.).round() as usize;
        let windows = [n, n, n + usize::from(n % 2 == 0)];
        let divisor = windows.iter().product::<usize>() as u64;
        Self {
            windows,
            radius: (windows.iter().sum::<usize>() - 3) / 2,
            half: divisor.div_ceil(2),
            multiplier: ((1u64 << 32) + divisor / 2) / divisor,
        }
    }

    fn apply(&self, line: &mut [[u32; 4]]) {
        let mut len = line.len();
        for size in self.windows {
            let mut sum = [0u32; 4];
            for pixel in &line[..size - 1] {
                for k in 0..4 {
                    sum[k] += pixel[k];
                }
            }
            len -= size - 1;
            for i in 0..len {
                let tail = line[i];
                for k in 0..4 {
                    sum[k] += line[i + size - 1][k];
                    line[i][k] = sum[k];
                    sum[k] -= tail[k];
                }
            }
        }
        for pixel in &mut line[..len] {
            *pixel = pixel
                .map(|value| (((u64::from(value) + self.half) * self.multiplier) >> 32) as u32);
        }
    }
}

fn pixel_len(width: u32, height: u32) -> Option<usize> {
    if width == 0 || height == 0 {
        return None;
    }
    (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)
}

fn sample_source(image: &AppRgbaImage, x: f64, y: f64) -> [f32; 4] {
    sample_bilinear(image.width, image.height, x, y, |px, py| {
        let index = ((py as usize * image.width as usize) + px as usize) * 4;
        let alpha = f32::from(image.rgba[index + 3]) / 255.0;
        [
            f32::from(image.rgba[index]) / 255.0 * alpha,
            f32::from(image.rgba[index + 1]) / 255.0 * alpha,
            f32::from(image.rgba[index + 2]) / 255.0 * alpha,
            alpha,
        ]
    })
}

fn sample_float(pixels: &[[f32; 4]], width: u32, height: u32, x: f64, y: f64) -> [f32; 4] {
    sample_bilinear(width, height, x, y, |px, py| {
        pixels[py as usize * width as usize + px as usize]
    })
}

fn sample_bilinear(
    width: u32,
    height: u32,
    x: f64,
    y: f64,
    get: impl Fn(u32, u32) -> [f32; 4],
) -> [f32; 4] {
    let x = x.clamp(0.0, f64::from(width - 1));
    let y = y.clamp(0.0, f64::from(height - 1));
    let x0 = x.floor() as u32;
    let y0 = y.floor() as u32;
    let x1 = (x0 + 1).min(width - 1);
    let y1 = (y0 + 1).min(height - 1);
    let fx = (x - f64::from(x0)) as f32;
    let fy = (y - f64::from(y0)) as f32;
    let p00 = get(x0, y0);
    let p10 = get(x1, y0);
    let p01 = get(x0, y1);
    let p11 = get(x1, y1);
    let mut result = [0.0; 4];
    for channel in 0..4 {
        let a = p00[channel] * (1.0 - fx) + p10[channel] * fx;
        let b = p01[channel] * (1.0 - fx) + p11[channel] * fx;
        result[channel] = a * (1.0 - fy) + b * fy;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use ui_render::CpuRenderer;

    const RED: [u8; 4] = [236, 32, 32, 255];
    const BLUE: [u8; 4] = [32, 64, 236, 255];
    const CHILD: Color = Color::rgb(24, 224, 64);

    fn color_blocks(left: [u8; 4], right: [u8; 4]) -> AppRgbaImage {
        let mut rgba = Vec::with_capacity(64 * 64 * 4);
        for _ in 0..64 {
            for x in 0..64 {
                let block = if x < 32 { left } else { right };
                rgba.extend_from_slice(&block);
            }
        }
        AppRgbaImage::new(64, 64, rgba).expect("valid color-block fixture")
    }

    fn pixel(buffer: &PixelBuffer, x: usize, y: usize) -> [u8; 4] {
        let offset = (y * buffer.width as usize + x) * 4;
        buffer.rgba[offset..offset + 4].try_into().unwrap()
    }

    fn render_scene(scene: &Scene) -> PixelBuffer {
        CpuRenderer::new().render(scene, 32, 32, 1.0).unwrap()
    }

    #[test]
    fn empty_material_returns_the_child_without_a_clip() {
        let material = WindowsBackdropMaterial::new();
        assert!(!material.has_source());
        assert_eq!(material.prepared_size(), None);
        let bounds = Rect::new(8.0, 8.0, 24.0, 24.0);
        let mut scene = Scene::default();
        let mut calls = 0;
        material
            .paint_with_child(
                &mut scene,
                bounds,
                (16, 16),
                Color::rgba(0, 0, 0, 0),
                1.0,
                |scene, child_bounds| {
                    calls += 1;
                    assert_eq!(child_bounds, bounds);
                    scene.fill_rect(Rect::new(0.0, 0.0, 32.0, 32.0), 0.0, CHILD);
                },
            )
            .unwrap();
        assert_eq!(calls, 1);
        let rendered = render_scene(&scene);
        assert_eq!(pixel(&rendered, 0, 0), [24, 224, 64, 255]);
        assert_eq!(pixel(&rendered, 31, 31), [24, 224, 64, 255]);
        let empty = material.render(2, 2, Color::rgb(1, 2, 3), 1.0).unwrap();
        assert!(empty.rgba.iter().all(|&channel| channel == 0));
    }

    #[test]
    fn authorized_blocks_compose_below_the_child_and_keep_tint_isolated() {
        let material =
            WindowsBackdropMaterial::from_authorized_image(&color_blocks(RED, BLUE)).unwrap();
        assert_eq!(material.prepared_size(), Some((64, 64)));
        let bounds = Rect::new(0.0, 0.0, 32.0, 32.0);
        let mut scene = Scene::default();
        material
            .paint_with_child(
                &mut scene,
                bounds,
                (32, 32),
                Color::rgba(0, 0, 0, 0),
                1.0,
                |scene, child_bounds| {
                    assert_eq!(child_bounds, bounds);
                    scene.fill_rect(Rect::new(12.0, 12.0, 20.0, 20.0), 0.0, CHILD);
                },
            )
            .unwrap();
        assert_eq!(material.cached_image_size(), Some((32, 32)));
        let rendered = render_scene(&scene);
        let left = pixel(&rendered, 4, 4);
        let right = pixel(&rendered, 28, 4);
        assert!(i16::from(left[0]) > i16::from(left[2]) + 30);
        assert!(i16::from(right[2]) > i16::from(right[0]) + 30);
        assert_eq!(left[3], 255);
        assert_eq!(pixel(&rendered, 16, 16), [24, 224, 64, 255]);

        let mut background_only = Scene::default();
        material
            .paint(
                &mut background_only,
                bounds,
                (32, 32),
                Color::rgba(0, 0, 0, 0),
                1.0,
            )
            .unwrap();
        let rendered_background = render_scene(&background_only);
        let background_left = pixel(&rendered_background, 4, 4);
        assert!(i16::from(background_left[0]) > i16::from(background_left[2]) + 30);
        assert_eq!(material.cached_image_size(), Some((32, 32)));

        let mut tinted = Scene::default();
        material
            .paint_with_child(
                &mut tinted,
                bounds,
                (32, 32),
                Color::rgb(255, 0, 255),
                0.5,
                |scene, _| {
                    scene.fill_rect(Rect::new(12.0, 12.0, 20.0, 20.0), 0.0, CHILD);
                },
            )
            .unwrap();
        let rendered_tinted = render_scene(&tinted);
        let corner = pixel(&rendered_tinted, 4, 4);
        assert_eq!((corner[0], corner[1], corner[2]), (255, 0, 255));
        assert!((126..=129).contains(&corner[3]));
        assert_eq!(pixel(&rendered_tinted, 16, 16), [24, 224, 64, 255]);
    }

    #[test]
    fn source_replacement_release_and_clear_invalidate_derived_images() {
        let mut material = WindowsBackdropMaterial::new();
        material
            .update_authorized_image(Some(&color_blocks(RED, BLUE)))
            .unwrap();
        let paint = |material: &WindowsBackdropMaterial| {
            let mut scene = Scene::default();
            material
                .paint(
                    &mut scene,
                    Rect::new(0.0, 0.0, 32.0, 32.0),
                    (32, 32),
                    Color::rgba(0, 0, 0, 0),
                    1.0,
                )
                .unwrap();
            render_scene(&scene)
        };
        let first = paint(&material);
        let first_left = pixel(&first, 4, 4);
        assert!(i16::from(first_left[0]) > i16::from(first_left[2]) + 30);
        assert_eq!(material.cached_image_size(), Some((32, 32)));

        material.release_cache();
        assert_eq!(material.cached_image_size(), None);
        assert!(material.has_source());
        let released = paint(&material);
        assert_eq!(released.rgba, first.rgba);
        assert_eq!(material.cached_image_size(), Some((32, 32)));

        material
            .set_authorized_image(&color_blocks(BLUE, RED))
            .unwrap();
        assert_eq!(material.cached_image_size(), None);
        let changed = paint(&material);
        let changed_left = pixel(&changed, 4, 4);
        assert!(i16::from(changed_left[2]) > i16::from(changed_left[0]) + 30);
        assert_ne!(changed.rgba, first.rgba);

        let mut invalid = color_blocks(RED, BLUE);
        invalid.rgba.pop();
        assert_eq!(
            material.set_authorized_image(&invalid),
            Err(SoftwareBackdropError::InvalidSource),
        );
        assert!(material.has_source());
        assert_eq!(material.cached_image_size(), Some((32, 32)));
        let retained = paint(&material);
        assert_eq!(retained.rgba, changed.rgba);

        material.update_authorized_image(None).unwrap();
        assert!(!material.has_source());
        assert_eq!(material.prepared_size(), None);
        assert_eq!(material.cached_image_size(), None);
        let mut fallback = Scene::default();
        material
            .paint_with_child(
                &mut fallback,
                Rect::new(0.0, 0.0, 32.0, 32.0),
                (32, 32),
                Color::rgba(0, 0, 0, 0),
                1.0,
                |scene, _| {
                    scene.fill_rect(Rect::new(0.0, 0.0, 32.0, 32.0), 0.0, CHILD);
                },
            )
            .unwrap();
        assert_eq!(pixel(&render_scene(&fallback), 4, 4), [24, 224, 64, 255]);
    }
}

fn gaussian_blur(source: &[[f32; 4]], width: u32, height: u32, sigma: f32) -> Vec<[f32; 4]> {
    let radius = (sigma * 3.0).ceil() as i32;
    let mut weights: Vec<f32> = (-radius..=radius)
        .map(|offset| (-(offset as f32).powi(2) / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum: f32 = weights.iter().sum();
    for weight in &mut weights {
        *weight /= sum;
    }
    let mut horizontal = vec![[0.0; 4]; source.len()];
    let mut result = vec![[0.0; 4]; source.len()];
    for y in 0..height {
        for x in 0..width {
            let index = y as usize * width as usize + x as usize;
            for (i, weight) in weights.iter().enumerate() {
                let sx = (x as i64 + i as i64 - i64::from(radius)).clamp(0, i64::from(width - 1))
                    as usize;
                let sample = source[y as usize * width as usize + sx];
                for c in 0..4 {
                    horizontal[index][c] += sample[c] * weight;
                }
            }
        }
    }
    for y in 0..height {
        for x in 0..width {
            let index = y as usize * width as usize + x as usize;
            for (i, weight) in weights.iter().enumerate() {
                let sy = (y as i64 + i as i64 - i64::from(radius)).clamp(0, i64::from(height - 1))
                    as usize;
                let sample = horizontal[sy * width as usize + x as usize];
                for c in 0..4 {
                    result[index][c] += sample[c] * weight;
                }
            }
        }
    }
    result
}
