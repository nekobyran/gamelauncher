//! Render against the same NativeWindow lock used to obtain the frame size.
use super::*;
use ndk::{
    hardware_buffer_format::HardwareBufferFormat,
    native_window::{NativeWindow, NativeWindowBufferLockGuard},
};

pub(super) fn configure_android_window(app: &crate::AndroidApp) -> Result<(), PlatformError> {
    let window = app
        .native_window()
        .ok_or_else(|| PlatformError("Android native window is unavailable after resume".into()))?;
    window
        .set_buffers_geometry(0, 0, Some(HardwareBufferFormat::R8G8B8A8_UNORM))
        .map_err(|error| PlatformError(format!("Android surface configuration failed: {error}")))
}

/// Only CPU renderers acquire a native lock. Android permits one producer per
/// BufferQueue. Even one CPU lock would prevent direct GPU presentation.
pub(super) fn frame_target<'a>(
    _renderer: &Renderer,
    surface: &'a NativeWindow,
) -> Result<
    (
        winit::dpi::PhysicalSize<u32>,
        Option<NativeWindowBufferLockGuard<'a>>,
    ),
    PlatformError,
> {
    #[cfg(gpu_surface)]
    if matches!(_renderer, Renderer::GpuSurface(_)) {
        let size = winit::dpi::PhysicalSize::new(
            surface.width().max(0) as u32,
            surface.height().max(0) as u32,
        );
        return Ok((size, None));
    }
    let buffer = surface
        .lock(None)
        .map_err(|error| PlatformError(format!("Android surface lock failed: {error}")))?;
    let size = winit::dpi::PhysicalSize::new(buffer.width() as u32, buffer.height() as u32);
    Ok((size, Some(buffer)))
}

pub(super) fn render_android_surface(
    state: &mut WindowState,
    scene: &Scene,
    buffer: Option<NativeWindowBufferLockGuard<'_>>,
    scale: f64,
) -> Result<(), PlatformError> {
    let mut buffer = buffer.ok_or_else(|| PlatformError("No Android software buffer".into()))?;
    if !matches!(
        buffer.format(),
        HardwareBufferFormat::R8G8B8A8_UNORM | HardwareBufferFormat::R8G8B8X8_UNORM
    ) {
        return Err(PlatformError(format!(
            "unsupported Android surface format {:?}",
            buffer.format()
        )));
    }
    let width = buffer.width() as u32;
    let height = buffer.height() as u32;
    let stride = buffer.stride();
    match &mut state.renderer {
        Renderer::Cpu(renderer) => {
            let bytes = buffer.bytes().ok_or_else(|| {
                PlatformError("Android surface has no writable pixel layout".into())
            })?;
            renderer
                .render_opaque_rgba_surface(bytes, stride, scene, width, height, scale)
                .map_err(|e| PlatformError(e.to_string()))
        }
        #[cfg(gpu_surface)]
        Renderer::GpuSurface(_) => unreachable!("direct surfaces bypass the software buffer"),
        #[cfg(feature = "native-skia")]
        Renderer::Skia(_) => {
            render_pixels(state, scene, width, height, scale)?;
            copy_android_pixels(&mut buffer, &state.frame)
        }
    }
}

#[cfg(feature = "native-skia")]
fn copy_android_pixels(
    buffer: &mut NativeWindowBufferLockGuard<'_>,
    image: &PixelBuffer,
) -> Result<(), PlatformError> {
    let rows = buffer
        .lines()
        .ok_or_else(|| PlatformError("Android surface has no writable pixel layout".into()))?;
    for (output, rgba) in rows.zip(image.rgba.chunks_exact(image.width as usize * 4)) {
        let output = output
            .get_mut(..rgba.len())
            .ok_or_else(|| PlatformError("Android surface row is shorter than the frame".into()))?;
        ui_render::straight_rgba_to_premultiplied_opaque_rgba_uninit(rgba, output);
    }
    Ok(())
}
