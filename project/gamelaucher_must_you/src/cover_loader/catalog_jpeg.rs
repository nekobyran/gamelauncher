//! Flutter Image.network(cacheWidth) and BoxFit.cover for opaque catalog JPEGs.
//! See flutter/engine/src/flutter/lib/ui/painting/image_decoder_skia.cc and
//! flutter/packages/flutter/lib/src/painting/decoration_image.dart.
use super::CoverPreview;
use skia_safe as skia;

pub(super) fn decode(bytes: &[u8], width: u16) -> Result<CoverPreview, String> {
    let mut codec = skia::Codec::from_data(skia::Data::new_copy(bytes))
        .ok_or_else(|| "无法读取封面的 JPEG 编码。".to_owned())?;
    let source = codec.dimensions();
    let cache_width = i32::from(width).min(source.width);
    // dart:ui ImageDescriptor.instantiateCodec derives a missing height
    // using targetWidth ~/ (width / height), not the nearest integer.
    let aspect = f64::from(source.width) / f64::from(source.height);
    let cache_height = ((f64::from(cache_width) / aspect) as i32).max(1);
    let desired =
        (cache_width as f32 / source.width as f32).max(cache_height as f32 / source.height as f32);
    let decoded = codec.get_scaled_dimensions(desired);
    let info = |size: skia::ISize| {
        skia::ImageInfo::new(
            size,
            skia::ColorType::RGBA8888,
            skia::AlphaType::Opaque,
            skia::ColorSpace::new_srgb(),
        )
    };
    let decoded_info = info(decoded);
    let mut pixels = vec![0; decoded_info.compute_min_byte_size()];
    let result = codec.get_pixels_with_options(
        &decoded_info,
        &mut pixels,
        decoded_info.min_row_bytes(),
        None,
    );
    if result != skia::CodecResult::Success {
        return Err(format!(
            "解码资源封面失败。{}",
            skia::codec::result_to_string(result)
        ));
    }

    let target = skia::ISize::new(cache_width, cache_height);
    if decoded != target {
        let image = skia::images::raster_from_data(
            &decoded_info,
            skia::Data::new_copy(&pixels),
            decoded_info.min_row_bytes(),
        )
        .ok_or_else(|| "无法创建封面位图。".to_owned())?;
        let target_info = info(target);
        pixels.resize(target_info.compute_min_byte_size(), 0);
        #[cfg(windows)]
        {
            // ImageDecoderImpeller uses a linear framebuffer blit before
            // BoxFit.cover samples the cache-sized texture a second time.
            let canvas = skia::Canvas::from_raster_direct(&target_info, &mut pixels, None, None)
                .ok_or_else(|| "无法分配封面预览。".to_owned())?;
            let bounds = rustui::render::Rect::new(
                0.0,
                0.0,
                f64::from(cache_width),
                f64::from(cache_height),
            );
            rustui::render::draw_linear_image(&canvas, &image, bounds)
                .map_err(|error| format!("封面缩放失败。{error}"))?;
        }
        #[cfg(not(windows))]
        {
            let linear =
                skia::SamplingOptions::new(skia::FilterMode::Linear, skia::MipmapMode::None);
            let pixmap = skia::Pixmap::new(&target_info, &mut pixels, target_info.min_row_bytes())
                .ok_or_else(|| "无法分配封面预览。".to_owned())?;
            if !image.scale_pixels(&pixmap, linear, skia::image::CachingHint::Disallow) {
                return Err("无法将封面缩放到卡片宽度。".to_owned());
            }
        }
    }
    // cacheWidth rounds the requested pixel width up. BoxFit.cover must use
    // the actual layout extent instead, including fractional grid columns.
    Ok(CoverPreview {
        width: cache_width as u16,
        height: u16::try_from(cache_height).map_err(|_| "封面预览高度超出范围。")?,
        rgba: pixels.into(),
    })
}
