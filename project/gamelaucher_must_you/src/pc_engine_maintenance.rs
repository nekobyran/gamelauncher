//! Wine prefix backup, transactional restore and clear operations mirrored
//! from Flutter `PcEngineMaintenanceService` / `WindowsContainerMaintenance`.
//!
//! Every mutable path is resolved below the single app-private `prefix`
//! directory. Backups are written to a temporary file and committed only after
//! the archive is complete. Restores validate and stage the complete prefix
//! before replacing the current container and roll back on failure.

use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const MAX_RESTORE_FILES: u64 = 100_000;
const MAX_RESTORE_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const COPY_BUFFER: usize = 256 * 1024;

static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcEngineBackupResult {
    pub path: String,
    pub size_bytes: u64,
    pub file_count: u64,
    pub skipped_links: u64,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcEngineClearResult {
    pub cleared: bool,
    pub deleted_entries: u64,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcEngineRestoreResult {
    pub restored: bool,
    pub path: String,
    pub source_path: String,
    pub file_count: u64,
    pub size_bytes: u64,
    pub restored_at: String,
}

#[derive(Clone, Debug, Default)]
pub struct PcEngineMaintenanceService {
    root: Option<PathBuf>,
}

impl PcEngineMaintenanceService {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: Some(root.into()),
        }
    }

    pub fn unavailable() -> Self {
        Self { root: None }
    }

    pub fn from_environment() -> Self {
        crate::pc_engine_file_service::platform_container_root()
            .map(Self::new)
            .unwrap_or_else(Self::unavailable)
    }

    pub fn is_available(&self) -> bool {
        self.root.is_some()
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    pub fn backup_container(
        &self,
        output_directory: Option<&str>,
    ) -> Result<PcEngineBackupResult, String> {
        let prefix = self.require_prefix()?;
        let backup_root = output_directory
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(crate::pc_engine_file_service::default_backup_root)
            .ok_or_else(|| "无法确定 Android Wine 容器备份目录".to_owned())?;
        fs::create_dir_all(&backup_root).map_err(|error| format!("创建备份目录失败：{error}"))?;
        if !backup_root.is_dir() {
            return Err("备份目录不是有效目录".into());
        }
        let canonical_backup =
            fs::canonicalize(&backup_root).map_err(|error| format!("解析备份目录失败：{error}"))?;
        if canonical_backup == prefix || path_within(&canonical_backup, &prefix) {
            return Err("备份目录必须位于 Wine 容器外部".into());
        }
        let leaf = format!("wine-prefix-{}-{}.zip", local_stamp(), short_token());
        let destination = canonical_backup.join(leaf);
        if destination.exists() {
            return Err("同名备份文件已经存在".into());
        }
        let temporary = canonical_backup.join(format!(
            ".{}.partial",
            destination
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("wine-prefix")
        ));
        let mut stats = ArchiveStats::default();
        let result = (|| -> Result<(), String> {
            let file = File::create(&temporary).map_err(|error| format!("创建备份文件失败：{error}"))?;
            let mut writer = ZipWriter::new(file);
            add_archive_directory(
                &mut writer,
                &prefix,
                &prefix,
                "prefix",
                &mut stats,
            )?;
            let mut file = writer
                .finish()
                .map_err(|error| format!("写入备份归档失败：{error}"))?;
            file.flush()
                .map_err(|error| format!("刷新备份归档失败：{error}"))?;
            Ok(())
        })();
        if let Err(error) = result {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        if destination.exists() {
            let _ = fs::remove_file(&temporary);
            return Err("同名备份文件已经存在".into());
        }
        fs::rename(&temporary, &destination)
            .map_err(|error| format!("提交备份归档失败：{error}"))?;
        Ok(PcEngineBackupResult {
            path: destination.to_string_lossy().into_owned(),
            size_bytes: stats.size_bytes,
            file_count: stats.file_count,
            skipped_links: stats.skipped_links,
            created_at: now_rfc3339(),
        })
    }

    pub fn clear_container_data(&self) -> Result<PcEngineClearResult, String> {
        let root = self
            .root
            .as_ref()
            .ok_or_else(|| "当前宿主没有可清除的 Android Wine 容器".to_owned())?;
        let display = root.to_string_lossy().into_owned();
        if !root.exists() {
            return Ok(PcEngineClearResult {
                cleared: true,
                deleted_entries: 0,
                path: display,
            });
        }
        let canonical = self.require_prefix()?;
        let deleted = count_deleteable_entries(&canonical)?;
        fs::remove_dir_all(&canonical).map_err(|error| format!("清除 Wine 容器失败：{error}"))?;
        if root.exists() {
            return Err("Wine 容器未能完整清除".into());
        }
        Ok(PcEngineClearResult {
            cleared: true,
            deleted_entries: deleted,
            path: display,
        })
    }

    pub fn restore_container(&self, source_path: &str) -> Result<PcEngineRestoreResult, String> {
        let root = self
            .root
            .as_ref()
            .ok_or_else(|| "当前宿主没有可恢复的 Android Wine 容器".to_owned())?;
        let source_text = source_path.trim();
        if source_text.is_empty() || source_text.contains('\0') {
            return Err("恢复来源不能为空".into());
        }
        let source = PathBuf::from(source_text);
        let source_metadata = fs::symlink_metadata(&source).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                "备份来源不存在".to_owned()
            } else {
                format!("读取备份来源失败：{error}")
            }
        })?;
        if source_metadata.file_type().is_symlink() || !is_direct_entry(&source) {
            return Err("备份来源不能是符号链接".into());
        }
        let source_canonical =
            fs::canonicalize(&source).map_err(|error| format!("解析备份来源失败：{error}"))?;
        let parent = root
            .parent()
            .ok_or_else(|| "Wine 容器根目录缺少父目录".to_owned())?;
        fs::create_dir_all(parent).map_err(|error| format!("创建恢复父目录失败：{error}"))?;
        let parent_canonical =
            fs::canonicalize(parent).map_err(|error| format!("解析恢复父目录失败：{error}"))?;
        let token = short_token();
        let staging_root = parent_canonical.join(format!(".prefix-restore-{token}"));
        let staged_prefix = staging_root.join("prefix");
        let previous_prefix = parent_canonical.join(format!(".prefix-previous-{token}"));
        fs::create_dir(&staging_root).map_err(|error| format!("创建恢复暂存目录失败：{error}"))?;
        let mut stats = ArchiveStats::default();
        let mut current_moved = false;
        let result = (|| -> Result<(), String> {
            if source_canonical.is_dir() {
                let directory_prefix = source_canonical.join("prefix");
                let directory_root = if directory_prefix.is_dir() {
                    directory_prefix
                } else {
                    source_canonical.clone()
                };
                validate_prefix_directory(&directory_root)?;
                copy_restore_directory(
                    &directory_root,
                    &directory_root,
                    &staged_prefix,
                    &mut stats,
                )?;
            } else {
                if !source_canonical
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
                {
                    return Err("恢复来源必须是 Wine prefix 目录或 .zip 备份".into());
                }
                extract_restore_zip(&source_canonical, &staged_prefix, &mut stats)?;
            }
            validate_prefix_directory(&staged_prefix)?;
            if root.exists() {
                let root_metadata = fs::symlink_metadata(root)
                    .map_err(|error| format!("读取当前 Wine prefix 信息失败：{error}"))?;
                if !is_direct_entry(root) || root_metadata.file_type().is_symlink() {
                    return Err("当前 Wine prefix 不能是符号链接".into());
                }
                fs::rename(root, &previous_prefix)
                    .map_err(|error| format!("暂存当前 Wine prefix 失败：{error}"))?;
                current_moved = true;
            }
            if let Err(error) = fs::rename(&staged_prefix, root) {
                if current_moved && previous_prefix.exists() {
                    let _ = fs::rename(&previous_prefix, root);
                }
                return Err(format!("提交恢复后的 Wine prefix 失败：{error}"));
            }
            if previous_prefix.exists() {
                fs::remove_dir_all(&previous_prefix)
                    .map_err(|error| format!("清理旧 Wine prefix 失败：{error}"))?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            if !root.exists() && current_moved && previous_prefix.exists() {
                let _ = fs::rename(&previous_prefix, root);
            }
            if staging_root.exists() {
                let _ = fs::remove_dir_all(&staging_root);
            }
            return Err(error);
        }
        if staging_root.exists() {
            let _ = fs::remove_dir_all(&staging_root);
        }
        let restored_root = fs::canonicalize(root).unwrap_or_else(|_| root.clone());
        Ok(PcEngineRestoreResult {
            restored: true,
            path: restored_root.to_string_lossy().into_owned(),
            source_path: source_canonical.to_string_lossy().into_owned(),
            file_count: stats.file_count,
            size_bytes: stats.size_bytes,
            restored_at: now_rfc3339(),
        })
    }

    fn require_prefix(&self) -> Result<PathBuf, String> {
        let root = self
            .root
            .as_ref()
            .ok_or_else(|| "当前宿主没有可管理的 Android Wine 容器".to_owned())?;
        let metadata = fs::symlink_metadata(root).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                "Wine 容器尚未初始化".to_owned()
            } else {
                format!("读取 Wine 容器根目录失败：{error}")
            }
        })?;
        if metadata.file_type().is_symlink() || !is_direct_entry(root) {
            return Err("Wine prefix 不能是符号链接".into());
        }
        if !metadata.is_dir() {
            return Err("Wine prefix 根不是目录".into());
        }
        fs::canonicalize(root).map_err(|error| format!("解析 Wine 容器根失败：{error}"))
    }
}

#[derive(Default)]
struct ArchiveStats {
    file_count: u64,
    skipped_links: u64,
    size_bytes: u64,
}

fn add_archive_directory(
    writer: &mut ZipWriter<File>,
    root: &Path,
    directory: &Path,
    relative_path: &str,
    stats: &mut ArchiveStats,
) -> Result<(), String> {
    let Ok(canonical) = fs::canonicalize(directory) else {
        stats.skipped_links += 1;
        return Ok(());
    };
    if !is_direct_entry(directory) || !path_within(&canonical, root) {
        stats.skipped_links += 1;
        return Ok(());
    }
    let mut children = Vec::new();
    for entry in
        fs::read_dir(directory).map_err(|error| format!("读取 Wine prefix 条目失败：{error}"))?
    {
        let entry = entry.map_err(|error| format!("读取 Wine prefix 条目失败：{error}"))?;
        children.push((entry.file_name(), entry.path()));
    }
    children.sort_by(|left, right| {
        left.0
            .to_string_lossy()
            .to_lowercase()
            .cmp(&right.0.to_string_lossy().to_lowercase())
    });
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    if children.is_empty() {
        writer
            .add_directory(format!("{relative_path}/"), options)
            .map_err(|error| format!("写入备份目录失败：{error}"))?;
        return Ok(());
    }
    for (name, path) in children {
        let name = name.to_string_lossy();
        let relative = format!("{relative_path}/{name}");
        let metadata =
            fs::symlink_metadata(&path).map_err(|error| format!("读取备份条目信息失败：{error}"))?;
        if metadata.file_type().is_symlink() || !is_direct_entry(&path) {
            stats.skipped_links += 1;
            continue;
        }
        if metadata.is_dir() {
            add_archive_directory(writer, root, &path, &relative, stats)?;
        } else if metadata.is_file() {
            writer
                .start_file(relative, options)
                .map_err(|error| format!("写入备份文件失败：{error}"))?;
            let mut input =
                File::open(&path).map_err(|error| format!("打开备份源文件失败：{error}"))?;
            let copied = io::copy(&mut input, writer)
                .map_err(|error| format!("复制备份文件失败：{error}"))?;
            stats.file_count += 1;
            stats.size_bytes = stats
                .size_bytes
                .checked_add(copied)
                .ok_or_else(|| "备份总大小溢出".to_owned())?;
        }
    }
    Ok(())
}

fn extract_restore_zip(
    source: &Path,
    staged_prefix: &Path,
    stats: &mut ArchiveStats,
) -> Result<(), String> {
    let file = File::open(source).map_err(|error| format!("打开备份归档失败：{error}"))?;
    let mut archive = ZipArchive::new(file).map_err(|error| format!("备份归档无效：{error}"))?;
    fs::create_dir(&staged_prefix)
        .map_err(|error| format!("创建恢复 prefix 目录失败：{error}"))?;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("读取备份条目失败：{error}"))?;
        let raw_name = entry.name().to_owned();
        let normalized = normalize_archive_path(&raw_name)?;
        if normalized != "prefix" && !normalized.starts_with("prefix/") {
            return Err("备份归档必须只包含顶层 prefix 目录".into());
        }
        let inside = normalized
            .strip_prefix("prefix")
            .unwrap_or_default()
            .trim_start_matches('/');
        let target = if inside.is_empty() {
            staged_prefix.to_path_buf()
        } else {
            staged_prefix.join(inside)
        };
        if entry.is_dir() {
            fs::create_dir_all(&target)
                .map_err(|error| format!("创建恢复目录失败：{error}"))?;
            continue;
        }
        if zip_entry_is_symlink(&entry) {
            return Err("备份归档包含符号链接，已拒绝恢复".into());
        }
        if stats.file_count >= MAX_RESTORE_FILES {
            return Err("备份归档文件数量超过安全上限".into());
        }
        let parent = target
            .parent()
            .ok_or_else(|| "备份归档包含非法路径".to_owned())?;
        fs::create_dir_all(parent).map_err(|error| format!("创建恢复父目录失败：{error}"))?;
        let mut output =
            File::create(&target).map_err(|error| format!("创建恢复文件失败：{error}"))?;
        let mut buffer = vec![0_u8; COPY_BUFFER];
        loop {
            let read = entry
                .read(&mut buffer)
                .map_err(|error| format!("解压备份文件失败：{error}"))?;
            if read == 0 {
                break;
            }
            let next = stats
                .size_bytes
                .checked_add(read as u64)
                .ok_or_else(|| "恢复文件总大小溢出".to_owned())?;
            if next > MAX_RESTORE_BYTES {
                return Err("备份恢复大小超过安全上限".into());
            }
            output
                .write_all(&buffer[..read])
                .map_err(|error| format!("写入恢复文件失败：{error}"))?;
            stats.size_bytes = next;
        }
        output
            .flush()
            .map_err(|error| format!("刷新恢复文件失败：{error}"))?;
        stats.file_count += 1;
    }
    if stats.file_count == 0 {
        return Err("备份归档不包含文件".into());
    }
    Ok(())
}

fn copy_restore_directory(
    source_root: &Path,
    source: &Path,
    target: &Path,
    stats: &mut ArchiveStats,
) -> Result<(), String> {
    let metadata =
        fs::symlink_metadata(source).map_err(|error| format!("读取恢复来源失败：{error}"))?;
    if metadata.file_type().is_symlink() || !is_direct_entry(source) {
        return Err("恢复来源包含符号链接，已拒绝恢复".into());
    }
    let canonical =
        fs::canonicalize(source).map_err(|error| format!("解析恢复来源失败：{error}"))?;
    if !path_within(&canonical, source_root) {
        return Err("恢复来源越过安全根边界".into());
    }
    if metadata.is_dir() {
        fs::create_dir_all(target).map_err(|error| format!("创建恢复目录失败：{error}"))?;
        for entry in
            fs::read_dir(source).map_err(|error| format!("读取恢复来源目录失败：{error}"))?
        {
            let entry = entry.map_err(|error| format!("读取恢复来源条目失败：{error}"))?;
            copy_restore_directory(
                source_root,
                &entry.path(),
                &target.join(entry.file_name()),
                stats,
            )?;
        }
    } else if metadata.is_file() {
        if stats.file_count >= MAX_RESTORE_FILES {
            return Err("恢复来源文件数量超过安全上限".into());
        }
        let size = metadata.len();
        let next = stats
            .size_bytes
            .checked_add(size)
            .ok_or_else(|| "恢复文件总大小溢出".to_owned())?;
        if next > MAX_RESTORE_BYTES {
            return Err("恢复来源大小超过安全上限".into());
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| format!("创建恢复父目录失败：{error}"))?;
        }
        fs::copy(source, target).map_err(|error| format!("复制恢复文件失败：{error}"))?;
        stats.file_count += 1;
        stats.size_bytes = next;
    }
    Ok(())
}

fn validate_prefix_directory(directory: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(directory)
        .map_err(|error| format!("恢复来源不是有效目录：{error}"))?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() || !is_direct_entry(directory) {
        return Err("恢复来源必须是实际 Wine prefix 目录".into());
    }
    let drive_c = directory.join("drive_c");
    if !drive_c.is_dir() {
        return Err("恢复来源缺少 drive_c 目录".into());
    }
    let has_registry = ["system.reg", "user.reg", "userdef.reg"]
        .iter()
        .any(|name| directory.join(name).is_file());
    if !has_registry {
        return Err("恢复来源缺少 Wine 注册表文件".into());
    }
    Ok(())
}

fn count_deleteable_entries(root: &Path) -> Result<u64, String> {
    let metadata =
        fs::symlink_metadata(root).map_err(|error| format!("读取 Wine 容器条目失败：{error}"))?;
    if metadata.file_type().is_symlink() || !is_direct_entry(root) {
        return Err("Wine 容器包含符号链接，拒绝清除容器数据".into());
    }
    let mut count = 1_u64;
    if metadata.is_dir() {
        for entry in
            fs::read_dir(root).map_err(|error| format!("读取 Wine 容器目录失败：{error}"))?
        {
            let entry = entry.map_err(|error| format!("读取 Wine 容器条目失败：{error}"))?;
            count += count_deleteable_entries(&entry.path())?;
        }
    }
    Ok(count)
}

fn normalize_archive_path(value: &str) -> Result<String, String> {
    let source = value.trim().replace('\\', "/");
    let source = source.trim_end_matches('/');
    if source.is_empty()
        || source.starts_with('/')
        || source.contains('\0')
        || source
            .as_bytes()
            .get(1)
            .is_some_and(|second| *second == b':')
    {
        return Err("备份归档包含非法路径".into());
    }
    let parts: Vec<&str> = source.split('/').collect();
    if parts
        .iter()
        .any(|part| part.is_empty() || *part == "." || *part == "..")
    {
        return Err("备份归档包含路径穿越条目".into());
    }
    Ok(parts.join("/"))
}

fn zip_entry_is_symlink<R: Read>(entry: &zip::read::ZipFile<'_, R>) -> bool {
    entry
        .unix_mode()
        .is_some_and(|mode| mode & 0o170000 == 0o120000)
}

fn is_direct_entry(path: &Path) -> bool {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|directory| directory.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let Some(name) = absolute.file_name() else {
        return fs::canonicalize(&absolute).is_ok_and(|canonical| canonical == absolute);
    };
    let Some(parent) = absolute.parent() else {
        return false;
    };
    match (fs::canonicalize(parent), fs::canonicalize(&absolute)) {
        (Ok(canonical_parent), Ok(canonical)) => canonical == canonical_parent.join(name),
        _ => false,
    }
}

fn path_within(candidate: &Path, root: &Path) -> bool {
    let candidate = candidate
        .to_string_lossy()
        .replace('\\', "/")
        .to_lowercase();
    let root = root.to_string_lossy().replace('\\', "/").to_lowercase();
    candidate == root
        || candidate
            .strip_prefix(&root)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn local_stamp() -> String {
    let now = local_now();
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

fn local_now() -> OffsetDateTime {
    let now = OffsetDateTime::now_utc();
    UtcOffset::current_local_offset()
        .map(|offset| now.to_offset(offset))
        .unwrap_or(now)
}

fn now_rfc3339() -> String {
    local_now().format(&Rfc3339).unwrap_or_default()
}

fn short_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or_default();
    let sequence = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
    format!(
        "{:08x}",
        (nanos ^ (u64::from(std::process::id()) << 32) ^ sequence) as u32
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_base(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "must-you-maintenance-{name}-{}-{}",
            std::process::id(),
            short_token()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn create_prefix(root: &Path) {
        fs::create_dir_all(root.join("drive_c/game")).unwrap();
        fs::write(root.join("system.reg"), b"WINE REGISTRY").unwrap();
        fs::write(root.join("drive_c/game/data.txt"), b"hello").unwrap();
    }

    #[test]
    fn backup_restore_and_clear_real_prefix() {
        let base = temp_base("roundtrip");
        let root = base.join("prefix");
        create_prefix(&root);
        let service = PcEngineMaintenanceService::new(&root);
        let backup_dir = base.join("backups");
        let backup = service
            .backup_container(Some(backup_dir.to_string_lossy().as_ref()))
            .unwrap();
        assert!(Path::new(&backup.path).is_file());
        assert_eq!(backup.file_count, 2);
        assert!(backup.size_bytes > 0);
        assert!(backup.skipped_links == 0);
        assert!(!backup.created_at.is_empty());

        fs::remove_dir_all(root.join("drive_c/game")).unwrap();
        fs::write(root.join("drive_c/extra.txt"), b"extra").unwrap();
        let restored = service.restore_container(&backup.path).unwrap();
        assert!(restored.restored);
        assert_eq!(restored.file_count, 2);
        assert_eq!(fs::read(root.join("drive_c/game/data.txt")).unwrap(), b"hello");
        assert!(!root.join("drive_c/extra.txt").exists());

        let cleared = service.clear_container_data().unwrap();
        assert!(cleared.cleared);
        assert_eq!(cleared.deleted_entries, 5);
        assert!(!root.exists());
        let cleared_again = service.clear_container_data().unwrap();
        assert_eq!(cleared_again.deleted_entries, 0);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn restore_directory_and_reject_archive_traversal() {
        let base = temp_base("directory");
        let source_parent = base.join("source");
        let source_prefix = source_parent.join("prefix");
        create_prefix(&source_prefix);
        let root = base.join("target/prefix");
        let service = PcEngineMaintenanceService::new(&root);
        let restored = service
            .restore_container(&source_parent.to_string_lossy())
            .unwrap();
        assert_eq!(restored.file_count, 2);
        assert!(root.join("drive_c/game/data.txt").is_file());

        let bad_zip = base.join("bad.zip");
        {
            let file = File::create(&bad_zip).unwrap();
            let mut writer = ZipWriter::new(file);
            writer
                .start_file(
                    "../escape.txt",
                    SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
                )
                .unwrap();
            writer.write_all(b"escape").unwrap();
            writer.finish().unwrap();
        }
        assert!(service.restore_container(&bad_zip.to_string_lossy()).is_err());
        assert!(root.join("drive_c/game/data.txt").is_file());
        assert!(!base.join("escape.txt").exists());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn unavailable_service_never_invents_a_container() {
        let service = PcEngineMaintenanceService::unavailable();
        assert!(!service.is_available());
        assert!(service.backup_container(None).unwrap_err().contains("没有"));
        assert!(service.clear_container_data().unwrap_err().contains("没有"));
        assert!(service.restore_container("any.zip").unwrap_err().contains("没有"));
    }
}
