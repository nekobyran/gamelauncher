//! Stream game files once into the APK. Wine format 3 aliases and mandatory
//! install digests follow GameNative's PackagedGameManifest / PackagedGameInstaller.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
};
use walkdir::WalkDir;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

pub(super) const WINE_GAME: &str = "assets/gamelaucher_packed_game/game/";
pub(super) const FLUTTER_GAME: &str = "assets/flutter_assets/assets/packaged_game/files/";

struct Source {
    path: PathBuf,
    relative: String,
    bytes: u64,
}

fn ignore(name: &str, wine: bool) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        ".git" | ".svn" | ".hg" | "thumbs.db" | "desktop.ini" | ".ds_store"
    ) || (!wine
        && matches!(
            lower.as_str(),
            "saves" | "cache" | "log.txt" | "traceback.txt" | "errors.txt" | "persistent"
        ))
}

fn sources(root: &Path, wine: bool) -> Result<Vec<Source>> {
    let mut files = Vec::new();
    let mut paths = HashSet::new();
    let mut total = 0_u64;
    for entry in WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !ignore(&e.file_name().to_string_lossy(), wine))
    {
        let entry = entry?;
        ensure!(
            !entry.file_type().is_symlink(),
            "不能打包符号链接 {}",
            entry.path().display()
        );
        if !entry.file_type().is_file() {
            continue;
        }
        let relative = if root.is_file() {
            entry
                .file_name()
                .to_str()
                .context("文件名不是 UTF-8")?
                .to_owned()
        } else {
            entry
                .path()
                .strip_prefix(root)?
                .to_str()
                .context("游戏路径不是 UTF-8")?
                .replace('\\', "/")
        };
        ensure!(
            relative.len() <= 1024 && (!wine || relative.encode_utf16().count() <= 512),
            "游戏路径超长 {relative}"
        );
        let key = if wine {
            relative.to_lowercase()
        } else {
            relative.clone()
        };
        ensure!(paths.insert(key), "游戏文件存在重复路径 {relative}");
        let bytes = entry.metadata()?.len();
        total += bytes;
        ensure!(
            bytes < i32::MAX as u64 + 1,
            "单个游戏文件超过安装器大小上限 {relative}"
        );
        files.push(Source {
            path: entry.into_path(),
            relative,
            bytes,
        });
    }
    ensure!(!files.is_empty(), "游戏目录中没有可用文件");
    ensure!(files.len() <= 20_000, "游戏文件超过 20000 项");
    // For format 3 the limit is on stored payload, not logical alias bytes.
    if !wine {
        ensure!(total <= 3 * 1024 * 1024 * 1024, "游戏文件总量超过 3 GiB");
    }
    files.sort_by(|a, b| a.relative.encode_utf16().cmp(b.relative.encode_utf16()));
    Ok(files)
}

fn flutter_asset(index: usize, path: &Path) -> String {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .filter(|s| (1..=12).contains(&s.len()) && s.bytes().all(|v| v.is_ascii_alphanumeric()))
        .unwrap_or("bin")
        .to_ascii_lowercase();
    format!("{index:06}.{ext}")
}

fn same_contents(a: &Path, b: &Path, mut remaining: u64, buffer: &mut [u8]) -> Result<bool> {
    let mut left = File::open(a)?;
    let mut right = File::open(b)?;
    let (x, y) = buffer.split_at_mut(buffer.len() / 2);
    while remaining > 0 {
        let n = x.len().min(remaining as usize);
        left.read_exact(&mut x[..n])?;
        right.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
        remaining -= n as u64;
    }
    Ok(left.metadata()?.len() == right.metadata()?.len())
}

pub(super) struct Payload {
    pub files: Vec<Value>,
    pub aliases: usize,
    pub total: u64,
    pub physical: u64,
    pub fingerprint: String,
    pub entry: String,
}

pub(super) fn write<W: Write + Seek>(
    zip: &mut ZipWriter<W>,
    root: &Path,
    start: &str,
    wine: bool,
    compression: &Value,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<Payload> {
    let sources = sources(root, wine)?;
    let launch = sources
        .iter()
        .find(|s| s.relative == start || (wine && s.relative.eq_ignore_ascii_case(start)))
        .with_context(|| format!("所选启动文件不在游戏目录中 {start}"))?;
    if wine {
        let mut header = [0; 64];
        let mut exe = File::open(&launch.path)?;
        exe.read_exact(&mut header)?;
        ensure!(&header[..2] == b"MZ", "Windows 启动文件没有 MZ 标记");
        let pe = u32::from_le_bytes(header[60..64].try_into()?) as u64;
        exe.seek(std::io::SeekFrom::Start(pe))?;
        let mut sig = [0; 4];
        exe.read_exact(&mut sig)?;
        ensure!(sig == *b"PE\0\0", "Windows 启动文件没有有效的 PE 文件头");
    }
    let mut by_size: HashMap<u64, Vec<usize>> = HashMap::new();
    let mut metadata: Vec<Value> = Vec::with_capacity(sources.len());
    let mut total = 0_u64;
    let mut physical = 0_u64;
    let mut aliases = 0;
    let mut fingerprint = Sha256::new();
    let mut buffer = vec![0_u8; 512 * 1024];
    let mut last = 0;
    let all: u64 = sources.iter().map(|s| s.bytes).sum();
    let deflate = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(6));
    let store = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (index, source) in sources.iter().enumerate() {
        let path = source.relative.as_str();
        let size = source.bytes;
        let ext = source
            .path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let asset = if wine {
            path.to_owned()
        } else {
            flutter_asset(index, &source.path)
        };
        let eligible = wine && size > 0 && matches!(ext.as_str(), "sff" | "snd" | "png");
        let mut alias = None;
        if eligible {
            for &other in by_size.get(&size).into_iter().flatten() {
                if same_contents(&source.path, &sources[other].path, size, &mut buffer)? {
                    alias = Some(other);
                    break;
                }
            }
        }
        let mut record = json!({"path":path,"sizeBytes":size});
        let digest = if let Some(i) = alias {
            aliases += 1;
            record["aliasOf"] = json!(sources[i].relative);
            metadata[i]["sha256"]
                .as_str()
                .context("缺少规范文件的安装摘要")?
                .to_owned()
        } else {
            let prefix = if wine { WINE_GAME } else { FLUTTER_GAME };
            let required_store = compression["mandatoryStoredExtensions"]
                .as_array()
                .is_some_and(|values| values.iter().any(|v| v.as_str() == Some(&ext)));
            let opts = if wine && (required_store || compression["policy"] == "Stored") {
                store
            } else {
                deflate
            };
            zip.start_file(format!("{prefix}{asset}"), opts)?;
            let mut input =
                File::open(&source.path).with_context(|| format!("读取游戏文件失败 {path}"))?;
            let mut written = 0;
            let mut digest = Sha256::new();
            loop {
                let n = input.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                digest.update(&buffer[..n]);
                zip.write_all(&buffer[..n])?;
                written += n as u64;
            }
            ensure!(written == size, "打包过程中游戏文件大小发生变化 {path}");
            physical += written;
            if eligible {
                by_size.entry(size).or_default().push(index);
            }
            format!("{:x}", digest.finalize())
        };
        if !wine {
            record["asset"] = Value::String(asset);
            record["runtimeMutable"] = json!(matches!(ext.as_str(), "pyo" | "pyc" | "rpyc"));
        }
        fingerprint.update(format!("{path}\0{size}\0{digest}\n"));
        record["sha256"] = Value::String(digest);
        metadata.push(record);
        total += size;
        let percent = 100 * total / all.max(1);
        if percent > last {
            last = percent;
            progress(
                0.49 + percent as f32 * 0.0036,
                &format!("正在写入游戏文件  {} / {}", index + 1, sources.len()),
            );
        }
    }
    ensure!(
        physical <= 3 * 1024 * 1024 * 1024,
        "去重后的游戏文件超过 3 GiB"
    );
    let fingerprint = format!("{:x}", fingerprint.finalize());
    Ok(Payload {
        files: metadata,
        aliases,
        total,
        physical,
        fingerprint,
        entry: launch.relative.clone(),
    })
}

pub(crate) fn add_engine_libraries<W: Write + Seek>(
    writer: &mut ZipWriter<W>,
    libs: &Path,
    abi: &str,
    provided: &mut HashSet<String>,
    from_host: bool,
) -> Result<()> {
    for file in
        fs::read_dir(libs).with_context(|| format!("引擎组件缺少原生库目录 {}", libs.display()))?
    {
        let file = file?;
        let name = file
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("原生库文件名无效"))?;
        if from_host
            && name != "libengine_api_compat.so"
            && !crate::runtime_packaging_shell::KRKR_REQUIRED_NATIVE_LIBRARIES
                .iter()
                .any(|lib| lib.eq_ignore_ascii_case(&name))
        {
            continue;
        }
        if !file.file_type()?.is_file()
            || !name.ends_with(".so")
            || !provided.insert(name.to_ascii_lowercase())
        {
            continue;
        }
        let mut source = File::open(file.path())?;
        writer.start_file(
            format!("lib/{abi}/{name}"),
            SimpleFileOptions::default()
                .compression_method(CompressionMethod::Stored)
                .with_alignment(16384),
        )?;
        std::io::copy(&mut source, writer)?;
    }
    Ok(())
}
