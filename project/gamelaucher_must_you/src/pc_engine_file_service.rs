//! Local Wine-prefix file operations mirrored from Flutter
//! `PcEngineFileService`.
//!
//! A root is available only when a real host integration supplies one. The
//! Windows build never invents a Wine prefix when no root is configured.

use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcEngineFileEntry {
    pub name: String,
    pub relative_path: String,
    pub is_directory: bool,
    pub size_bytes: u64,
    pub modified_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcEngineFileOperationResult {
    pub operation: String,
    pub relative_path: String,
    pub changed_entries: u64,
}

#[derive(Clone, Debug, Default)]
pub struct PcEngineFileService {
    root: Option<PathBuf>,
}

impl PcEngineFileService {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: Some(root.into()),
        }
    }

    pub fn unavailable() -> Self {
        Self { root: None }
    }

    pub fn from_environment() -> Self {
        platform_container_root()
            .map(Self::new)
            .unwrap_or_else(Self::unavailable)
    }

    pub fn is_available(&self) -> bool {
        self.root.is_some()
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    pub fn list(&self, relative_directory: &str) -> Result<Vec<PcEngineFileEntry>, String> {
        let relative = normalize_relative(relative_directory, true)?;
        let directory = if relative.is_empty() {
            self.canonical_root()?
        } else {
            let existing = self.resolve_existing(&relative)?;
            if !existing.metadata.is_dir() {
                return Err("容器目录不存在".into());
            }
            existing.path
        };
        let mut entries = Vec::new();
        for item in
            fs::read_dir(&directory).map_err(|error| format!("读取容器目录失败：{error}"))?
        {
            let item = item.map_err(|error| format!("读取容器条目失败：{error}"))?;
            let path = item.path();
            let metadata = fs::symlink_metadata(&path)
                .map_err(|error| format!("读取容器条目信息失败：{error}"))?;
            if metadata.file_type().is_symlink() {
                continue;
            }
            let name = item.file_name().to_string_lossy().into_owned();
            let relative_path = join_relative(&relative, &name);
            entries.push(PcEngineFileEntry {
                name,
                relative_path,
                is_directory: metadata.is_dir(),
                size_bytes: if metadata.is_file() {
                    metadata.len()
                } else {
                    0
                },
                modified_at: metadata
                    .modified()
                    .map(format_time)
                    .unwrap_or_else(|_| String::new()),
            });
        }
        entries.sort_by(|left, right| {
            right
                .is_directory
                .cmp(&left.is_directory)
                .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
        });
        Ok(entries)
    }

    pub fn create_directory(
        &self,
        parent_relative_path: &str,
        name: &str,
    ) -> Result<PcEngineFileOperationResult, String> {
        let parent = normalize_relative(parent_relative_path, true)?;
        let safe_name = normalize_name(name)?;
        let parent_directory = self.resolve_target_parent(&parent)?;
        let target = parent_directory.path.join(&safe_name);
        if fs::symlink_metadata(&target).is_ok() {
            return Err("同名条目已经存在".into());
        }
        fs::create_dir(&target).map_err(|error| format!("创建目录失败：{error}"))?;
        Ok(PcEngineFileOperationResult {
            operation: "mkdir".into(),
            relative_path: join_relative(&parent, &safe_name),
            changed_entries: 1,
        })
    }

    pub fn copy(
        &self,
        source_relative_path: &str,
        destination_directory: &str,
        new_name: Option<&str>,
    ) -> Result<PcEngineFileOperationResult, String> {
        self.transfer(false, source_relative_path, destination_directory, new_name)
    }

    pub fn move_entry(
        &self,
        source_relative_path: &str,
        destination_directory: &str,
        new_name: Option<&str>,
    ) -> Result<PcEngineFileOperationResult, String> {
        self.transfer(true, source_relative_path, destination_directory, new_name)
    }

    pub fn rename(
        &self,
        relative_path: &str,
        new_name: &str,
    ) -> Result<PcEngineFileOperationResult, String> {
        let source = normalize_relative(relative_path, false)?;
        let parent = source
            .rsplit_once('/')
            .map(|(parent, _)| parent)
            .unwrap_or("");
        self.move_entry(&source, parent, Some(new_name))
    }

    pub fn delete(
        &self,
        relative_path: &str,
        recursive: bool,
    ) -> Result<PcEngineFileOperationResult, String> {
        let relative = normalize_relative(relative_path, false)?;
        let existing = self.resolve_existing(&relative)?;
        if existing.metadata.is_dir() {
            if !recursive {
                let mut items = fs::read_dir(&existing.path)
                    .map_err(|error| format!("读取目录失败：{error}"))?;
                if items.next().is_some() {
                    return Err("目录非空，需要明确递归删除".into());
                }
            }
            let changed = count_entries(&existing.path)?;
            fs::remove_dir_all(&existing.path).map_err(|error| format!("删除目录失败：{error}"))?;
            Ok(PcEngineFileOperationResult {
                operation: "delete".into(),
                relative_path: relative,
                changed_entries: changed,
            })
        } else if existing.metadata.is_file() {
            fs::remove_file(&existing.path).map_err(|error| format!("删除文件失败：{error}"))?;
            Ok(PcEngineFileOperationResult {
                operation: "delete".into(),
                relative_path: relative,
                changed_entries: 1,
            })
        } else {
            Err("容器条目不是可管理的文件或目录".into())
        }
    }

    fn transfer(
        &self,
        moving: bool,
        source_relative_path: &str,
        destination_directory: &str,
        new_name: Option<&str>,
    ) -> Result<PcEngineFileOperationResult, String> {
        let source = normalize_relative(source_relative_path, false)?;
        let destination = normalize_relative(destination_directory, true)?;
        let destination_parent = self.resolve_target_parent(&destination)?;
        let target_name = match new_name.map(str::trim).filter(|value| !value.is_empty()) {
            Some(name) => normalize_name(name)?,
            None => source.rsplit('/').next().unwrap_or_default().to_owned(),
        };
        let target = destination_parent.path.join(&target_name);
        if fs::symlink_metadata(&target).is_ok() {
            return Err("目标已经存在，不会覆盖容器文件".into());
        }
        let existing = self.resolve_existing(&source)?;
        if existing.metadata.is_dir()
            && path_within_case_insensitive(&destination_parent.canonical, &existing.canonical)
        {
            return Err("不能把目录复制或移动到它自身内部".into());
        }
        let changed = if moving {
            if existing.metadata.is_file() || existing.metadata.is_dir() {
                fs::rename(&existing.path, &target)
                    .map_err(|error| format!("移动条目失败：{error}"))?;
                1
            } else {
                return Err("源条目不是可移动的文件或目录".into());
            }
        } else if existing.metadata.is_file() {
            if let Err(error) = fs::copy(&existing.path, &target) {
                if fs::symlink_metadata(&target).is_ok() {
                    let _ = fs::remove_file(&target);
                }
                return Err(format!("复制文件失败：{error}"));
            }
            1
        } else if existing.metadata.is_dir() {
            match copy_directory_contents(&existing.path, &target, 1) {
                Ok(count) => count,
                Err(error) => {
                    let _ = fs::remove_dir_all(&target);
                    return Err(error);
                }
            }
        } else {
            return Err("源条目不是可管理的文件或目录".into());
        };
        Ok(PcEngineFileOperationResult {
            operation: if moving { "move" } else { "copy" }.into(),
            relative_path: join_relative(&destination, &target_name),
            changed_entries: changed,
        })
    }

    fn canonical_root(&self) -> Result<PathBuf, String> {
        let root = self
            .root
            .as_ref()
            .ok_or_else(|| "当前宿主没有可管理的 Android Wine 容器".to_owned())?;
        let metadata = fs::symlink_metadata(root).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                "Wine 容器尚未初始化".into()
            } else {
                format!("读取 Wine 容器根目录失败：{error}")
            }
        })?;
        if !metadata.is_dir() {
            return Err("Wine 容器根不是目录".into());
        }
        fs::canonicalize(root).map_err(|error| format!("解析 Wine 容器根失败：{error}"))
    }

    fn resolve_existing(&self, relative: &str) -> Result<ExistingEntry, String> {
        let root = self.canonical_root()?;
        let mut path = root.clone();
        let mut metadata = None;
        for segment in relative.split('/') {
            path.push(segment);
            let current = fs::symlink_metadata(&path).map_err(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    "容器条目不存在".into()
                } else {
                    format!("读取容器条目失败：{error}")
                }
            })?;
            if current.file_type().is_symlink() {
                return Err("为保护容器边界，不允许通过文件管理器管理符号链接".into());
            }
            metadata = Some(current);
        }
        let metadata = metadata.ok_or_else(|| "容器条目不存在".to_owned())?;
        let canonical =
            fs::canonicalize(&path).map_err(|error| format!("解析容器条目失败：{error}"))?;
        if !path_within_case_insensitive(&canonical, &root) {
            return Err("容器条目越过安全根边界".into());
        }
        Ok(ExistingEntry {
            path,
            canonical,
            metadata,
        })
    }

    fn resolve_target_parent(&self, parent: &str) -> Result<ExistingEntry, String> {
        let root = self.canonical_root()?;
        if parent.is_empty() {
            let metadata =
                fs::symlink_metadata(&root).map_err(|error| format!("读取容器根失败：{error}"))?;
            return Ok(ExistingEntry {
                path: root.clone(),
                canonical: root,
                metadata,
            });
        }
        let existing = self.resolve_existing(parent)?;
        if !existing.metadata.is_dir() {
            return Err("目标目录不存在".into());
        }
        Ok(existing)
    }
}

pub(crate) fn platform_container_root() -> Option<PathBuf> {
    if let Some(configured) = std::env::var_os("GAMELAUCHER_WINE_PREFIX_ROOT")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
    {
        return Some(configured);
    }
    #[cfg(target_os = "android")]
    if let Ok(files_dir) = crate::android_host::files_dir() {
        return Some(files_dir.join("prefix"));
    }
    None
}

pub(crate) fn default_backup_root() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    if let Ok(Some(external)) = crate::android_host::external_files_dir() {
        return Some(external.join("pc-engine-backups"));
    }
    platform_container_root()
        .and_then(|root| root.parent().map(|parent| parent.join("pc-engine-backups")))
}

struct ExistingEntry {
    path: PathBuf,
    canonical: PathBuf,
    metadata: fs::Metadata,
}

fn normalize_relative(value: &str, allow_empty: bool) -> Result<String, String> {
    let source = value.trim().replace('\\', "/");
    if source.is_empty() && allow_empty {
        return Ok(String::new());
    }
    if source.is_empty()
        || source.contains('\0')
        || source.starts_with('/')
        || source
            .as_bytes()
            .get(1)
            .is_some_and(|second| *second == b':')
    {
        return Err("必须是容器内相对路径".into());
    }
    let segments: Vec<&str> = source.split('/').collect();
    if segments
        .iter()
        .any(|part| part.is_empty() || *part == "." || *part == "..")
    {
        return Err("路径包含越界段".into());
    }
    Ok(segments.join("/"))
}

fn normalize_name(value: &str) -> Result<String, String> {
    let name = value.trim();
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('\0')
        || name.contains('/')
        || name.contains('\\')
        || name.contains(':')
    {
        return Err("名称必须是单个安全路径段".into());
    }
    Ok(name.to_owned())
}

fn join_relative(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    }
}

fn path_within_case_insensitive(candidate: &Path, root: &Path) -> bool {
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

fn copy_directory_contents(source: &Path, target: &Path, count_root: u64) -> Result<u64, String> {
    fs::create_dir(target).map_err(|error| format!("创建目标目录失败：{error}"))?;
    let mut count = count_root;
    for item in fs::read_dir(source).map_err(|error| format!("读取源目录失败：{error}"))? {
        let item = item.map_err(|error| format!("读取源条目失败：{error}"))?;
        let path = item.path();
        let metadata =
            fs::symlink_metadata(&path).map_err(|error| format!("读取源条目信息失败：{error}"))?;
        if metadata.file_type().is_symlink() {
            return Err("源目录包含符号链接，复制已取消".into());
        }
        let destination = target.join(item.file_name());
        if metadata.is_dir() {
            count += copy_directory_contents(&path, &destination, 1)?;
        } else if metadata.is_file() {
            fs::copy(&path, &destination).map_err(|error| format!("复制文件失败：{error}"))?;
            count += 1;
        }
    }
    Ok(count)
}

fn count_entries(root: &Path) -> Result<u64, String> {
    let mut count = 1;
    for item in fs::read_dir(root).map_err(|error| format!("读取目录失败：{error}"))? {
        let item = item.map_err(|error| format!("读取目录条目失败：{error}"))?;
        let metadata = fs::symlink_metadata(item.path())
            .map_err(|error| format!("读取条目信息失败：{error}"))?;
        if metadata.file_type().is_symlink() {
            continue;
        }
        if metadata.is_dir() {
            count += count_entries(&item.path())?;
        } else {
            count += 1;
        }
    }
    Ok(count)
}

fn format_time(value: SystemTime) -> String {
    let date_time = OffsetDateTime::from(value);
    let local_offset = UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC);
    date_time
        .to_offset(local_offset)
        .format(&Rfc3339)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ID: AtomicU64 = AtomicU64::new(1);

    fn temp_root(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "must-you-pc-files-{name}-{}-{nonce}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn list_is_sorted_and_skips_symbolic_links() {
        let root = temp_root("list");
        fs::create_dir(root.join("z-dir")).unwrap();
        fs::create_dir(root.join("a-dir")).unwrap();
        fs::write(root.join("b.txt"), b"12").unwrap();
        fs::write(root.join("a.txt"), b"1").unwrap();
        #[cfg(windows)]
        let _ = std::os::windows::fs::symlink_file(root.join("a.txt"), root.join("link.txt"));
        let service = PcEngineFileService::new(&root);
        let entries = service.list("").unwrap();
        let names: Vec<_> = entries.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names[0], "a-dir");
        assert_eq!(names[1], "z-dir");
        assert!(names.contains(&"a.txt"));
        assert!(names.contains(&"b.txt"));
        assert!(!names.contains(&"link.txt"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_traversal_absolute_drive_and_unsafe_names() {
        assert!(normalize_relative("../escape", false).is_err());
        assert!(normalize_relative("/root", false).is_err());
        assert!(normalize_relative("C:/root", false).is_err());
        assert!(normalize_relative("a//b", false).is_err());
        assert!(normalize_name("a/b").is_err());
        assert!(normalize_name("a:b").is_err());
        assert!(normalize_name("..").is_err());
    }

    #[test]
    fn create_copy_move_rename_and_delete_real_entries() {
        let root = temp_root("ops");
        fs::create_dir(root.join("source")).unwrap();
        fs::write(root.join("source/one.txt"), b"one").unwrap();
        fs::create_dir(root.join("source/nested")).unwrap();
        fs::write(root.join("source/nested/two.txt"), b"two").unwrap();
        fs::create_dir(root.join("destination")).unwrap();
        let service = PcEngineFileService::new(&root);
        let created = service.create_directory("", "新建").unwrap();
        assert_eq!(created.relative_path, "新建");
        assert!(service.create_directory("", "新建").is_err());

        let copied = service
            .copy("source", "destination", Some("copied"))
            .unwrap();
        assert_eq!(copied.changed_entries, 4);
        assert_eq!(
            fs::read(root.join("destination/copied/nested/two.txt")).unwrap(),
            b"two"
        );
        assert!(
            service
                .copy("source", "destination", Some("copied"))
                .is_err()
        );

        let renamed = service
            .rename("destination/copied/one.txt", "renamed.txt")
            .unwrap();
        assert_eq!(renamed.relative_path, "destination/copied/renamed.txt");
        assert!(root.join("destination/copied/renamed.txt").is_file());

        let moved = service
            .move_entry("destination/copied/renamed.txt", "新建", None)
            .unwrap();
        assert_eq!(moved.relative_path, "新建/renamed.txt");
        assert!(!root.join("destination/copied/renamed.txt").exists());

        assert!(service.delete("destination/copied", false).is_err());
        let deleted = service.delete("destination/copied", true).unwrap();
        assert_eq!(deleted.changed_entries, 3);
        assert!(!root.join("destination/copied").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn unavailable_service_never_invents_a_container() {
        let service = PcEngineFileService::unavailable();
        assert!(!service.is_available());
        assert!(service.list("").unwrap_err().contains("没有可管理"));
    }

    #[test]
    fn directory_cannot_be_copied_into_itself() {
        let root = temp_root("self");
        fs::create_dir(root.join("folder")).unwrap();
        fs::write(root.join("folder/file.txt"), b"data").unwrap();
        let service = PcEngineFileService::new(&root);
        assert!(service.copy("folder", "folder", Some("nested")).is_err());
        assert!(!root.join("folder/nested").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn android_container_root_matches_the_native_files_directory() {
        let files_dir = PathBuf::from("/data/user/0/org.gamelauncher.mustyou/files");
        let root = files_dir.join("prefix");
        let service = PcEngineFileService::new(&root);
        assert_eq!(service.root(), Some(root.as_path()));
    }
}
