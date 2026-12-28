//! The NDK supplies a locked buffer with a possibly padded row pitch.
//! Keep scene geometry in visible pixels and use the pitch only for storage.
use super::*;
use std::mem::MaybeUninit;

impl CpuCache {
    pub(super) fn capture_into(
        &mut self,
        target: &mut [u8],
        rows: std::ops::Range<u16>,
        continue_existing: bool,
    ) -> Result<(), RenderError> {
        let profile = bands::retain_trace_enabled();
        let started = profile.then(Instant::now);
        self.context.flush();
        let flushed = profile.then(Instant::now);
        let height = rows.end - rows.start;
        let pitch = u16::try_from(target.len() / (usize::from(height) * 4))
            .map_err(|_| RenderError::InvalidDimensions)?;
        let pixmap = PixmapMut::new(pitch, height, target).ok_or(RenderError::InvalidImage)?;
        let mut settings = vello_cpu::RasterizerSettings {
            offset: (0, -i32::from(rows.start)),
            ..Default::default()
        };
        // The strided window is already initialized to transparent. Avoid
        // Vello's extra whole-target clear when it detects trailing padding.
        if continue_existing || pitch != self.width {
            settings.target_init = TargetInit::SrcOver;
        }
        self.context
            .render_with(pixmap, &mut self.resources, settings);
        if let (Some(started), Some(flushed)) = (started, flushed) {
            let finished = Instant::now();
            eprintln!(
                "rustui raster detail flush_us={} render_us={} rows={}..{}",
                flushed.saturating_duration_since(started).as_micros(),
                finished.saturating_duration_since(flushed).as_micros(),
                rows.start,
                rows.end,
            );
        }
        Ok(())
    }
}

impl CpuRenderer {
    /// Render to an opaque RGBA/RGBX window in place. The stride is in pixels.
    /// Each lock may return different storage. No previous buffer is assumed.
    pub fn render_opaque_rgba_surface(
        &mut self,
        output: &mut [MaybeUninit<u8>],
        stride: usize,
        scene: &Scene,
        width: u32,
        height: u32,
        scale: f64,
    ) -> Result<(), RenderError> {
        let (w, h) = dimensions(width, height)?;
        validate_scale(scale)?;
        if stride < usize::from(w) || stride > usize::from(u16::MAX) {
            return Err(RenderError::InvalidDimensions);
        }
        let row = stride * 4;
        if row.checked_mul(usize::from(h)) != Some(output.len()) {
            return Err(RenderError::InvalidImage);
        }
        // Vello accepts initialized slices. Never borrow an NDK buffer as
        // initialized bytes before writing all of it, including row padding.
        output.fill(MaybeUninit::new(0));
        // SAFETY: fill above initialized every element with a valid u8.
        let pixels = unsafe { output.assume_init_mut() };
        self.rasterize_surface(pixels, scene, w, h, scale, 0..h)?;
        let viewport = Rect::new(0., 0., f64::from(w) / scale, f64::from(h) / scale);
        if !opaque_after_replay(scene, viewport) {
            for line in pixels.chunks_exact_mut(row) {
                make_opaque(&mut line[..usize::from(w) * 4]);
            }
        }
        Ok(())
    }
}

// Source-over cannot decrease an opaque destination's alpha. The CPU
// painter's destination-in fade is the exception. Examine the display list
// rather than reading every pixel back from a write-mostly native window.
fn opaque_after_replay(scene: &Scene, viewport: Rect) -> bool {
    use crate::scene::GradientBlend;
    scene.opaque_base(viewport).is_some_and(|(_, rest)| {
        !rest.iter().any(|command| {
            matches!(
                command,
                Command::LinearGradient(.., GradientBlend::AlphaMask)
            )
        })
    })
}

// Opaque spans already have the exact target representation. Only translucent
// spans need the old straight-alpha round trip to preserve byte-exact edges.
fn make_opaque(line: &mut [u8]) {
    for span in line.chunks_mut(512) {
        let alpha = span
            .as_chunks::<4>()
            .0
            .iter()
            .fold(255u8, |a, pixel| a & pixel[3]);
        if alpha == 255 {
            continue;
        }
        vello_common::pixmap::unpremultiply_rgba8(span);
        for [r, g, b, a] in span.as_chunks_mut::<4>().0 {
            if *a != 255 {
                let convert = |x: u8| (u16::from(x) * u16::from(*a) / 255) as u8;
                *r = convert(*r);
                *g = convert(*g);
                *b = convert(*b);
                *a = 255;
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../test/longterm/android_surface_bytes.rs"]
mod android_surface_bytes;
