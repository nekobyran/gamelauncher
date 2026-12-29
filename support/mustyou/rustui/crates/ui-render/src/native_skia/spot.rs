//! Keep the last material shadow while the user edits or scrolls the dialog.
use super::{NativeSkiaError, Path, precise_src_over, skia, to_skia_primitive_path};

#[derive(Default)]
pub(super) struct SpotCache(Option<Spot>);

struct Spot {
    path: Path,
    transform: skia::Matrix,
    z: f32,
    alpha: u8,
    image: skia::Image,
    origin: skia::Point,
}

impl SpotCache {
    pub(super) fn clear(&mut self) {
        self.0 = None;
    }

    pub(super) fn draw(
        &mut self,
        canvas: &skia::Canvas,
        path: &Path,
        elevation: f32,
        alpha: u8,
        dpr: f32,
    ) -> Result<bool, NativeSkiaError> {
        let transform = canvas.local_to_device_as_3x3();
        if !transform.is_scale_translate() || transform.scale_y() != dpr {
            return Ok(false);
        }
        let z = elevation * dpr;
        let root_three = 3.0_f32.sqrt();
        let sigma = z / root_three + 0.5;
        let sigma = sigma * (1.0 - 0.0034 * sigma + 0.0000034 * sigma * sigma);
        let radius = ((sigma - 0.5) * root_three).round() as i32;
        if sigma > 4.0 || radius < 1 {
            return Ok(false);
        }

        if !self.0.as_ref().is_some_and(|entry| {
            entry.z == z
                && entry.alpha == alpha
                && entry.path == *path
                && entry.transform == transform
        }) {
            let outline = to_skia_primitive_path(path);
            let rect = transform.map_rect(outline.bounds()).0;
            let pad = radius as f32;
            let origin = skia::Point::new((rect.left - pad).floor(), (rect.top + z - pad).floor());
            let width = (rect.right + pad - origin.x).ceil() as i32;
            let height = (rect.bottom + z + pad - origin.y).ceil() as i32;
            let info = skia::ImageInfo::new_a8((width, height));
            let mut mask = vec![0; info.compute_min_byte_size()];
            {
                let target = skia::Canvas::from_raster_direct(&info, &mut mask, None, None)
                    .ok_or(NativeSkiaError::RasterCanvas)?;
                target.translate((-origin.x, z - origin.y));
                target.concat(&transform);
                let mut ink = skia::Paint::default();
                ink.set_anti_alias(true);
                ink.set_alpha_f(f32::from(alpha) / 1020.0);
                target.draw_path(&outline, &ink);
            }
            blur_mask(&mut mask, width as usize, height as usize, radius, sigma);
            let image = skia::images::raster_from_data(
                &info,
                skia::Data::new_copy(&mask),
                info.min_row_bytes(),
            )
            .ok_or(NativeSkiaError::Image)?;
            self.0 = Some(Spot {
                path: path.clone(),
                transform,
                z,
                alpha,
                origin,
                image,
            });
        }
        let entry = self.0.as_ref().expect("spot was just rendered");
        let mut paint = skia::Paint::default();
        paint.set_blender(precise_src_over().map_err(NativeSkiaError::Shader)?);
        canvas.save();
        canvas.reset_matrix();
        canvas.draw_image(&entry.image, entry.origin, Some(&paint));
        canvas.restore();
        Ok(true)
    }
}

// Impeller draws a single translated spot. For black ink the tonal mapping
// is simply one quarter of the occluder's opacity. Its light ratio is 800 /
// 600 in integer arithmetic. Use the native-size kernel only before the
// Impeller downsample threshold, leaving larger shadows to Skia.
// https://github.com/flutter/flutter/blob/master/engine/src/flutter/impeller/display_list/dl_dispatcher.cc
// https://github.com/flutter/flutter/blob/master/engine/src/flutter/impeller/entity/contents/filters/gaussian_blur_filter_contents.cc
fn blur_mask(mask: &mut [u8], width: usize, height: usize, radius: i32, sigma: f32) {
    let weights: Vec<_> = (-radius..=radius)
        .map(|x| (-0.5 * (x * x) as f32 / (sigma * sigma)).exp())
        .collect();
    let mut scratch = vec![0; mask.len()];
    blur_transposed(mask, &mut scratch, width, height, &weights);
    blur_transposed(&scratch, mask, height, width, &weights);
}

// Both passes read contiguous samples. Long straight edges produce identical
// scanlines, so filter each repeated row once rather than convolving the body.
fn blur_transposed(src: &[u8], dst: &mut [u8], w: usize, h: usize, weights: &[f32]) {
    let radius = weights.len() / 2;
    let gain = weights.iter().sum::<f32>().recip();
    let mut samples = vec![0; w + 2 * radius];
    let mut filtered = vec![0; w];
    for (y, row) in src.chunks_exact(w).enumerate() {
        if row != &samples[radius..radius + w] {
            samples[radius..radius + w].copy_from_slice(row);
            for (value, window) in filtered.iter_mut().zip(samples.windows(weights.len())) {
                let sum = window
                    .iter()
                    .zip(weights)
                    .fold(0.0, |sum, (&a, &weight)| sum + f32::from(a) * weight);
                *value = (sum * gain).round() as u8;
            }
        }
        for (x, &value) in filtered.iter().enumerate() {
            dst[x * h + y] = value;
        }
    }
}
