//! Use the original Android resource ids, including renamed release resources.
//! PE resource lookup uses Systemcluster/editpe (BSD-2-Clause).
use anyhow::{Context, Result, ensure};
use editpe::{
    Image, ResourceEntryName, ResourceTable,
    constants::{RT_GROUP_ICON, RT_ICON},
};
use image::{DynamicImage, ImageDecoder, ImageFormat, RgbaImage, imageops};
use std::{collections::HashSet, fs::File, io::Cursor, path::Path};
use zip::ZipArchive;

fn resource<'a>(table: &'a ResourceTable, key: &ResourceEntryName) -> Option<&'a [u8]> {
    let languages = table.get(key)?.as_table()?;
    Some(
        languages
            .get(*languages.entries().first()?)?
            .as_data()?
            .data(),
    )
}

fn executable_icon(exe: &Path) -> Result<DynamicImage> {
    let pe = Image::parse_file(exe)?;
    let resources = pe
        .resource_directory()
        .context("启动程序没有资源表")?
        .root();
    let groups = resources
        .get(ResourceEntryName::ID(RT_GROUP_ICON as u32))
        .and_then(|e| e.as_table())
        .context("启动程序没有图标组")?;
    let group = groups
        .entries()
        .first()
        .copied()
        .and_then(|k| resource(groups, k))
        .context("启动图标组为空")?;
    let icons = resources
        .get(ResourceEntryName::ID(RT_ICON as u32))
        .and_then(|e| e.as_table())
        .context("启动程序没有图标资源")?;
    let mut ico = vec![0u8, 0, 1, 0, 0, 0];
    let mut data = Vec::new();
    let mut count = 0u16;
    for entry in group.get(6..).context("图标组缺少头部")?.chunks_exact(14) {
        let key = ResourceEntryName::ID(u16::from_le_bytes([entry[12], entry[13]]) as u32);
        let Some(bytes) = resource(icons, &key) else {
            continue;
        };
        ico.extend_from_slice(&entry[..8]);
        ico.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        ico.extend_from_slice(&(data.len() as u32).to_le_bytes());
        data.extend_from_slice(bytes);
        count += 1;
    }
    ensure!(count > 0, "图标组无可读取的图像");
    ico[4..6].copy_from_slice(&count.to_le_bytes());
    let start = ico.len() as u32;
    for entry in ico[6..].chunks_exact_mut(16) {
        let pos = u32::from_le_bytes(entry[12..16].try_into()?);
        entry[12..16].copy_from_slice(&(start + pos).to_le_bytes());
    }
    ico.extend(data);
    Ok(image::load_from_memory_with_format(&ico, ImageFormat::Ico)?)
}

pub(super) struct Icon {
    pub image: Option<DynamicImage>,
    pub mode: &'static str,
    pub fallback: Option<String>,
}

impl Icon {
    pub fn load(custom: Option<&str>, start: Option<&Path>) -> Result<Self> {
        if let Some(path) = custom.filter(|p| !p.is_empty()).map(Path::new) {
            let metadata = path.symlink_metadata()?;
            ensure!(metadata.is_file(), "图标必须为普通文件");
            if path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
            {
                return Ok(Self {
                    image: Some(executable_icon(path)?),
                    mode: "custom",
                    fallback: None,
                });
            }
            ensure!(
                (1..=32 * 1024 * 1024).contains(&metadata.len()),
                "图标为空或超过 32 MiB"
            );
            let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(4096);
            limits.max_image_height = Some(4096);
            reader.limits(limits);
            let decoder = reader.into_decoder()?;
            let (width, height) = decoder.dimensions();
            ensure!(
                u64::from(width) * u64::from(height) <= 4194304,
                "图标像素数超过 4194304"
            );
            return Ok(Self {
                image: Some(DynamicImage::from_decoder(decoder).context("不能解码自选图标")?),
                mode: "custom",
                fallback: None,
            });
        }
        let fallback = if let Some(exe) = start {
            match executable_icon(exe) {
                Ok(icon) => {
                    return Ok(Self {
                        image: Some(icon),
                        mode: "selected-exe",
                        fallback: None,
                    });
                }
                Err(error) => Some(error.to_string()),
            }
        } else {
            None
        };
        Ok(Self {
            image: None,
            mode: "template-default",
            fallback,
        })
    }
}

/// The thin Flutter host has five traditional drawables and five adaptive
/// foregrounds. AAPT renames them, so use the original pixels in the APK, as
/// AndroidApkIconPatcher does, without relying on release-specific filenames.
pub(super) fn flutter_targets(
    apk: &mut ZipArchive<File>,
    legacy: &mut HashSet<String>,
) -> Result<HashSet<String>> {
    let mut templates = Vec::new();
    for density in ["mdpi", "hdpi", "xhdpi", "xxhdpi", "xxxhdpi"] {
        for suffix in ["", "_foreground"] {
            let path = format!(
                "assets/flutter_assets/assets/icons/package_template/mipmap-{density}-ic_launcher{suffix}.png"
            );
            let data = super::read_entry(apk, &path)?;
            let image = image::load_from_memory_with_format(&data, ImageFormat::Png)?.into_rgba8();
            templates.push((image, !suffix.is_empty()));
        }
    }
    let mut foregrounds = HashSet::new();
    let candidates: Vec<String> = apk
        .file_names()
        .filter(|p| p.starts_with("res/") && p.ends_with(".png"))
        .map(str::to_owned)
        .collect();
    for path in candidates {
        let bytes = super::read_entry(apk, &path)?;
        let size = image::ImageReader::with_format(Cursor::new(&bytes), ImageFormat::Png)
            .into_dimensions()?;
        if !templates
            .iter()
            .any(|(image, _)| image.dimensions() == size)
        {
            continue;
        }
        let pixels = image::load_from_memory_with_format(&bytes, ImageFormat::Png)?.into_rgba8();
        if let Some(i) = templates.iter().position(|(image, _)| image == &pixels) {
            if templates.swap_remove(i).1 {
                foregrounds.insert(path);
            } else {
                legacy.insert(path);
            }
        }
        if templates.is_empty() {
            break;
        }
    }
    ensure!(
        templates.is_empty() && legacy.len() == 5 && foregrounds.len() == 5,
        "Flutter 打包壳的启动图标或自适应前景不完整"
    );
    Ok(foregrounds)
}

pub(super) fn render(icon: &DynamicImage, original: &[u8], foreground: bool) -> Result<Vec<u8>> {
    let (w, h) = image::ImageReader::with_format(Cursor::new(original), ImageFormat::Png)
        .into_dimensions()?;
    ensure!(
        (1..=4096).contains(&w) && (1..=4096).contains(&h),
        "模板图标尺寸无效"
    );
    let safe = (w.min(h) as f32 * if foreground { 0.62 } else { 0.90 })
        .round()
        .max(1.0) as u32;
    let mut src = icon
        .resize_to_fill(safe, safe, imageops::FilterType::CatmullRom)
        .to_rgba8();
    let radius = safe as f32 * 0.2;
    for (x, y, pixel) in src.enumerate_pixels_mut() {
        let dx = (radius - x.min(safe - 1 - x) as f32 - 0.5).max(0.0);
        let dy = (radius - y.min(safe - 1 - y) as f32 - 0.5).max(0.0);
        let coverage = (radius + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
        pixel.0[3] = (pixel.0[3] as f32 * coverage).round() as u8;
    }
    let mut canvas = RgbaImage::new(w, h);
    imageops::overlay(
        &mut canvas,
        &src,
        ((w - safe) / 2) as i64,
        ((h - safe) / 2) as i64,
    );
    let mut png = Cursor::new(Vec::new());
    canvas.write_to(&mut png, ImageFormat::Png)?;
    Ok(png.into_inner())
}
