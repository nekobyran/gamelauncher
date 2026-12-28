use super::{InstallProgress, Suite, catalog};
use crate::{
    runtime_component_manager::{InstallRequest, install_component},
    runtime_components::{RuntimeComponentSource, component},
};
use image::{Rgba, RgbaImage};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

type ModelResult<T> = Result<T, String>;
const INPUT_LIMIT: u64 = 32 * 1024 * 1024;
const OUTPUT_LIMIT: u64 = 512 * 1024 * 1024;
const PIXEL_LIMIT: u64 = 64 * 1024 * 1024;

fn check_cancelled(cancel: &AtomicBool) -> ModelResult<()> {
    if cancel.load(Ordering::Acquire) {
        Err("已取消模型处理。".into())
    } else {
        Ok(())
    }
}

fn local_error(e: io::Error) -> String {
    format!("无法读写模型文件。{e}")
}

fn read_image(source: &Path, limit: u64) -> ModelResult<RgbaImage> {
    let info = source.symlink_metadata().map_err(local_error)?;
    if !info.is_file() || info.len() == 0 || info.len() > limit {
        return Err("图像文件类型或大小无效。".into());
    }
    let file = File::open(source).map_err(local_error)?;
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(local_error)?;
    if bytes.len() as u64 != info.len() {
        return Err("读取期间图像大小发生变化。".into());
    }
    let format = image::guess_format(&bytes).map_err(|e| e.to_string())?;
    if limit == OUTPUT_LIMIT && format != image::ImageFormat::Png {
        return Err("模型没有生成 PNG 图像。".into());
    }
    let (w, h) = image::ImageReader::with_format(io::Cursor::new(&bytes), format)
        .into_dimensions()
        .map_err(|e| e.to_string())?;
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > PIXEL_LIMIT {
        return Err("图像超过模型允许的像素上限。".to_owned());
    }
    image::load_from_memory_with_format(&bytes, format)
        .map(|v| v.into_rgba8())
        .map_err(|e| e.to_string())
}

fn fixture(second: bool) -> RgbaImage {
    RgbaImage::from_fn(64, 64, |x, y| {
        if second {
            Rgba([
                ((x + 16) * 3) as u8,
                ((y + 8) * 3) as u8,
                ((2 * x + y) * 3) as u8,
                255,
            ])
        } else {
            Rgba([(x * 4) as u8, (y * 4) as u8, ((x + y) * 2) as u8, 255])
        }
    })
}

/// Copy only the allowlisted runner, dependencies and weights. Never run an
/// imported folder in-place or resolve executable paths from its manifest.
fn stage_suite(
    suite: &Suite,
    installed: &Path,
    session: &Path,
    cancel: &AtomicBool,
) -> ModelResult<BTreeMap<&'static str, String>> {
    let root = installed.canonicalize().map_err(local_error)?;
    let mut result = BTreeMap::new();
    for &(name, expected) in suite.files {
        check_cancelled(cancel)?;
        let source = root.join(name);
        if !source.symlink_metadata().map_err(local_error)?.is_file()
            || !source
                .canonicalize()
                .map_err(local_error)?
                .starts_with(&root)
        {
            return Err(format!("缺少可信套件文件。{name}"));
        }
        let dest = session.join(name);
        let parent = dest.parent().ok_or("模型运行目录无效。")?;
        fs::create_dir_all(parent).map_err(local_error)?;
        let mut src = File::open(&source).map_err(local_error)?;
        let mut file = File::create_new(&dest).map_err(local_error)?;
        let mut digest = Sha256::new();
        let mut chunk = [0; 64 * 1024];
        loop {
            check_cancelled(cancel)?;
            let n = src.read(&mut chunk).map_err(local_error)?;
            if n == 0 {
                break;
            }
            digest.update(&chunk[..n]);
            file.write_all(&chunk[..n]).map_err(local_error)?;
        }
        let actual = format!("{:x}", digest.finalize());
        if actual != expected {
            return Err(format!("文件不符合官方模型清单。{name}"));
        }
        result.insert(name, actual);
    }
    Ok(result)
}

fn read_log(path: &Path) -> ModelResult<String> {
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(local_error)?
        .take(65536)
        .read_to_end(&mut bytes)
        .map_err(local_error)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn launch(
    suite: &Suite,
    dir: &Path,
    args: &[&str],
    cancel: &AtomicBool,
) -> ModelResult<(u128, String, String)> {
    let out = dir.join("stdout.txt");
    let err = dir.join("stderr.txt");
    let start = Instant::now();
    check_cancelled(cancel)?;
    let mut child = Command::new(dir.join(suite.executable))
        .current_dir(dir.join(suite.working_directory))
        .args(args)
        .creation_flags(0x0800_0000)
        .stdin(Stdio::null())
        .stdout(File::create_new(&out).map_err(local_error)?)
        .stderr(File::create_new(&err).map_err(local_error)?)
        .spawn()
        .map_err(|error| format!("无法启动离线模型。{error}"))?;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(local_error)? {
            break status;
        }
        if start.elapsed() >= Duration::from_secs(120) || cancel.load(Ordering::Acquire) {
            child.kill().map_err(local_error)?;
            child.wait().map_err(local_error)?;
            check_cancelled(cancel)?;
            return Err("模型运行超过两分钟，已停止。".into());
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    let stderr = read_log(&err)?;
    if !status.success() {
        return Err(format!(
            "离线模型退出异常，{status}。{}",
            stderr.chars().take(360).collect::<String>()
        ));
    }
    Ok((start.elapsed().as_millis(), read_log(&out)?, stderr))
}

fn pixel_digest(image: &RgbaImage) -> String {
    format!("{:x}", Sha256::digest(image.as_raw()))
}

pub(crate) fn run_local_model(
    support_root: &Path,
    component_id: &str,
    inputs: &[PathBuf],
    output: Option<&Path>,
    cancel: &AtomicBool,
    mut progress: impl FnMut(InstallProgress),
) -> ModelResult<String> {
    let (suite, count, operation, args): (&Suite, usize, &str, &[&str]) = match component_id {
        "rife" => (
            &catalog::RIFE,
            2,
            "rifeMiddleFrame",
            &[
                "-0",
                "frame0.png",
                "-1",
                "frame1.png",
                "-o",
                "middle.png",
                "-m",
                "rife-v4.6",
                "-s",
                "0.5",
            ],
        ),
        "realesrgan" => (
            &catalog::REAL_ESRGAN,
            1,
            "realEsrgan2x",
            &[
                "-i",
                "input.png",
                "-o",
                "output.png",
                "-n",
                "realesr-animevideov3",
                "-s",
                "2",
                "-f",
                "png",
            ],
        ),
        _ => return Err("该组件不提供本地模型处理。".into()),
    };
    let verified = output.is_none();
    if (verified && !inputs.is_empty()) || (!verified && inputs.len() != count) {
        return Err(format!("需要选择 {count} 个输入文件。"));
    }
    if let Some(path) = output {
        if !path
            .extension()
            .is_some_and(|v| v.eq_ignore_ascii_case("png"))
        {
            return Err("输出文件应为 PNG。".into());
        }
        if path.try_exists().map_err(local_error)? {
            return Err("为避免覆盖文件，请选择一个尚不存在的输出路径。".into());
        }
    }
    let descriptor = component(component_id).ok_or("找不到模型资料。")?;
    let release = descriptor.trusted_release.ok_or("组件缺少固定版本。")?;
    let request = InstallRequest {
        component_id: component_id.into(),
        source: RuntimeComponentSource::Project,
        manifest_url: None,
        force_reinstall: false,
    };
    let installation = install_component(support_root, &request, cancel, &mut progress)?;
    if installation.version != release.version {
        return Err("已安装模型与指定版本不一致。".into());
    }
    progress(InstallProgress::Verifying);
    let cache = support_root.join("components").join(".inference");
    fs::create_dir_all(&cache).map_err(local_error)?;
    let session = tempfile::Builder::new()
        .prefix("run-")
        .tempdir_in(&cache)
        .map_err(local_error)?;
    let payloads = stage_suite(suite, &installation.directory, session.path(), cancel)?;
    let work = session.path().join(suite.working_directory);
    let mut dimensions = (0, 0);
    let mut hashes = Vec::new();
    for index in 0..count {
        check_cancelled(cancel)?;
        let image = if verified {
            fixture(index == 1)
        } else {
            read_image(&inputs[index], INPUT_LIMIT)?
        };
        if index > 0 && image.dimensions() != dimensions {
            return Err("两帧图像的尺寸必须相同。".into());
        }
        dimensions = image.dimensions();
        let digest = pixel_digest(&image);
        if hashes.contains(&digest) {
            return Err("请选择两张内容不同的帧图像。".into());
        }
        hashes.push(digest);
        let name = if count == 1 {
            "input.png"
        } else if index == 0 {
            "frame0.png"
        } else {
            "frame1.png"
        };
        image
            .save(work.join(name))
            .map_err(|error| error.to_string())?;
    }
    let factor = if count == 1 { 2 } else { 1 };
    let expected = (dimensions.0 * factor, dimensions.1 * factor);
    if u64::from(expected.0) * u64::from(expected.1) > PIXEL_LIMIT {
        return Err("模型输出会超过允许的像素上限。".into());
    }
    let (elapsed, stdout, stderr) = launch(suite, session.path(), args, cancel)?;
    check_cancelled(cancel)?;
    let generated = work.join(if count == 1 {
        "output.png"
    } else {
        "middle.png"
    });
    let result = read_image(&generated, OUTPUT_LIMIT)?;
    let digest = pixel_digest(&result);
    if result.dimensions() != expected || hashes.contains(&digest) {
        return Err("模型输出的尺寸或像素内容未通过验证。".into());
    }
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_micros();
    let evidence = support_root
        .join("components")
        .join(".e2e-evidence")
        .join(component_id)
        .join(timestamp.to_string());
    let output = match output {
        Some(path) => path.to_path_buf(),
        None => evidence.join(format!("{component_id}-{timestamp}.png")),
    };
    let parent = output.parent().ok_or("输出目录无效。")?;
    fs::create_dir_all(parent).map_err(local_error)?;
    let mut pending = tempfile::NamedTempFile::new_in(parent).map_err(local_error)?;
    let mut source = File::open(&generated).map_err(local_error)?;
    let mut output_hash = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        check_cancelled(cancel)?;
        let n = source.read(&mut buffer).map_err(local_error)?;
        if n == 0 {
            break;
        }
        pending.write_all(&buffer[..n]).map_err(local_error)?;
        output_hash.update(&buffer[..n]);
    }
    pending.flush().map_err(local_error)?;
    let file_digest = format!("{:x}", output_hash.finalize());
    pending
        .persist_noclobber(&output)
        .map_err(|error| format!("无法保存输出图像。{error}"))?;
    let summary = format!(
        "{} × {} → {} × {}，耗时 {elapsed} 毫秒",
        dimensions.0, dimensions.1, expected.0, expected.1
    );
    if !verified {
        return Ok(format!(
            "处理完成，{summary}。输出文件 {}，SHA-256 {file_digest}",
            output.display()
        ));
    }
    let report = evidence.join("report.json");
    let data = json!({
        "componentId":component_id, "version":installation.version, "packageSha256":release.sha256,
        "packageSizeBytes":release.size_bytes,"installedDirectory":installation.directory,
        "reusedInstallation":installation.reused,"payloadFileSha256":payloads,
        "inference":{
            "operation":operation,"executablePath":installation.directory.join(suite.executable),
            "arguments":args,"outputPath":output,"inputWidth":dimensions.0,"inputHeight":dimensions.1,
            "outputWidth":expected.0,"outputHeight":expected.1,"inputPixelSha256":hashes[0],
            "secondaryInputPixelSha256":hashes.get(1),"outputPixelSha256":digest,
            "outputFileSha256":file_digest,"elapsedMilliseconds":elapsed,"exitCode":0,
            "stdout":stdout,"stderr":stderr
        },
        "reportPath":report,
    });
    serde_json::to_writer_pretty(File::create_new(&report).map_err(local_error)?, &data)
        .map_err(|e| e.to_string())?;
    Ok(format!(
        "一键验证通过，{summary}。报告已保存到 {}",
        report.display()
    ))
}
