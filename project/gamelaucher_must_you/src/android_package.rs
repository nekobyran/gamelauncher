//! Android direct exporter shared by the desktop and device packaging jobs.
//! The template is executable input. Keep its DEX, resources and runtime assets
//! byte-for-byte except for the explicitly edited identities, loader and icons.
mod icon;
pub(crate) mod payload;
mod signing;
mod wine;

use crate::{
    apk_binary::{self, Identity},
    package_editor::{GameEngineType, sanitize_file_name_component},
    package_executor::PackageJobSpec,
    runtime_packaging_shell::AndroidPackagingTemplateOverride,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{BufWriter, Read, Write},
    path::{Path, PathBuf},
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const WINE_MANIFEST: &str = "assets/gamelaucher_packed_game/manifest.json";
const WINE_MARKER: &str = "assets/gamelaucher_packed_game/launcher-owned-template.json";
const FLUTTER_MANIFEST: &str = "assets/flutter_assets/assets/packaged_game/manifest.json";

pub struct Artifact {
    pub path: PathBuf,
    pub bytes: u64,
    pub installer_opened: bool,
    pub installer_error: Option<String>,
    pub evidence: Value,
}

fn read_entry(apk: &mut ZipArchive<File>, name: &str) -> Result<Vec<u8>> {
    let mut entry = apk
        .by_name(name)
        .with_context(|| format!("打包壳缺少 {name}"))?;
    let mut data = Vec::new();
    entry.read_to_end(&mut data)?;
    Ok(data)
}

fn ignored(name: &str, engine: GameEngineType, abi: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if let Some(leaf) = lower.strip_prefix("meta-inf/") {
        return !leaf.contains('/')
            && (leaf == "manifest.mf"
                || leaf.starts_with("sig-")
                || [".sf", ".rsa", ".dsa", ".ec"]
                    .iter()
                    .any(|ext| leaf.ends_with(ext)));
    }
    if let Some(path) = name.strip_prefix("lib/") {
        if path.split('/').next() != Some(abi) {
            return true;
        }
        if !engine.uses_wine_compatibility_runtime()
            && let Some(lib) = path.split('/').next_back()
        {
            return match lib.to_ascii_lowercase().as_str() {
                "libengine_api.so" | "libomp.so" => engine != GameEngineType::Kr2,
                "libonsyuri.so" => engine != GameEngineType::Ons,
                "libeasyrpg_android.so" => engine != GameEngineType::Rpg,
                "libsdl2.so" => !matches!(engine, GameEngineType::Kr2 | GameEngineType::Ons),
                _ => false,
            };
        }
    }
    name.starts_with("assets/gamelaucher_packed_game/")
        || name.starts_with("assets/flutter_assets/assets/packaged_game/")
        || name.starts_with("assets/flutter_assets/assets/test_games/")
        || name.starts_with("assets/flutter_assets/assets/engines/windows/")
        || (name.starts_with("assets/flutter_assets/assets/engines/rpg/")
            && (engine != GameEngineType::Rpg || lower.ends_with(".apk")))
}

fn metadata(
    spec: &PackageJobSpec,
    id: &Identity<'_>,
    payload: &payload::Payload,
    template: &AndroidPackagingTemplateOverride,
    icon: &icon::Icon,
) -> Value {
    let m = &spec.manifest;
    let mut result = json!({
        "packageFormat":1,"source":"GameLaucherAndroidOnDevicePackager",
        "title":id.title,"safeName":sanitize_file_name_component(id.title),
        "gameAssetRoot":"assets/packaged_game/files","startFile":payload.entry,
        "packageContentHashAlgorithm":"sha256",
        "packageContentFingerprintSchema":"normalized-relative-path-size-sha256/v1",
        "packageContentFingerprint":payload.fingerprint,
        "runtimeMutablePolicySchema":"explicit-renpy-runtime-mutable-paths/v1",
        "runtimeMutableFileCount":payload.files.iter().filter(|f|f["runtimeMutable"]==true).count(),
        "autoLaunch":true,"directGameMode":true,"hideGameLibrary":true,
        "slimFlutterApplication":!spec.result.engine.uses_wine_compatibility_runtime(),
        "includesSelectedEngineOnly":true,
        "directPackageSelectedAndroidAbis":[template.selected_android_abi],
        "directPackageSelectedAndroidAbiSummary":template.selected_android_abi,
        "template":template.template_kind, "packageIconMode":icon.mode,
        "androidOnDevicePackager":{"enabled":cfg!(target_os="android"),
            "signer":if cfg!(target_os="android"){"apksig-runtime"}else{"apksigner"},
            "reusesCurrentApplicationId":false,"customIdentityAndIconSupported":true,"multiEngine":false},
        "builtAt":m["createdAt"],
    });
    // Host file paths and private request storage are not game assets.
    for key in [
        "engine",
        "runtimeVariant",
        "requestedEngine",
        "selectedEngine",
        "engineSelection",
        "autoDetectedEngine",
        "gameKind",
        "selectedGameSourceKind",
        "selectedStartFile",
        "selectedStartFileKind",
        "selectedStartFileSource",
        "autoDetectStartFileAttempted",
        "packageApplicationId",
        "packageGameTitle",
        "packageMetadataSource",
        "packageVersionName",
        "packageVersionCode",
        "packageMinSdk",
        "packageTargetSdk",
        "packageCompileSdk",
        "packageOutputFormat",
        "packageSigningMode",
        "androidPackageParametersSource",
        "packageCompileSdkEditable",
        "packageOutputFormatEditable",
        "packageSigningModeEditable",
        "builtInVirtualControlProfile",
        "builtInVirtualControlProfileCodec",
        "builtInVirtualControlProfileEnabled",
        "runtimeReadiness",
        "runtimeSettingsSnapshot",
    ] {
        if let Some(v) = m.get(key) {
            result[key] = v.clone();
        }
    }
    // The Flutter loader checks source/staging consistency before extraction.
    // Persist the embedded location, not an absolute path on the build machine.
    if !spec.result.engine.uses_wine_compatibility_runtime() {
        let root = result["gameAssetRoot"].clone();
        result["selectedGamePath"] = root.clone();
        result["selectedGameStagingPath"] = root.clone();
        result["selectedGameSourcePath"] = if result["selectedGameSourceKind"] == "zip-archive" {
            json!(format!("{}.zip", sanitize_file_name_component(id.title)))
        } else {
            root
        };
    }
    if let Some(snapshot) = result["runtimeSettingsSnapshot"].as_object_mut() {
        for key in [
            "selectedEngineAssetPath",
            "selectedAndroidAbiNativeLibSizeMatrix",
        ] {
            snapshot.remove(key);
        }
    }
    result
}

pub(crate) fn required_libraries(engine: GameEngineType) -> &'static [&'static str] {
    match engine {
        GameEngineType::Kr2 => &crate::runtime_packaging_shell::KRKR_REQUIRED_NATIVE_LIBRARIES,
        GameEngineType::Ons => &["libonsyuri.so", "libsdl2.so"],
        GameEngineType::Rpg => &["libeasyrpg_android.so"],
        _ => &[],
    }
}

fn proper_entry(root: &Path, relative: &str) -> PathBuf {
    if root.is_file() {
        root.to_owned()
    } else {
        root.join(relative)
    }
}

fn write_unsigned(
    spec: &PackageJobSpec,
    template: &AndroidPackagingTemplateOverride,
    id: &Identity<'_>,
    unsigned: &Path,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<Value> {
    let engine = spec.result.engine;
    let wine = engine.uses_wine_compatibility_runtime();
    let abi = template.selected_android_abi.as_str();
    ensure!(
        spec.result.selected_android_abis.len() == 1
            && spec.result.selected_android_abis[0].native_abi() == abi,
        "打包壳与所选 ABI 不符"
    );
    let game_root = Path::new(spec.manifest["gamePath"].as_str().context("缺少游戏来源")?);
    let start = spec.manifest["startFile"]
        .as_str()
        .context("缺少启动文件")?;
    let entry_path = proper_entry(game_root, start);
    ensure!(entry_path.is_file(), "找不到启动文件 {start}");
    ensure!(
        !unsigned
            .parent()
            .context("没有打包暂存目录")?
            .canonicalize()?
            .starts_with(game_root.canonicalize()?),
        "安装包输出目录不能位于游戏目录内"
    );
    let mut source = ZipArchive::new(File::open(&template.base_apk_path)?)?;
    let names: HashSet<_> = source.file_names().map(str::to_owned).collect();
    let mut direct = Value::Null;
    if wine {
        direct = serde_json::from_slice(&read_entry(&mut source, WINE_MANIFEST)?)?;
        let marker = serde_json::from_slice(&read_entry(&mut source, WINE_MARKER)?)?;
        wine::check_shell(&direct, &marker, abi, &names)?;
        if abi == "arm64-v8a" && direct["runtime"]["containerVariant"] == "glibc" {
            crate::package_editor::validate_glibc_id(id.application_id)?;
        }
        wine::configure_wrapper(
            &mut direct,
            &spec.manifest["runtimeSettingsSnapshot"],
            &names,
        )?;
    }
    let edited = apk_binary::rewrite_manifest(
        &read_entry(&mut source, "AndroidManifest.xml")?,
        &template.template_application_id,
        id,
        &template.launcher_activity,
    )?;
    let mut arsc = read_entry(&mut source, "resources.arsc")?;
    let mut icon_paths = apk_binary::rewrite_resources(
        &mut arsc,
        &template.template_application_id,
        id.application_id,
        &edited.icons,
    )?;
    let mut icon = icon::Icon::load(
        spec.manifest["packageIconSourcePath"].as_str(),
        wine.then_some(entry_path.as_path()),
    )?;
    let foregrounds = if !wine && icon.image.is_some() {
        icon::flutter_targets(&mut source, &mut icon_paths)?
    } else {
        HashSet::new()
    };
    if icon.image.is_some() && icon_paths.is_empty() {
        ensure!(icon.mode != "custom", "打包壳未提供可替换的启动图标");
        icon.image = None;
        icon.mode = "template-default";
        icon.fallback = Some("模板没有可替换的 PNG 图标".into());
    }
    let mut writer = ZipWriter::new(BufWriter::with_capacity(
        1024 * 1024,
        File::create_new(unsigned)?,
    ));
    let mut copied = HashSet::new();
    let mut libraries = HashSet::new();
    let mut icons_changed = 0usize;
    let mut raw_entries = 0usize;
    let mut loader_bound = false;
    let mut paths = vec![template.base_apk_path.as_str()];
    paths.extend(template.split_apk_paths.iter().map(String::as_str));
    for (part, path) in paths.iter().enumerate() {
        if part > 0 {
            source = ZipArchive::new(File::open(path)?)?;
        }
        for i in 0..source.len() {
            let mut file = source.by_index(i)?;
            let name = file.name().to_owned();
            if file.is_dir()
                || ignored(&name, engine, abi)
                || (part > 0 && matches!(name.as_str(), "AndroidManifest.xml" | "resources.arsc"))
            {
                continue;
            }
            ensure!(
                file.enclosed_name().is_some() && !name.contains('\\'),
                "模板包含无效路径 {name}"
            );
            ensure!(copied.insert(name.clone()), "模板分包包含重复条目 {name}");
            if name.starts_with("lib/") && name.ends_with(".so") && file.size() > 0 {
                libraries.insert(name.rsplit('/').next().unwrap().to_ascii_lowercase());
            }
            let replacement = match name.as_str() {
                "AndroidManifest.xml" => Some(edited.bytes.as_slice()),
                "resources.arsc" => Some(arsc.as_slice()),
                _ => None,
            };
            let options = SimpleFileOptions::default().compression_method(file.compression());
            if let Some(data) = replacement {
                writer.start_file(
                    &name,
                    if name == "resources.arsc" {
                        options
                            .compression_method(CompressionMethod::Stored)
                            .with_alignment(4)
                    } else {
                        options
                    },
                )?;
                writer.write_all(data)?;
            } else if name == "lib/arm64-v8a/libbox64.so"
                && direct["runtime"]["containerVariant"] == "glibc"
            {
                let mut data = Vec::new();
                file.read_to_end(&mut data)?;
                wine::bind_loader(&mut data, id.application_id)?;
                writer.start_file(&name, options.with_alignment(16384))?;
                writer.write_all(&data)?;
                loader_bound = true;
            } else if (icon_paths.contains(&name) || foregrounds.contains(&name))
                && let Some(image) = &icon.image
            {
                let mut old = Vec::new();
                file.read_to_end(&mut old)?;
                let rendered = icon::render(image, &old, foregrounds.contains(&name))?;
                writer.start_file(&name, options)?;
                writer.write_all(&rendered)?;
                icons_changed += 1;
            } else {
                writer.raw_copy_file(file)?;
                raw_entries += 1;
            }
        }
    }
    if icon.image.is_some() {
        ensure!(
            icons_changed == icon_paths.len() + foregrounds.len(),
            "模板图标资源缺失"
        );
    }
    if !wine {
        for &lib in ["libapp.so", "libflutter.so"]
            .iter()
            .chain(required_libraries(engine))
        {
            ensure!(libraries.contains(lib), "所选引擎缺少 {abi}/{lib}");
        }
    }
    progress(0.49, "正在写入游戏文件");
    let payload = payload::write(
        &mut writer,
        game_root,
        start,
        wine,
        &direct["gameAssetCompression"],
        progress,
    )?;
    let mut data = metadata(spec, id, &payload, template, &icon);
    let evidence = json!({"gameFiles":payload.files.len(),"aliasFiles":payload.aliases,"gameBytes":payload.total,
        "physicalGameBytes":payload.physical,"unchangedTemplateEntries":raw_entries,"loaderBound":loader_bound,
        "iconMode":icon.mode,"iconsChanged":icons_changed,"iconFallback":icon.fallback,"abi":abi,
        "package":id.application_id,"startFile":payload.entry,"v2":true,"v3":true});
    let name = if wine {
        data = wine::manifest(direct, data, id, payload, &entry_path)?;
        WINE_MANIFEST
    } else {
        data["files"] = Value::Array(payload.files);
        FLUTTER_MANIFEST
    };
    let bytes = serde_json::to_vec(&data)?;
    ensure!(
        !wine || bytes.len() <= 1024 * 1024,
        "游戏清单超过 Wine 安装器的 1 MiB 上限"
    );
    writer.start_file(
        name,
        SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
    )?;
    writer.write_all(&bytes)?;
    writer.finish()?.flush()?;
    Ok(evidence)
}

pub fn export(
    spec: &PackageJobSpec,
    template: &AndroidPackagingTemplateOverride,
    output: &Path,
    mut progress: impl FnMut(f32, &str),
) -> Result<Artifact> {
    let id = Identity::read(
        &spec.manifest,
        spec.result.engine.uses_wine_compatibility_runtime(),
    )?;
    fs::create_dir_all(output)?;
    #[cfg(target_os = "android")]
    let workspace = crate::android_host::files_dir()
        .map_err(anyhow::Error::msg)?
        .join("packaging-work");
    #[cfg(not(target_os = "android"))]
    let workspace = output.to_owned();
    fs::create_dir_all(&workspace)?;
    let work = tempfile::Builder::new()
        .prefix(".package-")
        .tempdir_in(workspace)?;
    let unsigned = work.path().join("game.unsigned.apk");
    let signed = work.path().join("game.signed.apk");
    let evidence = write_unsigned(spec, template, &id, &unsigned, &mut progress)?;
    progress(0.87, "正在对齐并签名");
    signing::sign(&unsigned, &signed, &id, &template.launcher_activity)?;
    progress(0.99, "正在保存安装包");
    let bytes = signed.metadata()?.len();
    let file_name = format!(
        "{}-{}-{}-{}.apk",
        sanitize_file_name_component(id.title),
        spec.result.engine.id(),
        id.version
            .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "-"),
        template.selected_android_abi
    );
    let mut path = output.join(&file_name);
    if path.exists() {
        path = output.join(format!("{}-{file_name}", spec.initial_task.id));
        if path.exists() {
            bail!("同名安装包已存在 {}", path.display());
        }
    }
    #[cfg(target_os = "android")]
    {
        let mut public = tempfile::Builder::new()
            .suffix(".partial")
            .tempfile_in(output)?;
        let mut input = File::open(&signed)?;
        ensure!(
            std::io::copy(&mut input, public.as_file_mut())? == bytes,
            "复制到公共下载目录时安装包大小不匹配"
        );
        public.as_file_mut().sync_all()?;
        public.persist(&path)?;
    }
    #[cfg(not(target_os = "android"))]
    fs::rename(&signed, &path)?;
    work.close()
        .context("安装包已生成，无法移除本次打包临时目录")?;
    #[cfg(target_os = "android")]
    let (installer_opened, installer_error) =
        match crate::android_host::package_operation("install", &json!({"path":path})) {
            Ok(Value::Bool(true)) => (true, None),
            Ok(_) => (false, Some("未找到可用的系统安装器".to_owned())),
            Err(error) => (false, Some(error)),
        };
    #[cfg(not(target_os = "android"))]
    let (installer_opened, installer_error) = (false, None);
    Ok(Artifact {
        path,
        bytes,
        installer_opened,
        installer_error,
        evidence,
    })
}
