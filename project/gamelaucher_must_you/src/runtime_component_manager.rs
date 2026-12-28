//! Rust port of the Flutter runtime-component resolve/download/install path.
//!
//! The manager accepts local file pairs or HTTPS downloads, validates manifest
//! identity against the catalogue, limits archive traversal and extraction,
//! verifies the downloaded byte count, and writes the same installed manifest
//! layout used by the Flutter client.

use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use url::Url;
use zip::ZipArchive;

use crate::runtime_components::{
    LocalInstallIndex, RuntimeComponentDescriptor, RuntimeComponentSource, RuntimePlatform,
    component,
};

const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 20_000;
const MAX_COMPRESSION_RATIO: u64 = 1_000;
const REDIRECT_LIMIT: usize = 10;

#[derive(Clone, Debug)]
pub struct InstallRequest {
    pub component_id: String,
    pub source: RuntimeComponentSource,
    pub manifest_url: Option<String>,
    pub force_reinstall: bool,
}

/// Target platform and ABI of an install. Flutter's `RuntimeComponentManager`
/// accepts `targetPlatformOverride` / `targetAbiOverride` so packaging shells
/// can be resolved for the ABI being packaged instead of the running host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallTarget {
    pub platform: RuntimePlatform,
    pub abi: String,
}

impl InstallTarget {
    pub fn windows_x64() -> Self {
        Self {
            platform: RuntimePlatform::Windows,
            abi: "x64".into(),
        }
    }

    pub fn android(abi: &str) -> Self {
        Self {
            platform: RuntimePlatform::Android,
            abi: abi.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallOutcome {
    pub version: String,
    pub directory: PathBuf,
    pub reused: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallProgress {
    Download {
        received_bytes: u64,
        total_bytes: u64,
    },
    Verifying,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionStatus {
    pub component_id: String,
    pub repository_version: String,
    pub installed_version: Option<String>,
}

impl VersionStatus {
    pub fn installed(&self) -> bool {
        self.installed_version.is_some()
    }

    pub fn current(&self) -> bool {
        self.installed_version.as_deref() == Some(self.repository_version.as_str())
    }

    pub fn update_available(&self) -> bool {
        self.installed() && !self.current()
    }
}

#[derive(Clone, Debug)]
struct RuntimeArtifact {
    sha256: Option<String>,
    platform: String,
    abi: String,
    format: String,
    url: String,
    size_bytes: u64,
    max_installed_bytes: u64,
    file_name: String,
}

#[derive(Clone, Debug)]
struct RuntimeManifest {
    id: String,
    kind: String,
    version: String,
    payload_class: String,
    requires: Vec<String>,
    runner_api: String,
    tested_targets: Vec<(String, String)>,
    artifacts: Vec<RuntimeArtifact>,
}

fn cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        Err("运行组件下载已取消".into())
    } else {
        Ok(())
    }
}

pub fn install_component(
    support_root: &Path,
    request: &InstallRequest,
    cancel: &AtomicBool,
    progress: impl FnMut(InstallProgress),
) -> Result<InstallOutcome, String> {
    let (platform, abi) = crate::runtime_components::client_target();
    install_component_for_target(
        support_root,
        request,
        &InstallTarget {
            platform,
            abi: abi.to_owned(),
        },
        cancel,
        progress,
    )
}

pub fn install_component_for_target(
    support_root: &Path,
    request: &InstallRequest,
    target_spec: &InstallTarget,
    cancel: &AtomicBool,
    mut progress: impl FnMut(InstallProgress),
) -> Result<InstallOutcome, String> {
    cancelled(cancel)?;
    let descriptor = component(&request.component_id)
        .ok_or_else(|| format!("未知运行组件：{}", request.component_id))?;
    if !descriptor.supports_platform(target_spec.platform) {
        return Err(format!(
            "{} 不支持 {} 客户端",
            descriptor.display_name,
            target_spec.platform.wire_name()
        ));
    }
    if let Some(blocker) = descriptor.blocker {
        return Err(format!(
            "{} 当前不可下载：{blocker}",
            descriptor.display_name
        ));
    }

    let resolved = resolve_component(descriptor, request)?;
    let artifact = select_artifact_for_target(&resolved, target_spec)?;
    let target = component_directory(support_root, descriptor, &resolved, target_spec);
    if !request.force_reinstall
        && installed_is_usable(&target)
        && (artifact.format == "zip"
            || target
                .join(&artifact.file_name)
                .metadata()
                .is_ok_and(|file| file.is_file() && file.len() == artifact.size_bytes))
    {
        progress(InstallProgress::Download {
            received_bytes: artifact.size_bytes,
            total_bytes: artifact.size_bytes,
        });
        return Ok(InstallOutcome {
            version: resolved.version,
            directory: target,
            reused: true,
        });
    }

    let archive = download_artifact(
        support_root,
        descriptor,
        request.source,
        &artifact,
        cancel,
        &mut progress,
    )?;
    cancelled(cancel)?;
    progress(InstallProgress::Verifying);
    let result = install_archive(
        support_root,
        descriptor,
        &resolved,
        &target,
        &archive,
        target_spec,
        cancel,
    );
    if let Err(e) = fs::remove_file(&archive) {
        return Err(format!("无法清理组件下载文件 {} {e}", archive.display()));
    }
    result
}

/// Local imports use the same manifest contract and staged installer as a
/// download. The original file is never opened for writing or moved.
pub fn import_local_component(
    support_root: &Path,
    component_id: &str,
    manifest_path: &Path,
    artifact_path: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(InstallProgress),
) -> Result<InstallOutcome, String> {
    cancelled(cancel)?;
    let descriptor =
        component(component_id).ok_or_else(|| format!("未知运行组件。{component_id}"))?;
    let (platform, abi) = crate::runtime_components::client_target();
    if !descriptor.supports_platform(platform) {
        return Err(format!("{} 不支持当前平台。", descriptor.display_name));
    }
    let target_spec = InstallTarget {
        platform,
        abi: abi.to_owned(),
    };
    let manifest_file = local_file(manifest_path, "清单")?;
    let mut json = Vec::new();
    manifest_file
        .take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut json)
        .map_err(|error| format!("读取本地组件清单失败。{error}"))?;
    if json.is_empty() || json.len() as u64 > MAX_MANIFEST_BYTES {
        return Err("本地组件清单大小无效。".into());
    }
    let value =
        serde_json::from_slice(&json).map_err(|error| format!("无法解析组件清单。{error}"))?;
    let manifest = validate_manifest(descriptor, value)?;
    let artifact = select_artifact_for_target(&manifest, &target_spec)?;
    let target = component_directory(support_root, descriptor, &manifest, &target_spec);
    let source = local_file(artifact_path, "组件")?;
    let actual = source.metadata().map_err(|error| error.to_string())?.len();
    if actual != artifact.size_bytes {
        return Err(format!(
            "本地组件需要 {} 字节，所选文件为 {actual} 字节。",
            artifact.size_bytes
        ));
    }
    let imports = support_root.join("components").join(".imports");
    fs::create_dir_all(&imports).map_err(|error| format!("创建导入目录失败。{error}"))?;
    let mut verified = tempfile::NamedTempFile::new_in(&imports)
        .map_err(|error| format!("创建导入临时文件失败。{error}"))?;
    copy_payload(
        source,
        verified.as_file_mut(),
        &artifact,
        cancel,
        &mut progress,
    )?;
    cancelled(cancel)?;
    progress(InstallProgress::Verifying);
    let result = install_archive(
        support_root,
        descriptor,
        &manifest,
        &target,
        verified.path(),
        &target_spec,
        cancel,
    );
    verified
        .close()
        .map_err(|error| format!("清理导入临时文件失败。{error}"))?;
    result
}

fn local_file(path: &Path, label: &str) -> Result<File, String> {
    let info = path
        .symlink_metadata()
        .map_err(|error| format!("无法读取本地{label}。{error}"))?;
    if !info.is_file() {
        return Err(format!("本地{label}必须是普通文件，不能是目录或链接。"));
    }
    File::open(path).map_err(|error| format!("无法打开本地{label}。{error}"))
}

pub fn uninstall_component(support_root: &Path, component_id: &str) -> Result<bool, String> {
    let descriptor =
        component(component_id).ok_or_else(|| format!("未知运行组件：{component_id}"))?;
    let Some(release) = descriptor.trusted_release else {
        return Err(format!(
            "{} 没有可安全定位的固定版本清单",
            descriptor.display_name
        ));
    };
    let target = support_root
        .join("components")
        .join(descriptor.kind.wire_name())
        .join(descriptor.id)
        .join(release.version)
        .join("windows")
        .join("x64");
    if !target.starts_with(support_root) {
        return Err("运行组件目录越出应用数据目录".into());
    }
    if !target.exists() {
        return Ok(false);
    }
    if fs::symlink_metadata(&target)
        .map(|metadata| metadata.file_type().is_symlink())
        .unwrap_or(true)
    {
        return Err("拒绝删除链接形式的运行组件目录".into());
    }
    if !installed_is_usable(&target) {
        return Ok(false);
    }
    fs::remove_dir_all(&target).map_err(|error| format!("删除运行组件失败：{error}"))?;
    Ok(true)
}

pub fn check_component_version(
    support_root: &Path,
    component_id: &str,
) -> Result<VersionStatus, String> {
    let descriptor =
        component(component_id).ok_or_else(|| format!("未知运行组件：{component_id}"))?;
    let request = InstallRequest {
        component_id: component_id.into(),
        source: RuntimeComponentSource::Project,
        manifest_url: None,
        force_reinstall: false,
    };
    let resolved = resolve_component(descriptor, &request)?;
    let installed_version = LocalInstallIndex::scan(support_root.to_path_buf())
        .get(descriptor.id)
        .map(|installed| installed.version.clone());
    Ok(VersionStatus {
        component_id: descriptor.id.into(),
        repository_version: resolved.version,
        installed_version,
    })
}

fn resolve_component(
    descriptor: &RuntimeComponentDescriptor,
    request: &InstallRequest,
) -> Result<RuntimeManifest, String> {
    if let Some(release) = descriptor.trusted_release
        && request.source != RuntimeComponentSource::Custom
    {
        return Ok(RuntimeManifest {
            id: descriptor.id.into(),
            kind: descriptor.kind.wire_name().into(),
            version: release.version.into(),
            payload_class: descriptor.payload_class.into(),
            requires: descriptor
                .requires
                .iter()
                .map(|item| (*item).into())
                .collect(),
            runner_api: descriptor.runner_api.into(),
            tested_targets: vec![("windows".into(), "x64".into())],
            artifacts: vec![RuntimeArtifact {
                sha256: Some(release.sha256.into()),
                platform: "windows".into(),
                abi: "x64".into(),
                format: "zip".into(),
                url: release.artifact_url.into(),
                size_bytes: release.size_bytes,
                max_installed_bytes: release.max_installed_bytes,
                file_name: release.file_name.into(),
            }],
        });
    }
    let candidates = manifest_candidates(descriptor, request)?;
    let agent = network_agent()?;
    let mut errors = Vec::new();
    for candidate in candidates {
        match fetch_manifest(&agent, &candidate) {
            Ok(manifest) => match validate_manifest(descriptor, manifest) {
                Ok(manifest) => return Ok(manifest),
                Err(error) => errors.push(format!("{candidate}：{error}")),
            },
            Err(error) => errors.push(format!("{candidate}：{error}")),
        }
    }
    Err(format!(
        "无法获取 {} 的组件清单：{}",
        descriptor.display_name,
        errors.join("；")
    ))
}

fn manifest_candidates(
    descriptor: &RuntimeComponentDescriptor,
    request: &InstallRequest,
) -> Result<Vec<String>, String> {
    match request.source {
        RuntimeComponentSource::Project => {
            let direct = format!(
                "https://github.com/nekobyran/{}/releases/latest/download/{}",
                descriptor.repository, descriptor.manifest_asset_name
            );
            let mut candidates = vec![
                direct.clone(),
                format!(
                    "https://cdn.jsdelivr.net/gh/nekobyran/{}@main/{}",
                    descriptor.repository, descriptor.manifest_asset_name
                ),
            ];
            for prefix in [
                "https://gh-proxy.com/",
                "https://ui.ghproxy.cc/",
                "https://ghproxy.net/",
            ] {
                candidates.push(format!("{prefix}{direct}"));
            }
            Ok(candidates)
        }
        RuntimeComponentSource::Official => descriptor
            .official_manifest_url
            .map(|url| vec![url.to_owned()])
            .ok_or_else(|| format!("{} 没有声明官方清单地址", descriptor.id)),
        RuntimeComponentSource::Custom => {
            let raw = request
                .manifest_url
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| "Manifest 地址必须是完整 HTTPS URL".to_owned())?;
            validate_https_url(raw)?;
            Ok(vec![raw.to_owned()])
        }
    }
}

fn network_agent() -> Result<ureq::Agent, String> {
    Ok(ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(30))
        .redirects(0)
        .build())
}

fn fetch_manifest(agent: &ureq::Agent, raw: &str) -> Result<Value, String> {
    let response = open_validated(agent, raw)?;
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("读取组件清单失败：{error}"))?;
    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err("组件清单超过 1 MiB 上限".into());
    }
    serde_json::from_slice(&bytes).map_err(|error| format!("组件清单 JSON 无效：{error}"))
}

fn open_validated(agent: &ureq::Agent, raw: &str) -> Result<ureq::Response, String> {
    let initial = validate_https_url(raw)?;
    let initial_host = initial
        .host_str()
        .ok_or_else(|| "URL 缺少主机名".to_owned())?
        .to_ascii_lowercase();
    let mut current = initial;
    for _ in 0..=REDIRECT_LIMIT {
        let response = match agent.get(current.as_str()).call() {
            Ok(response) => response,
            Err(ureq::Error::Status(code, response)) if (300..400).contains(&code) => response,
            Err(ureq::Error::Status(code, _)) => {
                return Err(format!("下载服务器返回 HTTP {code}"));
            }
            Err(error) => return Err(format!("网络请求失败：{error}")),
        };
        let status = response.status();
        if (300..400).contains(&status) {
            let location = response
                .header("location")
                .ok_or_else(|| format!("HTTP {status} 响应缺少跳转地址"))?;
            let next = current
                .join(location)
                .map_err(|error| format!("无效的跳转地址：{error}"))?;
            validate_redirect(&next, &initial_host)?;
            current = next;
            continue;
        }
        if !(200..300).contains(&status) {
            return Err(format!("下载服务器返回 HTTP {status}"));
        }
        return Ok(response);
    }
    Err("下载跳转次数过多".into())
}

fn validate_https_url(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw).map_err(|error| format!("URL 无效：{error}"))?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("只允许不含凭据的完整 HTTPS URL".into());
    }
    Ok(url)
}

fn validate_redirect(url: &Url, initial_host: &str) -> Result<(), String> {
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("跳转地址必须是无凭据 HTTPS URL".into());
    }
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let allowed = host == initial_host
        || matches!(
            host.as_str(),
            "github.com" | "objects.githubusercontent.com" | "release-assets.githubusercontent.com"
        )
        || host.ends_with(".githubusercontent.com");
    if !allowed {
        return Err(format!("跳转主机不在允许范围：{host}"));
    }
    Ok(())
}

fn validate_manifest(
    descriptor: &RuntimeComponentDescriptor,
    value: Value,
) -> Result<RuntimeManifest, String> {
    let map = value
        .as_object()
        .ok_or_else(|| "manifest 必须是对象".to_owned())?;
    require_exact_keys(
        map,
        &[
            "schemaVersion",
            "id",
            "kind",
            "version",
            "payloadClass",
            "requires",
            "runnerApi",
            "testedTargets",
            "artifacts",
        ],
        &[],
        "manifest",
    )?;
    if map.get("schemaVersion").and_then(Value::as_u64) != Some(2) {
        return Err("不支持 manifest.schemaVersion".into());
    }
    let id = required_string(map, "id")?;
    if !valid_component_id(&id) {
        return Err("manifest.id 无效".into());
    }
    let version = required_string(map, "version")?;
    if !valid_version(&version) {
        return Err("manifest.version 无效".into());
    }
    let kind = required_string(map, "kind")?;
    if !matches!(kind.as_str(), "engine" | "model" | "shell") {
        return Err(format!("不支持的 manifest.kind：{kind}"));
    }
    let payload_class = required_string(map, "payloadClass")?;
    if !matches!(
        payload_class.as_str(),
        "weights" | "shader-pack" | "kernel-sdk" | "source" | "suite" | "runner"
    ) {
        return Err(format!("不支持的 payloadClass：{payload_class}"));
    }
    let requires = string_list(map.get("requires"), "requires")?;
    if requires.contains(&id) {
        return Err("manifest.requires 不能引用组件自身".into());
    }
    let mut unique_requires = std::collections::BTreeSet::new();
    if requires.iter().any(|item| !unique_requires.insert(item)) {
        return Err("manifest.requires 不能包含重复组件".into());
    }
    let runner_api = optional_string(map.get("runnerApi"), "runnerApi")?
        .ok_or_else(|| "非 source 载荷必须声明 runnerApi".to_owned())?;
    let targets_value = map
        .get("testedTargets")
        .and_then(Value::as_array)
        .ok_or_else(|| "manifest.testedTargets 必须是数组".to_owned())?;
    if targets_value.is_empty() {
        return Err("manifest.testedTargets 不能为空".into());
    }
    let mut tested_targets = Vec::new();
    for target in targets_value {
        let target_map = target
            .as_object()
            .ok_or_else(|| "testedTarget 必须是对象".to_owned())?;
        require_exact_keys(target_map, &["platform", "abi"], &[], "testedTarget")?;
        let platform = required_string(target_map, "platform")?;
        let abi = required_string(target_map, "abi")?;
        if !supported_target(&platform, &abi) {
            return Err(format!("不支持的 testedTarget：{platform}/{abi}"));
        }
        if tested_targets
            .iter()
            .any(|(left, right)| left == &platform && right == &abi)
        {
            return Err(format!("重复的 testedTarget：{platform}/{abi}"));
        }
        tested_targets.push((platform, abi));
    }
    let artifacts_value = map
        .get("artifacts")
        .and_then(Value::as_array)
        .ok_or_else(|| "manifest.artifacts 必须是数组".to_owned())?;
    if artifacts_value.is_empty() {
        return Err("manifest.artifacts 不能为空".into());
    }
    let mut artifacts = Vec::new();
    let mut selectors = std::collections::BTreeSet::new();
    for artifact in artifacts_value {
        let artifact_map = artifact
            .as_object()
            .ok_or_else(|| "artifact 必须是对象".to_owned())?;
        require_exact_keys(
            artifact_map,
            &[
                "platform",
                "abi",
                "format",
                "url",
                "sizeBytes",
                "maxInstalledBytes",
                "fileName",
            ],
            &["sha256"],
            "artifact",
        )?;
        let platform = required_string(artifact_map, "platform")?;
        let abi = required_string(artifact_map, "abi")?;
        if !valid_abi(&abi) || !supported_target(&platform, &abi) {
            return Err(format!("不支持的 artifact：{platform}/{abi}"));
        }
        if !selectors.insert(format!("{platform}/{abi}")) {
            return Err(format!("重复的 artifact 选择器：{platform}/{abi}"));
        }
        let format = required_string(artifact_map, "format")?;
        if !matches!(format.as_str(), "zip" | "apk" | "raw") {
            return Err(format!("不支持的 artifact.format：{format}"));
        }
        let url = required_string(artifact_map, "url")?;
        validate_https_url(&url)?;
        let size_bytes = positive_integer(artifact_map, "sizeBytes")?;
        let max_installed_bytes = positive_integer(artifact_map, "maxInstalledBytes")?;
        if size_bytes > 4 * 1024 * 1024 * 1024 {
            return Err("artifact.sizeBytes 超过 4 GiB 上限".into());
        }
        let file_name = required_string(artifact_map, "fileName")?;
        if !valid_file_name(&file_name) {
            return Err("artifact.fileName 必须是安全的基础文件名".into());
        }
        let sha256 = optional_string(artifact_map.get("sha256"), "artifact.sha256")?;
        if let Some(hash) = &sha256
            && (hash.len() != 64 || !hash.bytes().all(|c| c.is_ascii_hexdigit()))
        {
            return Err("组件清单中的 SHA-256 格式无效。".into());
        }
        artifacts.push(RuntimeArtifact {
            sha256,
            platform,
            abi,
            format,
            url,
            size_bytes,
            max_installed_bytes,
            file_name,
        });
    }
    for artifact in &artifacts {
        let portable = artifact.platform == "any" && artifact.abi == "universal";
        if portable && matches!(payload_class.as_str(), "runner" | "suite") {
            return Err("runner 与 suite 载荷不能使用通用便携构件".into());
        }
        if !portable && !tested_targets.contains(&(artifact.platform.clone(), artifact.abi.clone()))
        {
            return Err(format!(
                "artifact 选择器未在 testedTargets 中声明：{}/{}",
                artifact.platform, artifact.abi
            ));
        }
    }
    for (platform, abi) in &tested_targets {
        let has_exact = artifacts
            .iter()
            .any(|artifact| artifact.platform == *platform && artifact.abi == *abi);
        let has_portable = !matches!(payload_class.as_str(), "runner" | "suite")
            && artifacts
                .iter()
                .any(|artifact| artifact.platform == "any" && artifact.abi == "universal");
        if !has_exact && !has_portable {
            return Err(format!("testedTarget {platform}/{abi} 没有兼容构件"));
        }
    }
    let manifest = RuntimeManifest {
        id,
        kind,
        version,
        payload_class,
        requires,
        runner_api,
        tested_targets,
        artifacts,
    };
    validate_descriptor_contract(descriptor, manifest)
}

fn validate_descriptor_contract(
    descriptor: &RuntimeComponentDescriptor,
    manifest: RuntimeManifest,
) -> Result<RuntimeManifest, String> {
    if manifest.id != descriptor.id
        || manifest.kind != descriptor.kind.wire_name()
        || manifest.payload_class != descriptor.payload_class
        || manifest.runner_api != descriptor.runner_api
        || manifest.requires
            != descriptor
                .requires
                .iter()
                .map(|item| (*item).to_owned())
                .collect::<Vec<_>>()
    {
        return Err("manifest 与所选运行组件的执行合同不兼容".into());
    }
    if !(descriptor.kind == crate::runtime_components::RuntimeComponentKind::Model) {
        if manifest.payload_class != "runner" {
            return Err("引擎或打包壳必须声明 runner 载荷".into());
        }
    } else if manifest.payload_class == "runner" {
        return Err("模型清单不能声明 runner 载荷".into());
    }
    Ok(manifest)
}

fn select_artifact_for_target(
    manifest: &RuntimeManifest,
    target: &InstallTarget,
) -> Result<RuntimeArtifact, String> {
    let exact = manifest.artifacts.iter().find(|artifact| {
        artifact.platform == target.platform.wire_name() && artifact.abi == target.abi
    });
    let portable = manifest
        .artifacts
        .iter()
        .find(|artifact| artifact.platform == "any" && artifact.abi == "universal");
    exact.or(portable).cloned().ok_or_else(|| {
        format!(
            "{}@{} 没有适用于 {}/{} 的构件",
            manifest.id,
            manifest.version,
            target.platform.wire_name(),
            target.abi
        )
    })
}

fn download_artifact(
    support_root: &Path,
    descriptor: &RuntimeComponentDescriptor,
    source: RuntimeComponentSource,
    artifact: &RuntimeArtifact,
    cancel: &AtomicBool,
    progress: &mut impl FnMut(InstallProgress),
) -> Result<PathBuf, String> {
    let download_dir = support_root.join("components").join(".downloads");
    fs::create_dir_all(&download_dir)
        .map_err(|error| format!("无法创建运行组件下载目录：{error}"))?;
    let temporary = download_dir.join(format!(
        "{}-{}-{}.part",
        descriptor.id,
        std::process::id(),
        nonce()
    ));
    let agent = network_agent()?;
    let trusted = descriptor.trusted_release.is_some() && source != RuntimeComponentSource::Custom;
    let mut candidates = vec![artifact.url.clone()];
    if !trusted && source == RuntimeComponentSource::Project {
        for prefix in [
            "https://gh-proxy.com/",
            "https://ui.ghproxy.cc/",
            "https://ghproxy.net/",
        ] {
            candidates.push(format!("{prefix}{}", artifact.url));
        }
    }
    let mut errors = Vec::new();
    for candidate in candidates {
        match download_to_file(&agent, &candidate, &temporary, artifact, cancel, progress) {
            Ok(()) => return Ok(temporary),
            Err(error) => {
                let _ = fs::remove_file(&temporary);
                if cancel.load(Ordering::Acquire) {
                    return Err(error);
                }
                errors.push(format!("{candidate}：{error}"));
            }
        }
    }
    Err(format!(
        "无法下载 {}：{}",
        artifact.file_name,
        errors.join("；")
    ))
}

fn download_to_file(
    agent: &ureq::Agent,
    raw: &str,
    destination: &Path,
    artifact: &RuntimeArtifact,
    cancel: &AtomicBool,
    progress: &mut impl FnMut(InstallProgress),
) -> Result<(), String> {
    let expected_bytes = artifact.size_bytes;
    let response = open_validated(agent, raw)?;
    if let Some(length) = response
        .header("content-length")
        .and_then(|value| value.trim().parse::<u64>().ok())
        && length > expected_bytes
    {
        return Err(format!(
            "响应体积 {length} B 超过清单声明的 {expected_bytes} B"
        ));
    }
    let reader = response.into_reader();
    let mut file =
        File::create(destination).map_err(|error| format!("无法创建组件临时文件：{error}"))?;
    copy_payload(reader, &mut file, artifact, cancel, progress)
}

fn copy_payload(
    mut reader: impl Read,
    file: &mut File,
    artifact: &RuntimeArtifact,
    cancel: &AtomicBool,
    progress: &mut impl FnMut(InstallProgress),
) -> Result<(), String> {
    let expected_bytes = artifact.size_bytes;
    let mut digest = artifact.sha256.as_ref().map(|_| Sha256::new());
    let mut bytes = 0_u64;
    let mut last_reported = 0_u64;
    let mut buffer = [0_u8; 64 * 1024];
    progress(InstallProgress::Download {
        received_bytes: 0,
        total_bytes: expected_bytes,
    });
    loop {
        cancelled(cancel)?;
        let read = reader
            .read(&mut buffer)
            .map_err(|error| format!("读取组件文件失败：{error}"))?;
        if read == 0 {
            break;
        }
        bytes = bytes.saturating_add(read as u64);
        if bytes > expected_bytes {
            return Err(format!("组件大小超过清单声明的 {expected_bytes} B"));
        }
        if let Some(digest) = &mut digest {
            digest.update(&buffer[..read]);
        }
        file.write_all(&buffer[..read])
            .map_err(|error| format!("写入组件临时文件失败：{error}"))?;
        if bytes.saturating_sub(last_reported) >= 64 * 1024 || bytes == expected_bytes {
            progress(InstallProgress::Download {
                received_bytes: bytes,
                total_bytes: expected_bytes,
            });
            last_reported = bytes;
        }
    }
    file.flush()
        .map_err(|error| format!("刷新组件临时文件失败：{error}"))?;
    if bytes != expected_bytes {
        return Err(format!(
            "组件大小不匹配：需要 {expected_bytes} B，实际收到 {bytes} B"
        ));
    }
    if let (Some(digest), Some(expected)) = (digest, &artifact.sha256)
        && !expected.eq_ignore_ascii_case(&format!("{:x}", digest.finalize()))
    {
        return Err("组件文件与清单中的 SHA-256 不匹配。".into());
    }
    Ok(())
}

fn install_archive(
    support_root: &Path,
    descriptor: &RuntimeComponentDescriptor,
    manifest: &RuntimeManifest,
    target: &Path,
    archive_path: &Path,
    target_spec: &InstallTarget,
    cancel: &AtomicBool,
) -> Result<InstallOutcome, String> {
    let artifact = select_artifact_for_target(manifest, target_spec)?;
    let parent = target
        .parent()
        .ok_or_else(|| "运行组件目标目录无效".to_owned())?;
    fs::create_dir_all(parent).map_err(|error| format!("无法创建组件目录：{error}"))?;
    let scope = support_root.canonicalize().map_err(|e| e.to_string())?;
    let actual_parent = parent.canonicalize().map_err(|e| e.to_string())?;
    if !actual_parent.starts_with(scope)
        || target != component_directory(support_root, descriptor, manifest, target_spec)
    {
        return Err("组件目录不在所选安装位置".into());
    }
    let stage = tempfile::Builder::new()
        .prefix(".install-")
        .tempdir_in(parent)
        .map_err(|e| e.to_string())?;
    let staging = stage.path();
    cancelled(cancel)?;
    if artifact.format == "zip" {
        let file =
            File::open(archive_path).map_err(|error| format!("无法打开下载归档：{error}"))?;
        let mut archive =
            ZipArchive::new(file).map_err(|error| format!("组件归档无效：{error}"))?;
        if archive.len() > MAX_ARCHIVE_ENTRIES {
            return Err("组件归档条目数超过 20000 项上限".into());
        }
        let mut declared_total = 0_u64;
        for index in 0..archive.len() {
            let entry = archive
                .by_index(index)
                .map_err(|error| format!("读取归档条目失败：{error}"))?;
            let size = entry.size();
            let compressed = entry.compressed_size();
            declared_total = declared_total.saturating_add(size);
            if declared_total > artifact.max_installed_bytes {
                return Err(format!(
                    "安装后体积超过 {} 上限",
                    artifact.max_installed_bytes
                ));
            }
            if size > 0
                && (compressed == 0 || size > compressed.saturating_mul(MAX_COMPRESSION_RATIO))
            {
                return Err("组件归档压缩比超过 1000 倍上限".into());
            }
        }
        let mut written_total = 0_u64;
        for index in 0..archive.len() {
            cancelled(cancel)?;
            let mut entry = archive
                .by_index(index)
                .map_err(|error| format!("读取归档条目失败：{error}"))?;
            if entry
                .unix_mode()
                .is_some_and(|mode| mode & 0o170000 == 0o120000)
            {
                return Err("组件归档包含符号链接，已拒绝安装".into());
            }
            let relative = entry
                .enclosed_name()
                .map(|path| path.to_path_buf())
                .ok_or_else(|| "组件归档包含越界路径".to_owned())?;
            if !safe_archive_relative(&relative) {
                return Err("组件归档包含不安全的文件名".into());
            }
            let destination = staging.join(&relative);
            if !destination.starts_with(&staging) {
                return Err("组件归档路径越出安装目录".into());
            }
            if entry.is_dir() {
                fs::create_dir_all(&destination)
                    .map_err(|error| format!("创建组件目录失败：{error}"))?;
                continue;
            }
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent)
                    .map_err(|error| format!("创建组件子目录失败：{error}"))?;
            }
            let mut output =
                File::create(&destination).map_err(|error| format!("创建组件文件失败：{error}"))?;
            let written = io::copy(&mut entry, &mut output)
                .map_err(|error| format!("解包组件文件失败：{error}"))?;
            written_total = written_total.saturating_add(written);
            if written_total > artifact.max_installed_bytes {
                return Err(format!(
                    "解包后体积超过 {} 上限",
                    artifact.max_installed_bytes
                ));
            }
        }
    } else {
        if artifact.format == "apk" {
            let mut apk = ZipArchive::new(File::open(archive_path).map_err(|e| e.to_string())?)
                .map_err(|e| format!("打包壳不是有效 APK {e}"))?;
            for name in ["AndroidManifest.xml", "resources.arsc", "classes.dex"] {
                let entry = apk
                    .by_name(name)
                    .map_err(|_| format!("打包壳缺少 {name}"))?;
                if entry.size() == 0 {
                    return Err(format!("打包壳包含空文件 {name}"));
                }
            }
        }
        let copied = fs::copy(archive_path, staging.join(&artifact.file_name))
            .map_err(|e| format!("写入组件失败 {e}"))?;
        if copied != artifact.size_bytes || copied > artifact.max_installed_bytes {
            return Err(format!(
                "组件体积与清单不符，应为 {} B，实际 {copied} B",
                artifact.size_bytes
            ));
        }
    }
    cancelled(cancel)?;
    let mut record = json!({
        "schemaVersion":2,"id":manifest.id,"kind":manifest.kind,"version":manifest.version,
        "platform":artifact.platform,"abi":artifact.abi,"format":artifact.format,
        "payloadClass":manifest.payload_class,"runnerApi":manifest.runner_api,"requires":manifest.requires,
        "sourceAssetUrl":artifact.url,"sizeBytes":artifact.size_bytes,"installedAt":rfc3339_now(),
    });
    if let Some(hash) = artifact.sha256 {
        record["sha256"] = Value::String(hash);
    }
    fs::write(
        staging.join("installed-manifest.json"),
        serde_json::to_vec_pretty(&record).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("写入组件安装记录失败 {e}"))?;
    if !installed_is_usable(staging) {
        return Err("组件没有可用的载荷文件".into());
    }
    let old = parent.join(format!(".previous-{}-{}", descriptor.id, nonce()));
    let replacing = target.try_exists().map_err(|e| e.to_string())?;
    if replacing {
        if target
            .symlink_metadata()
            .map_err(|e| e.to_string())?
            .file_type()
            .is_symlink()
            || target.canonicalize().map_err(|e| e.to_string())?.parent()
                != Some(actual_parent.as_path())
        {
            return Err("拒绝替换链接形式的运行组件目录".into());
        }
        fs::rename(target, &old).map_err(|e| format!("保留已安装组件失败 {e}"))?;
    }
    if let Err(error) = fs::rename(staging, target) {
        if replacing {
            fs::rename(&old, target).map_err(|e| {
                format!(
                    "更新失败 {error}，恢复失败 {e}，原组件位于 {}",
                    old.display()
                )
            })?;
        }
        return Err(format!("安装组件失败 {error}"));
    }
    let _committed = stage.keep();
    if replacing {
        fs::remove_dir_all(&old).map_err(|e| format!("组件已安装，但旧版目录清理失败 {e}"))?;
    }
    Ok(InstallOutcome {
        version: manifest.version.clone(),
        directory: target.to_path_buf(),
        reused: false,
    })
}

fn component_directory(
    support_root: &Path,
    descriptor: &RuntimeComponentDescriptor,
    manifest: &RuntimeManifest,
    target: &InstallTarget,
) -> PathBuf {
    support_root
        .join("components")
        .join(descriptor.kind.wire_name())
        .join(descriptor.id)
        .join(&manifest.version)
        .join(target.platform.wire_name())
        .join(&target.abi)
}

fn installed_is_usable(directory: &Path) -> bool {
    let manifest = directory.join("installed-manifest.json");
    let Ok(data) = fs::read(&manifest) else {
        return false;
    };
    let Ok(value) = serde_json::from_slice::<Value>(&data) else {
        return false;
    };
    if value.get("schemaVersion").and_then(Value::as_u64) != Some(2) {
        return false;
    }
    directory_has_payload(directory, 0).unwrap_or(false)
}

fn directory_has_payload(directory: &Path, depth: usize) -> io::Result<bool> {
    if depth > 16 {
        return Ok(false);
    }
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() && directory_has_payload(&entry.path(), depth + 1)? {
            return Ok(true);
        }
        if file_type.is_file() && entry.file_name() != "installed-manifest.json" {
            return Ok(true);
        }
    }
    Ok(false)
}

fn require_exact_keys(
    map: &Map<String, Value>,
    required: &[&str],
    optional: &[&str],
    label: &str,
) -> Result<(), String> {
    for key in required {
        if !map.contains_key(*key) {
            return Err(format!("{label} 缺少字段 {key}"));
        }
    }
    if let Some(key) = map
        .keys()
        .find(|key| !required.contains(&key.as_str()) && !optional.contains(&key.as_str()))
    {
        return Err(format!("{label} 包含未知字段 {key}"));
    }
    Ok(())
}

fn required_string(map: &Map<String, Value>, key: &str) -> Result<String, String> {
    let value = map
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{key} 必须是字符串"))?;
    if value.trim().is_empty() || value != value.trim() {
        return Err(format!("{key} 必须是非空且首尾无空白的字符串"));
    }
    Ok(value.to_owned())
}

fn optional_string(value: Option<&Value>, key: &str) -> Result<Option<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if !text.trim().is_empty() && text == text.trim() => {
            Ok(Some(text.clone()))
        }
        Some(_) => Err(format!("{key} 必须是非空字符串或 null")),
    }
}

fn string_list(value: Option<&Value>, key: &str) -> Result<Vec<String>, String> {
    let values = value
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{key} 必须是数组"))?;
    let mut result = Vec::new();
    for value in values {
        let text = value
            .as_str()
            .ok_or_else(|| format!("{key} 条目必须是字符串"))?;
        if !valid_component_id(text) {
            return Err(format!("{key} 包含无效组件 ID"));
        }
        result.push(text.to_owned());
    }
    Ok(result)
}

fn positive_integer(map: &Map<String, Value>, key: &str) -> Result<u64, String> {
    map.get(key)
        .and_then(Value::as_u64)
        .filter(|value| *value > 0)
        .ok_or_else(|| format!("{key} 必须是正整数"))
}

fn valid_component_id(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !value.starts_with('-')
        && !value.ends_with('-')
        && !value.contains("--")
}

fn valid_version(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty()
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(*byte, b'.' | b'+' | b'_' | b'-'))
}

fn valid_abi(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty()
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit() || bytes[0] == b'_')
        && bytes.iter().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || matches!(*byte, b'_' | b'.' | b'-')
        })
}

fn supported_target(platform: &str, abi: &str) -> bool {
    match platform {
        "any" => abi == "universal",
        "windows" | "linux" | "macos" | "ios" => matches!(abi, "x64" | "arm64"),
        "android" => matches!(abi, "arm64-v8a" | "armeabi-v7a" | "x86_64" | "x86"),
        _ => false,
    }
}

fn valid_file_name(value: &str) -> bool {
    if value.is_empty()
        || value == "."
        || value == ".."
        || value.ends_with('.')
        || value.ends_with(' ')
        || value.contains(['/', '\\'])
        || value
            .chars()
            .any(|ch| ch.is_control() || r#"<>:"|?*"#.contains(ch))
    {
        return false;
    }
    let stem = value
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    !matches!(
        stem.as_str(),
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    )
}

fn safe_archive_relative(path: &Path) -> bool {
    let mut has_component = false;
    for component in path.components() {
        let std::path::Component::Normal(name) = component else {
            return false;
        };
        let Some(name) = name.to_str() else {
            return false;
        };
        if !valid_file_name(name) {
            return false;
        }
        has_component = true;
    }
    has_component
}

fn nonce() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}

fn rfc3339_now() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let days = seconds.div_euclid(86_400);
    let day_seconds = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = day_seconds / 3_600;
    let minute = (day_seconds % 3_600) / 60;
    let second = day_seconds % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn civil_from_days(days_since_epoch: i64) -> (i64, i64, i64) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, time::SystemTime};

    fn isolated_root() -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "gamelauncher-runtime-manager-{}-{}",
            std::process::id(),
            nonce()
        ));
        fs::create_dir_all(&root).expect("create root");
        root
    }

    fn descriptor() -> &'static RuntimeComponentDescriptor {
        component("krkr").expect("krkr descriptor")
    }

    fn manifest_json() -> Value {
        json!({
            "schemaVersion": 2,
            "id": "krkr",
            "kind": "engine",
            "version": "1.2.3",
            "payloadClass": "runner",
            "requires": [],
            "runnerApi": "krkr-process-v1",
            "testedTargets": [{"platform":"windows","abi":"x64"}],
            "artifacts": [{
                "platform":"windows",
                "abi":"x64",
                "format":"zip",
                "url":"https://example.invalid/krkr.zip",
                "sizeBytes": 12,
                "maxInstalledBytes": 1024,
                "fileName":"krkr.zip"
            }]
        })
    }

    fn archive_with(entries: &[(&str, &[u8])]) -> PathBuf {
        let path = isolated_root().join("fixture.zip");
        let file = File::create(&path).expect("create zip fixture");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in entries {
            writer.start_file(*name, options).expect("start zip entry");
            writer.write_all(bytes).expect("write zip entry");
        }
        writer.finish().expect("finish zip fixture");
        path
    }

    #[test]
    fn manifest_contract_and_target_selection_reject_mismatches() {
        let manifest = validate_manifest(descriptor(), manifest_json()).expect("valid manifest");
        assert_eq!(
            select_artifact_for_target(&manifest, &InstallTarget::windows_x64())
                .unwrap()
                .file_name,
            "krkr.zip"
        );
        assert!(
            select_artifact_for_target(&manifest, &InstallTarget::android("arm64-v8a")).is_err()
        );
        let mut wrong = manifest_json();
        wrong["runnerApi"] = json!("other-v1");
        assert!(validate_manifest(descriptor(), wrong).is_err());
        let mut traversal = manifest_json();
        traversal["artifacts"][0]["fileName"] = json!("../escape.zip");
        assert!(validate_manifest(descriptor(), traversal).is_err());
    }

    #[test]
    fn install_archive_writes_flutter_compatible_manifest_and_payload() {
        let root = isolated_root();
        let manifest = validate_manifest(descriptor(), manifest_json()).expect("valid manifest");
        let windows = InstallTarget::windows_x64();
        let target = component_directory(&root, descriptor(), &manifest, &windows);
        let archive = archive_with(&[
            ("bin/krkr.exe", b"MZ-fixture-binary"),
            ("data/runtime.txt", b"runtime payload"),
        ]);
        let outcome = install_archive(
            &root,
            descriptor(),
            &manifest,
            &target,
            &archive,
            &windows,
            &AtomicBool::new(false),
        )
        .expect("install archive");
        assert_eq!(outcome.version, "1.2.3");
        assert!(target.join("bin/krkr.exe").is_file());
        let record: Value = serde_json::from_slice(
            &fs::read(target.join("installed-manifest.json")).expect("manifest"),
        )
        .expect("manifest json");
        assert_eq!(record["schemaVersion"], 2);
        assert_eq!(record["payloadClass"], "runner");
        assert_eq!(record["runnerApi"], "krkr-process-v1");
        assert!(installed_is_usable(&target));
    }

    #[test]
    fn install_archive_rejects_path_traversal_and_cancel() {
        let root = isolated_root();
        let manifest = validate_manifest(descriptor(), manifest_json()).expect("valid manifest");
        let windows = InstallTarget::windows_x64();
        let target = component_directory(&root, descriptor(), &manifest, &windows);
        let archive = archive_with(&[("../escape.txt", b"no")]);
        assert!(
            install_archive(
                &root,
                descriptor(),
                &manifest,
                &target,
                &archive,
                &windows,
                &AtomicBool::new(false),
            )
            .is_err()
        );
        assert!(!root.join("escape.txt").exists());
        let cancel = AtomicBool::new(true);
        assert_eq!(cancelled(&cancel), Err("运行组件下载已取消".into()));
    }

    #[test]
    fn fixed_model_release_can_be_located_and_removed() {
        let root = isolated_root();
        let directory = root
            .join("components")
            .join("model")
            .join("rife")
            .join("20221029")
            .join("windows")
            .join("x64");
        fs::create_dir_all(&directory).expect("directory");
        fs::write(directory.join("rife.exe"), b"MZ").expect("payload");
        fs::write(
            directory.join("installed-manifest.json"),
            br#"{"schemaVersion":2,"version":"20221029"}"#,
        )
        .expect("manifest");
        assert_eq!(uninstall_component(&root, "rife"), Ok(true));
        assert!(!directory.exists());
        assert_eq!(uninstall_component(&root, "rife"), Ok(false));
    }

    #[test]
    fn installed_timestamp_is_valid_utc_rfc3339() {
        let timestamp = rfc3339_now();
        assert_eq!(timestamp.len(), 20);
        assert!(timestamp.ends_with('Z'));
        assert_eq!(&timestamp[4..5], "-");
        let _ = SystemTime::now();
    }

    #[test]
    #[ignore = "network integration check; run explicitly"]
    fn live_project_release_downloads_and_installs_ons() {
        let root = isolated_root();
        let request = InstallRequest {
            component_id: "ons".into(),
            source: RuntimeComponentSource::Project,
            manifest_url: None,
            force_reinstall: false,
        };
        let cancel = AtomicBool::new(false);
        let outcome = install_component(&root, &request, &cancel, |_| {})
            .expect("download and install real ONS release");
        assert_eq!(outcome.version, "1.1.0");
        assert!(installed_is_usable(&outcome.directory));
        assert!(outcome.directory.join("installed-manifest.json").is_file());
        let status = check_component_version(&root, "ons")
            .expect("check installed ONS against project release");
        assert_eq!(status.repository_version, "1.1.0");
        assert_eq!(status.installed_version.as_deref(), Some("1.1.0"));
        assert!(status.current());
        assert!(!status.update_available());
        let _ = fs::remove_dir_all(&root);
    }
}
