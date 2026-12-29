//! Backend-independent logical-pixel display lists, offscreen rendering and GPU presentation.
//! Colors and exported pixels are sRGB straight-alpha RGBA8.
mod backdrop;
mod cpu;
mod canvas_surface;
mod font;
#[cfg(feature = "gpu")]
mod gpu;
#[cfg(feature = "gpu")]
mod gpu_device;
#[cfg(feature = "gpu")]
mod gpu_surface;
mod ink_sparkle;
#[cfg(all(feature = "native-skia", not(target_arch = "wasm32")))]
mod native_skia;
#[cfg(any(packed_text, web_text_assets))]
mod packed_text;
mod path;
mod pill_slider;
mod scene;
mod selection;
mod shader;
mod skia_cpu;
mod text;
#[cfg(shared_web_text)]
mod web_dictionary;
#[cfg(web_text_assets)]
pub mod web_text;

pub use cpu::{
    CpuCacheStats, CpuRenderer, PixelBuffer, RenderError, rgba_to_premultiplied_bgra,
    straight_rgba_to_premultiplied_opaque_rgba, straight_rgba_to_premultiplied_opaque_rgba_uninit,
};
pub use canvas_surface::CanvasSurface;
pub use font::Font;
#[cfg(feature = "gpu")]
pub use gpu::GpuRenderer;
#[cfg(feature = "gpu")]
pub use gpu_device::{
    GpuAdapterInfo, GpuBackend, GpuBackendAttempt, GpuDiagnostics, GpuInitTimings, SharedGpuDevice,
};
#[cfg(feature = "gpu")]
pub use gpu_surface::{GpuSurfaceRenderer, SurfaceFrame, SurfaceSkipReason};
pub use ink_sparkle::{InkSparkleUniforms, ink_sparkle_shader};
pub use kurbo::{Affine, BezPath, Point, Rect, RoundedRect, Shape, Size};
#[cfg(all(feature = "native-skia", not(target_arch = "wasm32")))]
pub use native_skia::{NativeSkiaError, NativeSkiaRenderer};
#[cfg(all(windows, feature = "native-skia"))]
pub use native_skia::draw_linear_image;
pub use path::{Path, PathElement};
pub use pill_slider::{PillSlider, SliderColors};
pub use scene::{Color, Image, Scene};
pub use selection::{ParagraphLayout, ParagraphSelection, SelectionMotion};
pub use shader::{FragmentShader, Shader, ShaderSource, SweepBand};
pub use skia_cpu::SkiaCpuRenderer;
pub use text::{TextDirection, TextMetrics, TextStyle, prepare_bundled_fonts};
pub use vello_cpu::Glyph;
#[cfg(feature = "gpu")]
pub use wgpu;

#[cfg(test)]
#[path = "../../../test/longterm/retained_surface.rs"]
mod retained_surface;

#[cfg(test)]
#[path = "../../../test/longterm/physical_shadow.rs"]
mod physical_shadow;

#[cfg(all(test, packed_text))]
#[path = "../../../test/longterm/native_resources.rs"]
mod native_resources;

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Shape;

    fn pixel(buffer: &PixelBuffer, x: usize, y: usize) -> [u8; 4] {
        let pos = (y * buffer.width as usize + x) * 4;
        buffer.rgba[pos..pos + 4].try_into().unwrap()
    }

    fn text_ink(buffer: &PixelBuffer) -> usize {
        (35..60)
            .flat_map(|y| (0..70).map(move |x| (x, y)))
            .filter(|&(x, y)| pixel(buffer, x, y)[0] < 240)
            .count()
    }
    pub(super) fn scene() -> Scene {
        let mut scene = Scene::default();
        scene.fill_rect(
            Rect::new(0.0, 0.0, 64.0, 48.0),
            0.0,
            Color::rgb(255, 255, 255),
        );
        scene.push_clip_path(Rect::new(0.0, 0.0, 6.0, 6.0).to_path(0.1));
        scene.fill_rect(
            Rect::new(0.0, 0.0, 12.0, 12.0),
            0.0,
            Color::rgb(220, 10, 10),
        );
        scene.pop_clip();
        scene.fill_linear_gradient(
            Rect::new(16.0, 0.0, 32.0, 12.0).to_path(0.1),
            Point::new(16.0, 0.0),
            Point::new(32.0, 12.0),
            &[(0.0, Color::rgb(255, 0, 0)), (1.0, Color::rgb(0, 0, 255))],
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
        scene.fill_rect(Rect::new(50.0, 0.0, 62.0, 10.0), 0.0, Color::rgb(0, 0, 0));
        scene.pop_opacity();
        scene.push_transform(Affine::translate((0.0, 14.0)));
        scene.fill_rect(Rect::new(0.0, 0.0, 6.0, 6.0), 0.0, Color::rgb(0, 180, 0));
        scene.pop_transform();
        let mut line = BezPath::new();
        line.move_to((12.0, 16.0));
        line.line_to((24.0, 16.0));
        scene.stroke_path_round(line, Color::rgb(0, 0, 0), 2.0);
        scene.text(
            Point::new(2.0, 23.0),
            "Rust 中文",
            12.0,
            Color::rgb(0, 0, 0),
        );
        scene.shadow(
            Rect::new(52.0, 33.0, 60.0, 41.0),
            2.0,
            1.0,
            Color::rgba(0, 0, 0, 90),
        );
        scene
    }

    #[test]
    fn renders_shared_scene_and_paragraph_metrics() {
        let mut cpu = CpuRenderer::new();
        assert!(matches!(
            cpu.register_font(Vec::new()),
            Err(RenderError::InvalidFont)
        ));
        cpu.register_font(include_bytes!("../assets/Roboto-Regular.ttf").to_vec())
            .unwrap();
        let single = cpu.measure_text("Rust rendering with words", 12.0);
        let wrapped = cpu.measure_paragraph("Rust rendering with words", 12.0, Some(45.0));
        assert!(single.width > 45.0 && wrapped.height > single.height);
        assert!(single.baseline > 0.0);
        let list = scene();
        let cpu_pixels = cpu.render(&list, 96, 72, 1.5).unwrap();
        assert_eq!(cpu_pixels, cpu.render(&list, 96, 72, 1.5).unwrap());
        assert!(text_ink(&cpu_pixels) > 0);
        assert_eq!(pixel(&cpu_pixels, 4, 4), [220, 10, 10, 255]);
        assert_eq!(pixel(&cpu_pixels, 14, 4), [255, 255, 255, 255]);
        assert_eq!(pixel(&cpu_pixels, 56, 2), [0, 100, 230, 255]);
        let output_dir = std::env::var_os("CARGO_TARGET_DIR").expect("CARGO_TARGET_DIR is set");
        let output = std::path::PathBuf::from(output_dir).join("ui-render-smoke.png");
        let encoded_png = cpu_pixels.encode_png().unwrap();
        cpu_pixels.write_png(&output).unwrap();
        assert_eq!(encoded_png, std::fs::read(&output).unwrap());
        assert!(
            std::fs::read(output)
                .unwrap()
                .starts_with(b"\x89PNG\r\n\x1a\n")
        );

        #[cfg(feature = "gpu")]
        {
            let mut gpu = GpuRenderer::new().unwrap();
            gpu.register_font(include_bytes!("../assets/Roboto-Regular.ttf").to_vec())
                .unwrap();
            let limit = gpu.max_texture_dimension();
            println!("GPU max texture dimension: {limit}");
            if limit < u32::from(u16::MAX) {
                assert!(matches!(
                    gpu.render(&list, limit + 1, 1, 1.0),
                    Err(RenderError::Gpu(_))
                ));
            }
            let gpu_pixels = gpu.render(&list, 96, 72, 1.5).unwrap();
            println!(
                "Text ink pixels: CPU {}, GPU {}",
                text_ink(&cpu_pixels),
                text_ink(&gpu_pixels)
            );
            assert!(text_ink(&gpu_pixels) > 0);
            let resized = gpu.render(&list, 64, 48, 1.0).unwrap();
            assert_eq!(pixel(&resized, 3, 3), [220, 10, 10, 255]);
            println!(
                "GPU adapter: {} ({})",
                gpu.adapter_name(),
                gpu.adapter_details()
            );
            for (x, y) in [
                (4, 4),
                (14, 4),
                (36, 9),
                (56, 2),
                (67, 13),
                (56, 13),
                (67, 2),
                (84, 6),
                (3, 24),
            ] {
                let a = pixel(&cpu_pixels, x, y);
                let b = pixel(&gpu_pixels, x, y);
                println!("({x},{y}): CPU {a:?}, GPU {b:?}");
                assert!(a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 3));
            }
        }
    }
}
