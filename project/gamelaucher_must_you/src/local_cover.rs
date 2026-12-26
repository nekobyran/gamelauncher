//! Imports user-selected local artwork into application-owned PNG storage.
//!
//! Flutter's `GameCoverImporter` decodes the chosen image, bounds the stored
//! dimensions to 1024, writes PNG and names it by the PNG content digest.
//! Raster covers on the home page can then keep a stable path even when the
//! picker selected a temporary or removable file.

use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
};

use image::{DynamicImage, ImageFormat};
use sha2::{Digest, Sha256};

const MAX_SOURCE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_STORED_DIMENSION: u32 = 1024;

pub fn import_local_cover(source: &Path, covers_directory: &Path) -> Result<String, String> {
    let metadata = fs::metadata(source).map_err(|error| format!("所选封面无法读取：{error}"))?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_SOURCE_BYTES {
        return Err("所选封面无法读取".into());
    }
    let bytes = fs::read(source).map_err(|error| format!("所选封面无法读取：{error}"))?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_SOURCE_BYTES {
        return Err("所选封面无法读取".into());
    }
    let decoded =
        image::load_from_memory(&bytes).map_err(|error| format!("所选封面无法读取：{error}"))?;
    if decoded.width() == 0 || decoded.height() == 0 {
        return Err("所选封面无法读取".into());
    }
    let prepared = bounded_image(decoded);
    let mut png = Cursor::new(Vec::new());
    prepared
        .write_to(&mut png, ImageFormat::Png)
        .map_err(|error| format!("封面编码失败：{error}"))?;
    let png = png.into_inner();
    let digest = Sha256::digest(&png);
    let mut hash = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hash, "{byte:02x}");
    }
    let output = covers_directory.join(format!("custom_{hash}.png"));
    if output.is_file() {
        return output
            .canonicalize()
            .unwrap_or(output)
            .to_str()
            .map(str::to_owned)
            .ok_or_else(|| "封面路径不是有效 UTF-8".to_owned());
    }
    fs::create_dir_all(covers_directory).map_err(|error| format!("封面目录创建失败：{error}"))?;
    let temporary = covers_directory.join(format!("custom_{hash}.png.tmp-{}", std::process::id()));
    fs::write(&temporary, png).map_err(|error| format!("封面写入失败：{error}"))?;
    if let Err(error) = fs::rename(&temporary, &output) {
        let _ = fs::remove_file(&temporary);
        if !output.is_file() {
            return Err(format!("封面写入失败：{error}"));
        }
    }
    Ok(output
        .canonicalize()
        .unwrap_or(output)
        .to_str()
        .map(str::to_owned)
        .ok_or_else(|| "封面路径不是有效 UTF-8".to_owned())?)
}

pub fn covers_directory_for_app_data(app_data: &Path) -> PathBuf {
    app_data.join("covers")
}

fn bounded_image(decoded: DynamicImage) -> DynamicImage {
    let width = decoded.width();
    let height = decoded.height();
    if width <= MAX_STORED_DIMENSION && height <= MAX_STORED_DIMENSION {
        return decoded;
    }
    let scale = MAX_STORED_DIMENSION as f64 / f64::from(width.max(height));
    let target_width = ((f64::from(width) * scale).round() as u32).clamp(1, MAX_STORED_DIMENSION);
    let target_height = ((f64::from(height) * scale).round() as u32).clamp(1, MAX_STORED_DIMENSION);
    decoded.resize_exact(
        target_width,
        target_height,
        image::imageops::FilterType::Triangle,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn temporary_root(label: &str) -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "must-you-local-cover-{label}-{}-{nonce}",
            std::process::id()
        ))
    }

    #[test]
    fn imported_cover_is_bounded_png_with_a_stable_application_path() {
        let root = temporary_root("import");
        fs::create_dir_all(&root).expect("temp root");
        let source = root.join("wide.png");
        let image = RgbaImage::from_pixel(2048, 128, Rgba([12, 34, 56, 255]));
        image.save(&source).expect("write source");
        let covers = root.join("covers");
        let first = import_local_cover(&source, &covers).expect("import cover");
        let second = import_local_cover(&source, &covers).expect("reuse cover");
        assert_eq!(first, second);
        let stored = image::open(&first).expect("open stored PNG");
        assert_eq!((stored.width(), stored.height()), (1024, 64));
        assert!(first.ends_with(".png"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn unreadable_or_non_image_cover_is_rejected() {
        let root = temporary_root("reject");
        fs::create_dir_all(&root).expect("temp root");
        let source = root.join("broken.png");
        fs::write(&source, b"not an image").expect("write source");
        assert!(import_local_cover(&source, &root.join("covers")).is_err());
        assert!(import_local_cover(&root.join("missing.png"), &root.join("covers")).is_err());
        let _ = fs::remove_dir_all(root);
    }
}
