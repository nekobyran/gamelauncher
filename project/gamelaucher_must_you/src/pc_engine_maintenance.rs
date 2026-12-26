//! Wine prefix backup, transactional restore and clear operations mirrored
//! from Flutter `PcEngineMaintenanceService` / `WindowsContainerMaintenance`.
//!
//! Every mutable path is resolved below the single app-private `prefix`
//! directory. Backups are written to a temporary file and committed only after
//! the archive is complete. Restores validate and stage the complete prefix
//! before replacing the current container and roll back on failure.

use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use sha2::{Digest, Sha256};
use time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

use crate::pc_engine_asset_catalog::{
    NATIVE_WINE_ENGINE_MANIFEST, PcEngineAssetCatalog, WINE_ANDROID_ABI_MANIFEST,
};

const MAX_RESTORE_FILES: u64 = 100_000;
const MAX_RESTORE_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const COPY_BUFFER: usize = 256 * 1024;
const MAX_COMPONENT_ASSET_BYTES: usize = 64 * 1024 * 1024;
const COMPONENT_MANIFEST_ASSET: &str =
    "flutter_assets/assets/engines/windows/pc-engine-components.json";
const EMBEDDED_NATIVE_WINE_ENGINE: &str =
    include_str!("../assets/engines/windows/native-wine-engine.json");
const EMBEDDED_WINE_ANDROID_ABI: &str =
    include_str!("../assets/engines/windows/wine-android-abi-assets.json");
const EMBEDDED_PC_ENGINE_COMPONENTS: &str =
    include_str!("../assets/engines/windows/pc-engine-components.json");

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcRuntimeComponentStatus {
    pub id: String,
    pub available: bool,
    pub installed: bool,
    pub installable: bool,
    pub removable: bool,
    pub version: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcRuntimeComponentOperationResult {
    pub id: String,
    pub installed: bool,
    pub changed_files: u64,
    pub detail: String,
}

#[derive(Clone, Debug, Default)]
enum ComponentAssetStore {
    #[cfg(target_os = "android")]
    Android,
    #[default]
    Embedded,
    Directory(PathBuf),
}

impl ComponentAssetStore {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        match self {
            #[cfg(target_os = "android")]
            Self::Android => crate::android_host::read_asset(path, MAX_COMPONENT_ASSET_BYTES)?
                .ok_or_else(|| format!("无法读取随包资产：{path}")),
            Self::Embedded => match path {
                NATIVE_WINE_ENGINE_MANIFEST => Ok(EMBEDDED_NATIVE_WINE_ENGINE.as_bytes().to_vec()),
                WINE_ANDROID_ABI_MANIFEST => Ok(EMBEDDED_WINE_ANDROID_ABI.as_bytes().to_vec()),
                COMPONENT_MANIFEST_ASSET => Ok(EMBEDDED_PC_ENGINE_COMPONENTS.as_bytes().to_vec()),
                _ => Err(format!("未随包提供资产：{path}")),
            },
            Self::Directory(root) => {
                fs::read(root.join(path)).map_err(|error| format!("无法读取随包资产 {path}：{error}"))
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct PcEngineMaintenanceService {
    root: Option<PathBuf>,
    assets: ComponentAssetStore,
}

impl PcEngineMaintenanceService {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: Some(root.into()),
            assets: ComponentAssetStore::Embedded,
        }
    }

    pub fn unavailable() -> Self {
        Self {
            root: None,
            assets: ComponentAssetStore::Embedded,
        }
    }

    pub fn from_environment() -> Self {
        let root = crate::pc_engine_file_service::platform_container_root();
        #[cfg(target_os = "android")]
        let assets = ComponentAssetStore::Android;
        #[cfg(not(target_os = "android"))]
        let assets = ComponentAssetStore::Embedded;
        Self { root, assets }
    }

    #[cfg(test)]
    pub(crate) fn with_directory_assets(
        prefix: impl Into<PathBuf>,
        assets: impl Into<PathBuf>,
    ) -> Self {
        Self {
            root: Some(prefix.into()),
            assets: ComponentAssetStore::Directory(assets.into()),
        }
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

    pub fn load_asset_catalog(&self, selected_abi: &str) -> Result<PcEngineAssetCatalog, String> {
        let native = self.assets.read(NATIVE_WINE_ENGINE_MANIFEST)?;
        let abi = self.assets.read(WINE_ANDROID_ABI_MANIFEST)?;
        let native = String::from_utf8(native)
            .map_err(|error| format!("{NATIVE_WINE_ENGINE_MANIFEST} 不是有效 UTF-8：{error}"))?;
        let abi = String::from_utf8(abi)
            .map_err(|error| format!("{WINE_ANDROID_ABI_MANIFEST} 不是有效 UTF-8：{error}"))?;
        PcEngineAssetCatalog::from_manifests(&native, &abi, selected_abi)
    }

    pub fn list_runtime_components(
        &self,
        component_ids: &[&str],
    ) -> Result<Vec<PcRuntimeComponentStatus>, String> {
        let mut ids: Vec<&str> = Vec::new();
        for id in component_ids {
            let id = id.trim();
            if !id.is_empty() && !ids.contains(&id) {
                ids.push(id);
            }
        }
        if !self.is_available() {
            return Ok(ids
                .into_iter()
                .map(|id| PcRuntimeComponentStatus {
                    id: id.to_owned(),
                    available: false,
                    installed: false,
                    installable: false,
                    removable: false,
                    version: String::new(),
                    detail: "当前宿主没有 Android Wine 组件安装后端".into(),
                })
                .collect());
        }
        let definitions = self.component_definitions()?;
        ids.into_iter()
            .map(|id| self.component_status(id, definitions.get(id)))
            .collect()
    }

    pub fn install_runtime_component(
        &self,
        component_id: &str,
    ) -> Result<PcRuntimeComponentOperationResult, String> {
        if !self.is_available() {
            return Err("当前宿主没有 Android Wine 组件安装后端".into());
        }
        let id = normalize_component_id(component_id)?;
        let definitions = self.component_definitions()?;
        let definition = definitions
            .get(&id)
            .ok_or_else(|| "Component is not bundled in this package".to_owned())?;
        let root = self.require_prefix()?;
        self.validate_bundled_component(definition)?;
        let mut created: Vec<PathBuf> = Vec::new();
        let result = (|| -> Result<(), String> {
            for file in &definition.files {
                let target = resolve_component_target(&root, &file.target)?;
                if target.exists() {
                    if !(target.is_file() && sha256_file(&target)? == file.sha256) {
                        return Err(format!(
                            "Component target exists with different content: {}",
                            file.target
                        ));
                    }
                    continue;
                }
                let parent = target
                    .parent()
                    .ok_or_else(|| "Unable to create component target directory".to_owned())?;
                fs::create_dir_all(parent)
                    .map_err(|_| "Unable to create component target directory".to_owned())?;
                if !parent.is_dir() {
                    return Err("Unable to create component target directory".into());
                }
                let name = target
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("component");
                let temporary = parent.join(format!(".{name}.install-{}", short_token()));
                let written = (|| -> Result<(), String> {
                    let bytes = self.assets.read(&file.asset)?;
                    fs::write(&temporary, &bytes)
                        .map_err(|error| format!("Unable to write component file: {error}"))?;
                    if sha256_file(&temporary)? != file.sha256 {
                        return Err("Bundled component hash changed during install".into());
                    }
                    fs::rename(&temporary, &target)
                        .map_err(|_| "Unable to commit component file".to_owned())?;
                    Ok(())
                })();
                if let Err(error) = written {
                    let _ = fs::remove_file(&temporary);
                    return Err(error);
                }
                created.push(target);
            }
            Ok(())
        })();
        if let Err(error) = result {
            for file in created.iter().rev() {
                if file.is_file()
                    && sha256_file(file).is_ok_and(|hash| {
                        definition.files.iter().any(|item| item.sha256 == hash)
                    })
                {
                    let _ = fs::remove_file(file);
                }
            }
            return Err(error);
        }
        let status = self.component_status(&id, Some(definition))?;
        if !status.installed {
            return Err("Installed component failed verification".into());
        }
        Ok(PcRuntimeComponentOperationResult {
            id,
            installed: true,
            changed_files: created.len() as u64,
            detail: "Bundled files installed and SHA-256 verified".into(),
        })
    }

    pub fn remove_runtime_component(
        &self,
        component_id: &str,
    ) -> Result<PcRuntimeComponentOperationResult, String> {
        if !self.is_available() {
            return Err("当前宿主没有 Android Wine 组件安装后端".into());
        }
        let id = normalize_component_id(component_id)?;
        let definitions = self.component_definitions()?;
        let definition = definitions
            .get(&id)
            .ok_or_else(|| "Component is not bundled in this package".to_owned())?;
        let root = self.require_prefix()?;
        let mut owned: Vec<(&ComponentFile, PathBuf)> = Vec::new();
        for file in &definition.files {
            owned.push((file, resolve_component_target(&root, &file.target)?));
        }
        for (file, target) in &owned {
            if !target.exists() {
                continue;
            }
            if !(target.is_file() && sha256_file(target)? == file.sha256) {
                return Err(
                    "Component file was modified; refusing to delete unrelated content".into(),
                );
            }
        }
        let mut changed = 0_u64;
        for (_, target) in &owned {
            if !target.exists() {
                continue;
            }
            fs::remove_file(target).map_err(|_| "Unable to remove component file".to_owned())?;
            changed += 1;
            prune_empty_component_parents(&root, target.parent());
        }
        Ok(PcRuntimeComponentOperationResult {
            id,
            installed: false,
            changed_files: changed,
            detail: "Only manifest-owned, hash-matching files were removed".into(),
        })
    }

    fn component_definitions(&self) -> Result<HashMap<String, ComponentDefinition>, String> {
        let source = match self.assets.read(COMPONENT_MANIFEST_ASSET) {
            Ok(bytes) => {
                String::from_utf8(bytes).map_err(|error| format!("组件清单不是有效 UTF-8：{error}"))?
            }
            Err(_) => return Ok(HashMap::new()),
        };
        parse_component_manifest(&source)
    }

    fn validate_bundled_component(&self, definition: &ComponentDefinition) -> Result<(), String> {
        for file in &definition.files {
            let bytes = self.assets.read(&file.asset)?;
            if sha256_bytes(&bytes) != file.sha256 {
                return Err(format!("Bundled component hash mismatch: {}", file.asset));
            }
        }
        Ok(())
    }

    fn component_status(
        &self,
        id: &str,
        definition: Option<&ComponentDefinition>,
    ) -> Result<PcRuntimeComponentStatus, String> {
        let Some(definition) = definition else {
            return Ok(PcRuntimeComponentStatus {
                id: id.to_owned(),
                available: false,
                installed: false,
                installable: false,
                removable: false,
                version: String::new(),
                detail: "当前安装包未提供此组件，操作已禁用".into(),
            });
        };
        let assets_valid = self.validate_bundled_component(definition).is_ok();
        let root = self
            .root
            .as_ref()
            .filter(|prefix| prefix.is_dir())
            .and_then(|prefix| fs::canonicalize(prefix).ok());
        let mut installed = root.is_some() && assets_valid;
        let mut conflict = false;
        if let (Some(root), true) = (&root, assets_valid) {
            for file in &definition.files {
                let target = resolve_component_target(root, &file.target)?;
                if !target.exists() {
                    installed = false;
                } else if !target.is_file() || sha256_file(&target)? != file.sha256 {
                    installed = false;
                    conflict = true;
                }
            }
        } else {
            installed = false;
        }
        let detail = if !assets_valid {
            "组件清单或随包文件校验失败，操作已禁用"
        } else if conflict {
            "目标位置存在非本组件文件，不会覆盖或删除"
        } else if installed {
            "随包文件与容器内文件 SHA-256 校验一致"
        } else if root.is_none() {
            "组件随包可用；需先启动一次 Wine 初始化容器"
        } else {
            "组件随包可用，可安装到当前 Wine 容器"
        };
        Ok(PcRuntimeComponentStatus {
            id: id.to_owned(),
            available: assets_valid,
            installed,
            installable: assets_valid && root.is_some() && !installed && !conflict,
            removable: installed,
            version: definition.version.clone(),
            detail: detail.into(),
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

#[derive(Clone, Debug)]
struct ComponentDefinition {
    id: String,
    version: String,
    files: Vec<ComponentFile>,
}

#[derive(Clone, Debug)]
struct ComponentFile {
    asset: String,
    target: String,
    sha256: String,
}

fn normalize_component_id(value: &str) -> Result<String, String> {
    let id = value.trim();
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
    {
        return Err("Invalid component id".into());
    }
    Ok(id.to_owned())
}

fn normalize_component_relative(value: &str, allow_empty: bool) -> Result<String, String> {
    let source = value.trim().replace('\\', "/");
    if source.is_empty() && allow_empty {
        return Ok(String::new());
    }
    if source.is_empty() || source.starts_with('/') || source.contains('\0') {
        return Err("Container path must be relative".into());
    }
    let bytes = source.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err("Drive paths are not accepted".into());
    }
    let parts: Vec<&str> = source.split('/').collect();
    if parts
        .iter()
        .any(|part| part.is_empty() || *part == "." || *part == "..")
    {
        return Err("Container path escapes root".into());
    }
    Ok(parts.join("/"))
}

fn parse_component_manifest(source: &str) -> Result<HashMap<String, ComponentDefinition>, String> {
    let root: serde_json::Value =
        serde_json::from_str(source).map_err(|error| error.to_string())?;
    if root.get("schema").and_then(serde_json::Value::as_u64) != Some(1) {
        return Err("Unsupported component manifest schema".into());
    }
    let Some(components) = root.get("components").and_then(serde_json::Value::as_array) else {
        return Ok(HashMap::new());
    };
    let mut result = HashMap::new();
    for item in components {
        let id = normalize_component_id(
            item.get("id")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| "Invalid component id".to_owned())?,
        )?;
        let version = item
            .get("version")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_owned();
        let files_json = item
            .get("files")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| "Component must contain at least one file".to_owned())?;
        let mut files = Vec::new();
        for file in files_json {
            let asset = file
                .get("asset")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| "Invalid component asset".to_owned())?
                .to_owned();
            let target = normalize_component_relative(
                file.get("target")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or(""),
                false,
            )?;
            let hash = file
                .get("sha256")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            if hash.len() != 64
                || !hash
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            {
                return Err("Invalid component SHA-256".into());
            }
            files.push(ComponentFile {
                asset,
                target,
                sha256: hash,
            });
        }
        if files.is_empty() {
            return Err("Component must contain at least one file".into());
        }
        result.insert(
            id.clone(),
            ComponentDefinition {
                id,
                version,
                files,
            },
        );
    }
    Ok(result)
}

fn canonicalize_allow_missing(path: &Path) -> Result<PathBuf, String> {
    let mut missing = Vec::new();
    let mut current = path.to_path_buf();
    loop {
        match fs::canonicalize(&current) {
            Ok(mut canonical) => {
                for segment in missing.iter().rev() {
                    canonical.push(segment);
                }
                return Ok(canonical);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let name = current
                    .file_name()
                    .ok_or_else(|| format!("解析组件目标目录失败：{error}"))?
                    .to_owned();
                missing.push(name);
                current = current
                    .parent()
                    .ok_or_else(|| format!("解析组件目标目录失败：{error}"))?
                    .to_path_buf();
            }
            Err(error) => return Err(format!("解析组件目标目录失败：{error}")),
        }
    }
}

fn resolve_component_target(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let normalized = normalize_component_relative(relative, false)?;
    let mut target = root.to_path_buf();
    for segment in normalized.split('/') {
        target.push(segment);
    }
    let canonical_root = fs::canonicalize(root).map_err(|error| format!("解析 Wine 容器根失败：{error}"))?;
    let canonical_parent = match target.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => canonicalize_allow_missing(parent)?,
        _ => canonical_root.clone(),
    };
    if !(canonical_parent == canonical_root || path_within(&canonical_parent, &canonical_root)) {
        return Err("Component target escapes Wine prefix".into());
    }
    let name = target
        .file_name()
        .ok_or_else(|| "Component target escapes Wine prefix".to_owned())?;
    Ok(canonical_parent.join(name))
}

fn prune_empty_component_parents(root: &Path, first: Option<&Path>) {
    let mut current = first;
    while let Some(directory) = current {
        if directory == root || !directory.is_dir() {
            break;
        }
        let empty = fs::read_dir(directory)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false);
        if !empty || fs::remove_dir(directory).is_err() {
            break;
        }
        current = directory.parent();
    }
}

fn sha256_bytes(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|error| format!("Unable to read file for SHA-256: {error}"))?;
    Ok(sha256_bytes(&bytes))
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
        let statuses = service.list_runtime_components(&["cjk_fonts"]).unwrap();
        assert_eq!(statuses[0].detail, "当前宿主没有 Android Wine 组件安装后端");
        assert!(!statuses[0].available && !statuses[0].installable);
        assert!(service.install_runtime_component("cjk_fonts").unwrap_err().contains("没有"));
    }

    fn create_component_assets(base: &Path, payload: &[u8]) -> PathBuf {
        let assets = base.join("assets");
        let payload_dir = assets.join("flutter_assets/assets/components");
        fs::create_dir_all(&payload_dir).unwrap();
        fs::write(payload_dir.join("font.bin"), payload).unwrap();
        let manifest = serde_json::json!({
            "schema": 1,
            "components": [{
                "id": "cjk_fonts",
                "version": "Test 1",
                "files": [{
                    "asset": "flutter_assets/assets/components/font.bin",
                    "target": "drive_c/windows/Fonts/UmeGothicO5.ttf",
                    "sha256": sha256_bytes(payload)
                }]
            }]
        });
        let manifest_path = assets
            .join("flutter_assets/assets/engines/windows/pc-engine-components.json");
        fs::create_dir_all(manifest_path.parent().unwrap()).unwrap();
        fs::write(&manifest_path, serde_json::to_string(&manifest).unwrap()).unwrap();
        assets
    }

    #[test]
    fn bundled_component_list_install_and_remove_real_prefix() {
        let base = temp_base("components");
        let root = base.join("prefix");
        create_prefix(&root);
        let assets = create_component_assets(&base, b"component-font-bytes");
        let service = PcEngineMaintenanceService::with_directory_assets(&root, &assets);
        let statuses = service
            .list_runtime_components(&["cjk_fonts", "mono", "cjk_fonts"])
            .unwrap();
        assert_eq!(statuses.len(), 2);
        assert_eq!(statuses[0].id, "cjk_fonts");
        assert!(statuses[0].available && !statuses[0].installed);
        assert!(statuses[0].installable && !statuses[0].removable);
        assert_eq!(statuses[0].version, "Test 1");
        assert_eq!(statuses[0].detail, "组件随包可用，可安装到当前 Wine 容器");
        assert!(!statuses[1].available && !statuses[1].installable);
        assert_eq!(statuses[1].detail, "当前安装包未提供此组件，操作已禁用");

        let installed = service.install_runtime_component("cjk_fonts").unwrap();
        assert!(installed.installed);
        assert_eq!(installed.changed_files, 1);
        assert_eq!(
            installed.detail,
            "Bundled files installed and SHA-256 verified"
        );
        let target = root.join("drive_c/windows/Fonts/UmeGothicO5.ttf");
        assert_eq!(fs::read(&target).unwrap(), b"component-font-bytes");
        let statuses = service.list_runtime_components(&["cjk_fonts"]).unwrap();
        assert!(statuses[0].installed && statuses[0].removable && !statuses[0].installable);
        assert_eq!(statuses[0].detail, "随包文件与容器内文件 SHA-256 校验一致");

        let removed = service.remove_runtime_component("cjk_fonts").unwrap();
        assert!(!removed.installed);
        assert_eq!(removed.changed_files, 1);
        assert_eq!(
            removed.detail,
            "Only manifest-owned, hash-matching files were removed"
        );
        assert!(!target.exists());
        assert!(!root.join("drive_c/windows/Fonts").exists());
        assert!(root.join("drive_c/game").exists());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn bundled_component_conflicts_and_modified_files_are_refused() {
        let base = temp_base("conflict");
        let root = base.join("prefix");
        create_prefix(&root);
        let assets = create_component_assets(&base, b"component-font-bytes");
        let target = root.join("drive_c/windows/Fonts/UmeGothicO5.ttf");
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, b"unrelated-existing-content").unwrap();
        let service = PcEngineMaintenanceService::with_directory_assets(&root, &assets);
        let status = service
            .list_runtime_components(&["cjk_fonts"])
            .unwrap()
            .remove(0);
        assert!(status.available && !status.installed);
        assert!(!status.installable && !status.removable);
        assert_eq!(status.detail, "目标位置存在非本组件文件，不会覆盖或删除");
        assert!(
            service
                .install_runtime_component("cjk_fonts")
                .unwrap_err()
                .contains("exists with different content")
        );
        assert_eq!(fs::read(&target).unwrap(), b"unrelated-existing-content");

        fs::remove_file(&target).unwrap();
        service.install_runtime_component("cjk_fonts").unwrap();
        fs::write(&target, b"user-modified").unwrap();
        let error = service.remove_runtime_component("cjk_fonts").unwrap_err();
        assert!(error.contains("refusing to delete unrelated content"));
        assert_eq!(fs::read(&target).unwrap(), b"user-modified");
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn bundled_component_rejects_tampered_payload() {
        let base = temp_base("tampered");
        let root = base.join("prefix");
        create_prefix(&root);
        let assets = create_component_assets(&base, b"component-font-bytes");
        fs::write(
            assets.join("flutter_assets/assets/components/font.bin"),
            b"tampered",
        )
        .unwrap();
        let service = PcEngineMaintenanceService::with_directory_assets(&root, &assets);
        let status = service
            .list_runtime_components(&["cjk_fonts"])
            .unwrap()
            .remove(0);
        assert!(!status.available && !status.installed);
        assert!(!status.installable && !status.removable);
        assert_eq!(status.detail, "组件清单或随包文件校验失败，操作已禁用");
        assert!(
            service
                .install_runtime_component("cjk_fonts")
                .unwrap_err()
                .contains("hash mismatch")
        );
        assert!(!root.join("drive_c/windows/Fonts/UmeGothicO5.ttf").exists());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn embedded_manifest_catalog_reports_real_bundled_assets() {
        let service = PcEngineMaintenanceService::from_environment();
        let catalog = service.load_asset_catalog("x86_64").unwrap();
        assert_eq!(catalog.selected_abi, "x86_64");
        assert_eq!(catalog.entries.len(), 6);
        assert_eq!(catalog.entries[1].label, "Wine 11.11");
        assert!(!catalog.has_verified_runtime());
        assert_eq!(
            catalog.entries[1].state,
            crate::pc_engine_asset_catalog::PcEngineAssetState::ProofRequired
        );
    }
}
