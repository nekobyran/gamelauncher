//! A persistent straight-alpha RGBA buffer for browser Canvas and image hosts.
//! The renderer compares against the last successfully presented scene. The
//! consumer uploads only the returned rows before the next mutation.
use crate::{CpuRenderer, RenderError, Scene};
use std::ops::Range;

#[derive(Default)]
pub struct CanvasSurface {
    pixels: Vec<u8>,
    size: Option<(u32, u32, f64)>,
    dirty: Range<u16>,
}

impl CanvasSurface {
    pub fn present(
        &mut self,
        renderer: &mut CpuRenderer,
        scene: Scene,
        width: u32,
        height: u32,
        scale: f64,
    ) -> Result<(), RenderError> {
        let size = (width, height, scale);
        let retained = self.size.take() == Some(size);
        self.dirty = renderer.render_retained_rgba_surface(
            &mut self.pixels,
            scene,
            width,
            height,
            scale,
            retained,
        )?;
        self.size = Some(size);
        Ok(())
    }

    pub fn invalidate(&mut self) {
        self.size = None;
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn dirty_rows(&self) -> Range<u32> {
        u32::from(self.dirty.start)..u32::from(self.dirty.end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Affine, Color, Rect};
    use std::sync::Arc;

    #[test]
    fn clipped_list_and_shared_images_match_full_frames() {
        let mut renderer = CpuRenderer::new();
        let mut reference = CpuRenderer::new();
        let mut surface = CanvasSurface::default();
        let blue: Arc<[u8]> = [8, 44, 220, 255].into();
        let red: Arc<[u8]> = [240, 32, 0, 200].into();
        for scale in [1., 2.] {
            for (frame, count) in [2, 3, 2, 2, 2, 3].into_iter().enumerate() {
                let mut scene = Scene::default();
                scene.fill_rect(Rect::new(0., 0., 64., 96.), 0., Color::rgb(248, 247, 254));
                let logo = renderer.shared_image(1, 1, if frame >= 4 { &red } else { &blue }).unwrap();
                scene.draw_image(logo, Rect::new(2., 5., 14., 17.));
                scene.push_transform(Affine::translate((4.25, 33.5)));
                scene.push_clip(Rect::new(0., 0., 52., 27.5));
                for i in 0..count {
                    let y = f64::from(i) * 13. - f64::from(count - 2) * 4.;
                    scene.fill_rect(Rect::new(1., y, 57., y + 11.), 2., Color::rgb(60, 64, 73));
                }
                scene.pop_clip();
                scene.pop_transform();
                scene.fill_rect(Rect::new(0., 84., 60., 92.), 0.,
                    if frame == 5 { Color::rgb(1, 0, 2) } else { Color::rgb(3, 6, 9) });
                let (w, h) = ((64. * scale) as u32, (96. * scale) as u32);
                let fresh = reference.render(&scene, w, h, scale).unwrap();
                surface.present(&mut renderer, scene, w, h, scale).unwrap();
                let rows = surface.dirty_rows();
                assert!(surface.pixels() == fresh.rgba, "stale pixels in frame {frame} at {scale}x");
                match frame {
                    0 => assert_eq!(rows, 0..h),
                    1 | 2 => assert!(rows.start > 0 && rows.end < h && !rows.is_empty()),
                    3 => assert!(rows.is_empty()),
                    4 => assert!(rows.end < h / 2),
                    5 => assert_eq!(rows, 0..h),
                    _ => unreachable!(),
                }
            }
        }
    }
}
