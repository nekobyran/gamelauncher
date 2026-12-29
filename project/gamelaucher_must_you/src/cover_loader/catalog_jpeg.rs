//! Flutter Image.network(cacheWidth) and BoxFit.cover for opaque catalog JPEGs.
//! See flutter/engine/src/flutter/lib/ui/painting/image_decoder_skia.cc and
//! flutter/packages/flutter/lib/src/painting/decoration_image.dart.
use image::RgbaImage;
use skia_safe as skia;

pub(super) fn decode(bytes: &[u8], width: u16, height: u16) -> Result<RgbaImage, String> {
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

    let raster = |info: &skia::ImageInfo, pixels: &[u8]| {
        skia::images::raster_from_data(info, skia::Data::new_copy(pixels), info.min_row_bytes())
            .ok_or_else(|| "无法创建封面位图。".to_owned())
    };
    let mut image = raster(&decoded_info, &pixels)?;
    let linear = skia::SamplingOptions::new(skia::FilterMode::Linear, skia::MipmapMode::None);
    let target = skia::ISize::new(cache_width, cache_height);
    if decoded != target {
        let target_info = info(target);
        pixels.resize(target_info.compute_min_byte_size(), 0);
        let pixmap = skia::Pixmap::new(&target_info, &mut pixels, target_info.min_row_bytes())
            .ok_or_else(|| "无法分配封面预览。".to_owned())?;
        if !image.scale_pixels(&pixmap, linear, skia::image::CachingHint::Disallow) {
            return Err("无法将封面缩放到卡片宽度。".to_owned());
        }
        image = raster(&target_info, &pixels)?;
    }
    let (w, h) = (f32::from(width), f32::from(height));
    let (iw, ih) = (cache_width as f32, cache_height as f32);
    let scale = (w / iw).max(h / ih);
    let (source_w, source_h) = (w / scale, h / scale);
    let region = skia::Rect::from_xywh(
        (iw - source_w) * 0.5,
        (ih - source_h) * 0.5,
        source_w,
        source_h,
    );
    let output = info(skia::ISize::new(i32::from(width), i32::from(height)));
    pixels.resize(output.compute_min_byte_size(), 0);
    {
        let canvas = skia::Canvas::from_raster_direct(&output, &mut pixels, None, None)
            .ok_or_else(|| "无法创建封面绘制区域。".to_owned())?;
        canvas.draw_image_rect_with_sampling_options(
            &image,
            Some((&region, skia::canvas::SrcRectConstraint::Fast)),
            skia::Rect::from_wh(w, h),
            linear,
            &skia::Paint::default(),
        );
    }
    RgbaImage::from_raw(width.into(), height.into(), pixels)
        .ok_or_else(|| "封面预览尺寸无效。".to_owned())
}
