//! Rust port of the Flutter `RuntimePackagingShellService`.
//!
//! Flutter resolves the Android packaging shell at packaging time: for every
//! engine that has an independent shell component it looks up the installed
//! APK for the target ABI, installs the component from the project release
//! when missing, and returns an `AndroidPackagingTemplateOverride` describing
//! the template. KRKR additionally needs the standalone runtime's native
//! libraries as a synthetic split APK.

use std::{
    collections::HashSet,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use serde_json::{Value, json};
use zip::{ZipArchive, ZipWriter};

use crate::{
    android_package::payload::add_engine_libraries,
    package_editor::{AndroidAbi, GameEngineType},
    runtime_component_manager::{
        InstallOutcome, InstallProgress, InstallRequest, InstallTarget,
        install_component_for_target,
    },
    runtime_components::{
        RuntimeComponentDescriptor, RuntimeComponentSource, RuntimePlatform, component,
    },
};

pub const KRKR_RUNTIME_ID: &str = "krkr";
pub const KRKR_REQUIRED_NATIVE_LIBRARIES: [&str; 4] = [
    "libengine_api.so",
    "libsdl2.so",
    "libomp.so",
    "libc++_shared.so",
];

/// Flutter `AndroidPackagingTemplateOverride` fields, same wire names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AndroidPackagingTemplateOverride {
    pub base_apk_path: String,
    pub template_kind: String,
    pub launcher_activity: String,
    pub template_application_id: String,
    pub selected_android_abi: String,
    pub split_apk_paths: Vec<String>,
}

impl AndroidPackagingTemplateOverride {
    pub fn to_contract_json(&self) -> Value {
        json!({
            "baseApkPath": self.base_apk_path,
            "templateKind": self.template_kind,
            "launcherActivity": self.launcher_activity,
            "templateApplicationId": self.template_application_id,
            "selectedAndroidAbi": self.selected_android_abi,
            "splitApkPaths": self.split_apk_paths,
        })
    }
}

/// Flutter `RuntimePackagingShellService.descriptorFor`.
pub fn descriptor_for(
    engine: GameEngineType,
) -> Result<&'static RuntimeComponentDescriptor, String> {
    let id = match engine {
        GameEngineType::RpgRgss
        | GameEngineType::Renpy
        | GameEngineType::Godot
        | GameEngineType::Siglus
        | GameEngineType::Windows => "wine-android-shell",
        GameEngineType::Kr2 => "krkr-android-shell",
        GameEngineType::Ons => "ons-android-shell",
        GameEngineType::Rpg => "easyrpg-android-shell",
        GameEngineType::WebOther => "webview-android-shell",
        other => {
            return Err(format!("{} 尚无独立的 Android 打包壳组件", other.label()));
        }
    };
    component(id).ok_or_else(|| format!("未知打包壳组件：{id}"))
}

/// Flutter `_findSingleApk`: exactly one APK file below the installed
/// component directory, otherwise none.
pub fn find_single_apk(directory: &Path) -> Option<PathBuf> {
    let mut matches = Vec::new();
    collect_apks(directory, &mut matches, 0);
    if matches.len() == 1 {
        matches.pop()
    } else {
        None
    }
}

fn collect_apks(directory: &Path, matches: &mut Vec<PathBuf>, depth: usize) {
    if depth > 16 || matches.len() > 1 {
        return;
    }
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            collect_apks(&entry.path(), matches, depth + 1);
        } else if file_type.is_file()
            && entry
                .path()
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("apk"))
        {
            matches.push(entry.path());
        }
    }
}

/// Flutter `RuntimeComponentManager.findInstalledArtifact` for a shell:
/// scans installed component directories for the requested platform and ABI
/// and verifies the installed manifest before accepting its payload.
pub fn find_installed_shell_apk(
    support_root: &Path,
    descriptor: &RuntimeComponentDescriptor,
    abi: &str,
) -> Option<PathBuf> {
    let component_root = support_root
        .join("components")
        .join(descriptor.kind.wire_name())
        .join(descriptor.id);
    if !component_root.is_dir() {
        return None;
    }
    let mut versions: Vec<PathBuf> = fs::read_dir(&component_root)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir() && !path.is_symlink())
        .collect();
    versions.sort_by_key(|path| {
        std::cmp::Reverse(
            path.join("android")
                .join(abi)
                .join("installed-manifest.json")
                .metadata()
                .and_then(|m| m.modified())
                .ok(),
        )
    });
    for version_dir in versions {
        let directory = version_dir
            .join(RuntimePlatform::Android.wire_name())
            .join(abi);
        let Ok(data) = fs::read(directory.join("installed-manifest.json")) else {
            continue;
        };
        let Ok(value) = serde_json::from_slice::<Value>(&data) else {
            continue;
        };
        if value.get("schemaVersion").and_then(Value::as_u64) != Some(2)
            || value.get("id").and_then(Value::as_str) != Some(descriptor.id)
            || value.get("kind").and_then(Value::as_str) != Some(descriptor.kind.wire_name())
            || value.get("platform").and_then(Value::as_str) != Some("android")
            || value.get("abi").and_then(Value::as_str) != Some(abi)
        {
            continue;
        }
        if let Some(apk) = find_single_apk(&directory) {
            if let Some(size) = value["sizeBytes"].as_u64()
                && !apk.metadata().is_ok_and(|m| m.len() == size)
            {
                continue;
            }
            return Some(apk);
        }
    }
    None
}

/// Look for a project-provided template before resolving downloadable components.
/// Windows can keep using the existing SDK build for a target without a local shell.
pub fn local_template(
    support_root: &Path,
    engine: GameEngineType,
    target: AndroidAbi,
) -> Result<Option<PathBuf>, String> {
    let abi = target.native_abi();
    let id = if engine.uses_android_web_runtime() {
        "webview-android-shell"
    } else {
        descriptor_for(engine)?.id
    };
    let name = format!("{id}-{abi}.apk");
    #[cfg(not(target_os = "android"))]
    {
        if let Some(path) = std::env::var_os("GAMELAUNCHER_ANDROID_SHELL").filter(|s| !s.is_empty())
        {
            let file = PathBuf::from(path);
            if !file.is_file() {
                return Err(format!("指定打包壳不存在 {}", file.display()));
            }
            return Ok(Some(file));
        }
        if let Some(dir) = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_owned))
        {
            let file = dir.join("packaging-shell").join(&name);
            if file.is_file() {
                return Ok(Some(file));
            }
        }
    }
    #[cfg(target_os = "android")]
    {
        let asset = crate::android_host::package_operation("shell", &json!({"name":name}))?;
        if let Some(path) = asset.as_str().filter(|s| !s.is_empty()) {
            return Ok(Some(PathBuf::from(path)));
        }
    }
    let local = support_root.join("packaging-shell").join(&name);
    if local.is_file() {
        return Ok(Some(local));
    }
    let installed = component(id).and_then(|d| find_installed_shell_apk(support_root, d, abi));
    if installed.is_none() && engine.uses_android_web_runtime() {
        // The official thin host already contains the WebView plugins. Its
        // KRKR engine lives in a separate split that web games do not use.
        return local_template(support_root, GameEngineType::Kr2, target);
    }
    Ok(installed)
}

fn bundled_krkr_libraries(
    engine: GameEngineType,
    target: AndroidAbi,
) -> Result<Option<PathBuf>, String> {
    if engine != GameEngineType::Kr2 {
        return Ok(None);
    }
    #[cfg(target_os = "android")]
    let libs = {
        if target.native_abi() != crate::runtime_components::client_target().1 {
            return Ok(None);
        }
        crate::android_host::native_library_dir()?
    };
    #[cfg(not(target_os = "android"))]
    let libs = std::env::current_exe()
        .map_err(|error| error.to_string())?
        .parent()
        .ok_or("无法确定启动器目录。")?
        .join("packaging-shell")
        .join(KRKR_RUNTIME_ID)
        .join(target.native_abi());
    let complete = [
        "libengine_api.so",
        "libSDL2.so",
        "libomp.so",
        "libc++_shared.so",
    ]
    .iter()
    .all(|name| libs.join(name).is_file());
    Ok(complete.then_some(libs))
}

pub fn ensure_android_shell(
    support_root: &Path,
    engine: GameEngineType,
    abi: AndroidAbi,
    local: Option<PathBuf>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(InstallProgress),
) -> Result<AndroidPackagingTemplateOverride, String> {
    let abi_name = abi.native_abi();
    let source = RuntimeComponentSource::Project;
    let template = if let Some(path) = local {
        path
    } else {
        // The official ARM64 thin Flutter host contains the WebView runtime.
        // It is not the Rust NativeActivity that's currently running.
        let descriptor = if engine.uses_android_web_runtime() {
            descriptor_for(GameEngineType::Kr2)?
        } else {
            descriptor_for(engine)?
        };
        let installed =
            install_shell(support_root, descriptor, abi_name, source, cancel, progress)?;
        find_single_apk(&installed.directory).ok_or_else(|| {
            format!(
                "{} 安装完成但未找到唯一的已校验 APK",
                descriptor.display_name
            )
        })?
    };
    let wine = engine.uses_wine_compatibility_runtime();
    let mut result = AndroidPackagingTemplateOverride {
        base_apk_path: template.to_string_lossy().into_owned(),
        template_kind: if wine {
            "launcherOwnedWindowsDirectTemplate"
        } else {
            "currentApplicationApk"
        }
        .into(),
        launcher_activity: if wine {
            "app.gamenative.MainActivityAliasDefault"
        } else {
            "org.github.gamelauncher.app.MainActivity"
        }
        .into(),
        template_application_id: if wine {
            "app.gamelauncher.template"
        } else {
            "org.github.gamelauncher.app"
        }
        .into(),
        selected_android_abi: abi_name.into(),
        split_apk_paths: Vec::new(),
    };
    let runtime = match engine {
        GameEngineType::Kr2 => KRKR_RUNTIME_ID,
        GameEngineType::Ons => "ons",
        GameEngineType::Rpg => "easyrpg",
        _ => return Ok(result),
    };
    let mut provided: HashSet<String> =
        existing_native_libraries(std::slice::from_ref(&template), abi_name)?
            .into_iter()
            .collect();
    let needed = crate::android_package::required_libraries(engine);
    if needed.iter().all(|name| provided.contains(*name)) {
        return Ok(result);
    }
    let descriptor = component(runtime).ok_or_else(|| format!("找不到引擎组件 {runtime}"))?;
    let cache = support_root.join("packaging-shell");
    let installed = crate::runtime_components::scan_installation(
        support_root,
        descriptor,
        (RuntimePlatform::Android, abi_name),
    );
    // An installed component takes priority. Newly downloaded raw bundles
    // follow exactly the same extraction path as an existing installation.
    let (root, from_host) = if let Some(install) = installed {
        (install.directory, false)
    } else if let Some(directory) = bundled_krkr_libraries(engine, abi)? {
        (directory, true)
    } else {
        (
            install_shell(support_root, descriptor, abi_name, source, cancel, progress)?.directory,
            false,
        )
    };
    let directory = if from_host {
        root
    } else if engine == GameEngineType::Kr2 && !root.join("payload/lib").is_dir() {
        let bundle = fs::read_dir(&root)
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|entry| entry.path())
            .find(|file| file.extension().is_some_and(|s| s == "zip"))
            .ok_or("已缓存的 KRKR 组件缺少原生库，请重新安装组件。")?;
        if let Some(split) = krkr_native_library_split(&[template], abi_name, &bundle, &cache)? {
            result
                .split_apk_paths
                .push(split.to_string_lossy().into_owned());
        }
        return Ok(result);
    } else {
        root.join("payload/lib")
    };
    fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
    let mut staging = tempfile::NamedTempFile::new_in(&cache).map_err(|e| e.to_string())?;
    let mut writer = ZipWriter::new(staging.as_file_mut());
    add_engine_libraries(&mut writer, &directory, abi_name, &mut provided, from_host)
        .map_err(|e| format!("{e:#}"))?;
    writer.finish().map_err(|e| e.to_string())?;
    for name in needed {
        if !provided.contains(*name) {
            return Err(format!("运行组件 {runtime} 缺少 {abi_name}/{name}"));
        }
    }
    let split = cache.join(format!("{runtime}-{abi_name}-native-libs.apk"));
    staging.persist(&split).map_err(|e| e.to_string())?;
    result
        .split_apk_paths
        .push(split.to_string_lossy().into_owned());
    Ok(result)
}

fn install_shell(
    support_root: &Path,
    descriptor: &'static RuntimeComponentDescriptor,
    abi_name: &str,
    source: RuntimeComponentSource,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(InstallProgress),
) -> Result<InstallOutcome, String> {
    let request = InstallRequest {
        component_id: descriptor.id.into(),
        source,
        manifest_url: None,
        force_reinstall: false,
    };
    install_component_for_target(
        support_root,
        &request,
        &InstallTarget::android(abi_name),
        cancel,
        |update| progress(update),
    )
}

/// Flutter `RuntimePackagingShellService._krkrNativeLibrarySplit`.
///
/// Returns `Ok(None)` when the effective APK paths already provide every
/// required native library for `abi`. Otherwise the missing libraries are
/// collected from the standalone KRKR runtime bundle's `payload/lib/*.so`
/// entries into `lib/<abi>/<name>` and written as a cached split APK.
pub fn krkr_native_library_split(
    effective_apk_paths: &[PathBuf],
    abi: &str,
    runtime_bundle: &Path,
    cache_root: &Path,
) -> Result<Option<PathBuf>, String> {
    let provided = existing_native_libraries(effective_apk_paths, abi)?;
    if KRKR_REQUIRED_NATIVE_LIBRARIES
        .iter()
        .all(|name| provided.iter().any(|existing| existing == name))
    {
        return Ok(None);
    }
    if abi != "arm64-v8a" {
        return Err(format!(
            "KRKR 官方 Android 运行时仅提供 arm64-v8a，当前选择 {abi}"
        ));
    }
    let file = fs::File::open(runtime_bundle)
        .map_err(|error| format!("无法打开 KRKR 运行时 {}：{error}", runtime_bundle.display()))?;
    let mut archive =
        ZipArchive::new(file).map_err(|error| format!("KRKR 运行时归档无效：{error}"))?;
    let mut split = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("读取 KRKR 运行时条目失败：{error}"))?;
        if !entry.is_file() {
            continue;
        }
        let name = entry.name().replace('\\', "/");
        let Some(rest) = name
            .strip_prefix("payload/lib/")
            .or_else(|| strip_prefix_ignore_case(&name, "payload/lib/"))
        else {
            continue;
        };
        if rest.is_empty() || rest.contains('/') || !rest.to_ascii_lowercase().ends_with(".so") {
            continue;
        }
        if provided.contains(&rest.to_ascii_lowercase()) {
            continue;
        }
        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .map_err(|error| format!("读取 KRKR 原生库 {rest} 失败：{error}"))?;
        split.push((rest.to_owned(), bytes));
    }
    if split.is_empty() {
        return Err(format!(
            "KRKR 运行时 {} 不含 payload/lib 原生库",
            runtime_bundle.display()
        ));
    }
    fs::create_dir_all(cache_root).map_err(|error| format!("无法创建打包壳缓存目录：{error}"))?;
    let output = cache_root.join(format!("krkr-{abi}-native-libs.apk"));
    let staging = cache_root.join(format!(
        "krkr-{abi}-native-libs-{}-{}.tmp",
        std::process::id(),
        nonce()
    ));
    let write_result = (|| -> Result<(), String> {
        let file = fs::File::create(&staging)
            .map_err(|error| format!("无法创建 KRKR 原生库拆分 APK：{error}"))?;
        let mut writer = ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in &split {
            let entry_name = format!("lib/{abi}/{name}");
            writer
                .start_file(entry_name, options)
                .map_err(|error| format!("写入 KRKR 原生库条目失败：{error}"))?;
            writer
                .write_all(bytes)
                .map_err(|error| format!("写入 KRKR 原生库数据失败：{error}"))?;
        }
        writer
            .finish()
            .map_err(|error| format!("完成 KRKR 原生库拆分 APK 失败：{error}"))?;
        fs::rename(&staging, &output)
            .map_err(|error| format!("提交 KRKR 原生库拆分 APK 失败：{error}"))?;
        Ok(())
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&staging);
    }
    write_result?;
    Ok(Some(output))
}

fn strip_prefix_ignore_case<'a>(value: &'a str, prefix: &str) -> Option<&'a str> {
    if value.len() < prefix.len() || !value.is_char_boundary(prefix.len()) {
        return None;
    }
    value
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        .then(|| &value[prefix.len()..])
}

fn existing_native_libraries(apk_paths: &[PathBuf], abi: &str) -> Result<Vec<String>, String> {
    let prefix = format!("lib/{}/", abi.to_ascii_lowercase());
    let mut names = Vec::new();
    for apk_path in apk_paths {
        let file = fs::File::open(apk_path)
            .map_err(|error| format!("无法打开 APK {}：{error}", apk_path.display()))?;
        let mut archive = ZipArchive::new(file)
            .map_err(|error| format!("APK 归档无效 {}：{error}", apk_path.display()))?;
        for index in 0..archive.len() {
            let entry = archive
                .by_index(index)
                .map_err(|error| format!("读取 APK 条目失败：{error}"))?;
            if !entry.is_file() {
                continue;
            }
            let name = entry.name().replace('\\', "/").to_ascii_lowercase();
            if name.starts_with(&prefix) && name.ends_with(".so") {
                if let Some(base) = name.rsplit('/').next() {
                    if !names.iter().any(|existing| existing == base) {
                        names.push(base.to_owned());
                    }
                }
            }
        }
    }
    Ok(names)
}

fn nonce() -> u128 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn isolated_root() -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "gamelauncher-packaging-shell-{}-{}",
            std::process::id(),
            nonce()
        ));
        fs::create_dir_all(&root).expect("create root");
        root
    }

    fn zip_with(entries: &[(&str, &[u8])]) -> PathBuf {
        let path = isolated_root().join("fixture.zip");
        let file = fs::File::create(&path).expect("create zip fixture");
        let mut writer = ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in entries {
            writer.start_file(*name, options).expect("start entry");
            writer.write_all(bytes).expect("write entry");
        }
        writer.finish().expect("finish zip");
        path
    }

    #[test]
    fn descriptor_mapping_matches_flutter_catalog() {
        for engine in [
            GameEngineType::RpgRgss,
            GameEngineType::Renpy,
            GameEngineType::Godot,
            GameEngineType::Siglus,
            GameEngineType::Windows,
        ] {
            assert_eq!(descriptor_for(engine).unwrap().id, "wine-android-shell");
        }
        assert_eq!(
            descriptor_for(GameEngineType::Kr2).unwrap().id,
            "krkr-android-shell"
        );
        assert_eq!(
            descriptor_for(GameEngineType::Ons).unwrap().id,
            "ons-android-shell"
        );
        assert_eq!(
            descriptor_for(GameEngineType::Rpg).unwrap().id,
            "easyrpg-android-shell"
        );
        assert_eq!(
            descriptor_for(GameEngineType::WebOther).unwrap().id,
            "webview-android-shell"
        );
        for engine in [
            GameEngineType::Artemis,
            GameEngineType::Tyrano,
            GameEngineType::Rmmz,
            GameEngineType::Vn,
        ] {
            assert!(descriptor_for(engine).is_err());
        }
    }

    #[test]
    fn installed_shell_apk_is_found_for_target_abi() {
        let root = isolated_root();
        let directory = root
            .join("components")
            .join("shell")
            .join("wine-android-shell")
            .join("1.1.0")
            .join("android")
            .join("arm64-v8a");
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("shell.apk"), b"PK-fixture").unwrap();
        fs::write(
            directory.join("installed-manifest.json"),
            json!({
                "schemaVersion": 2,
                "id": "wine-android-shell",
                "kind": "shell",
                "version": "1.1.0",
                "platform": "android",
                "abi": "arm64-v8a",
                "payloadClass": "runner",
                "runnerApi": "wine-android-package-shell-v1",
                "requires": [],
                "installedAt": "2026-12-26T00:00:00Z"
            })
            .to_string(),
        )
        .unwrap();
        let descriptor = descriptor_for(GameEngineType::Windows).unwrap();
        let found = find_installed_shell_apk(&root, descriptor, "arm64-v8a").unwrap();
        assert_eq!(found, directory.join("shell.apk"));
        assert!(find_installed_shell_apk(&root, descriptor, "x86_64").is_none());
    }

    #[test]
    fn installed_shell_rejects_incomplete_manifest_and_multiple_apks() {
        let root = isolated_root();
        let descriptor = descriptor_for(GameEngineType::Ons).unwrap();
        let directory = root
            .join("components")
            .join("shell")
            .join("ons-android-shell")
            .join("1.1.0")
            .join("android")
            .join("arm64-v8a");
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("a.apk"), b"a").unwrap();
        assert!(find_installed_shell_apk(&root, descriptor, "arm64-v8a").is_none());
        fs::write(
            directory.join("installed-manifest.json"),
            json!({
                "schemaVersion": 2,
                "id": "ons-android-shell",
                "kind": "shell",
                "version": "1.1.0",
                "platform": "android",
                "abi": "arm64-v8a"
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(
            find_installed_shell_apk(&root, descriptor, "arm64-v8a").unwrap(),
            directory.join("a.apk")
        );
        fs::write(directory.join("b.apk"), b"b").unwrap();
        assert!(find_installed_shell_apk(&root, descriptor, "arm64-v8a").is_none());
    }

    #[test]
    fn krkr_split_collects_missing_payload_libraries() {
        let root = isolated_root();
        let base = zip_with(&[("lib/arm64-v8a/libsdl2.so", b"sdl")]);
        let bundle = zip_with(&[
            ("payload/lib/libengine_api.so", b"engine"),
            ("payload/lib/libomp.so", b"omp"),
            ("payload/lib/libc++_shared.so", b"cxx"),
            ("payload/lib/libsdl2.so", b"already-provided"),
            ("payload/lib/readme.txt", b"ignored"),
        ]);
        let cache = root.join("support").join("packaging-shell");
        let split = krkr_native_library_split(&[base], "arm64-v8a", &bundle, &cache)
            .unwrap()
            .expect("split apk");
        assert_eq!(split, cache.join("krkr-arm64-v8a-native-libs.apk"));
        let mut archive = ZipArchive::new(fs::File::open(&split).unwrap()).unwrap();
        let mut names: Vec<String> = (0..archive.len())
            .map(|index| archive.by_index(index).unwrap().name().to_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec![
                "lib/arm64-v8a/libc++_shared.so",
                "lib/arm64-v8a/libengine_api.so",
                "lib/arm64-v8a/libomp.so",
            ]
        );
    }

    #[test]
    fn krkr_split_skips_when_libraries_present_and_rejects_other_abis() {
        let root = isolated_root();
        let base = zip_with(&[
            ("lib/arm64-v8a/libengine_api.so", b"1"),
            ("lib/arm64-v8a/libsdl2.so", b"2"),
            ("lib/arm64-v8a/libomp.so", b"3"),
            ("lib/arm64-v8a/libc++_shared.so", b"4"),
        ]);
        let bundle = zip_with(&[("payload/lib/libengine_api.so", b"engine")]);
        let cache = root.join("cache");
        assert_eq!(
            krkr_native_library_split(&[base.clone()], "arm64-v8a", &bundle, &cache).unwrap(),
            None
        );
        let error = krkr_native_library_split(&[base], "x86_64", &bundle, &cache).unwrap_err();
        assert!(error.contains("仅提供 arm64-v8a"));
    }
}
