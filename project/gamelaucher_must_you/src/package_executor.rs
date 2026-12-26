//! Background execution of validated direct-package requests.
//!
//! The editor writes a request manifest. This module runs the same packaging
//! scripts as Flutter, verifies the reported artifact, and reports honest task
//! updates back to the UI thread.

use std::{
    collections::HashSet,
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::SystemTime,
};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::{
    package_editor::{PackageGameEditorResult, RuntimePlatform},
    package_history_ui::{PackageTask, PackageTaskStatus},
};

const RUNTIME_ARGUMENT_EXCLUSIONS: [&str; 4] = [
    "runtimeGraphicsPackageSizeEvidenceSource",
    "runtimeGraphicsPackageSizeMissingEvidence",
    "runtimeGraphicsPackageSizeTrimReason",
    "runtimeMenuRequired",
];

#[derive(Clone, Debug)]
pub struct PackageJobSpec {
    pub initial_task: PackageTask,
    pub request_path: PathBuf,
    pub manifest: Value,
    pub result: PackageGameEditorResult,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArtifactKind {
    Apk,
    Exe,
}

impl ArtifactKind {
    fn from_platform(platform: RuntimePlatform) -> Result<Self, String> {
        match platform {
            RuntimePlatform::Android => Ok(Self::Apk),
            RuntimePlatform::Windows => Ok(Self::Exe),
            _ => Err(format!(
                "{} 没有可执行的直装打包脚本",
                platform.display_label()
            )),
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Apk => "APK",
            Self::Exe => "EXE",
        }
    }

    const fn output_key(self) -> &'static str {
        match self {
            Self::Apk => "apk",
            Self::Exe => "package_exe",
        }
    }
}

#[derive(Debug)]
struct PackageCommandPlan {
    script: PathBuf,
    output_dir: PathBuf,
    args: Vec<String>,
    artifact_kind: ArtifactKind,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct ParsedPackagerOutput {
    apk_path: Option<String>,
    package_exe_path: Option<String>,
    sha256: Option<String>,
}

pub fn spawn_package_job(spec: PackageJobSpec) -> std::io::Result<Receiver<PackageTask>> {
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name(format!("must-you-package-{}", spec.initial_task.id))
        .spawn(move || execute_package_job(spec, sender))?;
    Ok(receiver)
}

pub fn failed_spawn_task(mut task: PackageTask, error: &std::io::Error) -> PackageTask {
    task.status = PackageTaskStatus::Failed;
    task.progress = Some(1.0);
    task.detail = format!("无法启动打包线程：{error}");
    task
}

fn execute_package_job(spec: PackageJobSpec, sender: Sender<PackageTask>) {
    let mut task = spec.initial_task.clone();
    let started_at = timestamp();
    task.status = PackageTaskStatus::Running;
    task.progress = None;
    task.detail = format!(
        "正在启动 {} {} 打包脚本",
        spec.result.target_platform.display_label(),
        spec.result.engine.label()
    );
    let _ = sender.send(task.clone());

    let outcome = run_package_job(&spec, &started_at);
    let finished_at = timestamp();
    match outcome {
        Ok(completed) => {
            let result_path = write_result_record(
                &spec.request_path,
                &json!({
                    "schema": "gamelaucher.package-result.v1",
                    "status": "succeeded",
                    "requestPath": path_text(&spec.request_path),
                    "artifactKind": completed.artifact_kind.label(),
                    "artifactPath": path_text(&completed.artifact_path),
                    "artifactBytes": completed.artifact_bytes,
                    "artifactSha256": completed.sha256,
                    "startedAt": started_at,
                    "finishedAt": finished_at,
                    "script": completed.script,
                    "exitCode": 0,
                    "commandOutputTail": completed.output_tail,
                }),
            )
            .ok();
            task.status = PackageTaskStatus::Succeeded;
            task.progress = Some(1.0);
            task.detail = match result_path {
                Some(path) => format!(
                    "{} 已完成：{}（{:.1} MiB），结果记录：{}",
                    completed.artifact_kind.label(),
                    completed.artifact_path.display(),
                    completed.artifact_bytes as f64 / 1_048_576.0,
                    path.display()
                ),
                None => format!(
                    "{} 已完成：{}（{:.1} MiB）",
                    completed.artifact_kind.label(),
                    completed.artifact_path.display(),
                    completed.artifact_bytes as f64 / 1_048_576.0
                ),
            };
        }
        Err(failure) => {
            let result_path = write_result_record(
                &spec.request_path,
                &json!({
                    "schema": "gamelaucher.package-result.v1",
                    "status": "failed",
                    "requestPath": path_text(&spec.request_path),
                    "startedAt": started_at,
                    "finishedAt": finished_at,
                    "error": failure.detail,
                    "exitCode": failure.exit_code,
                    "script": failure.script,
                    "commandOutputTail": failure.output_tail,
                }),
            )
            .ok();
            task.status = PackageTaskStatus::Failed;
            task.progress = Some(1.0);
            task.detail = match result_path {
                Some(path) => format!("{}；失败记录：{}", failure.detail, path.display()),
                None => failure.detail,
            };
        }
    }
    let _ = sender.send(task);
}

struct CompletedPackage {
    artifact_kind: ArtifactKind,
    artifact_path: PathBuf,
    artifact_bytes: u64,
    sha256: String,
    script: String,
    output_tail: String,
}

#[derive(Debug)]
struct PackageFailure {
    detail: String,
    exit_code: Option<i32>,
    script: Option<String>,
    output_tail: String,
}

impl PackageFailure {
    fn new(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
            exit_code: None,
            script: None,
            output_tail: String::new(),
        }
    }
}

fn run_package_job(
    spec: &PackageJobSpec,
    _started_at: &str,
) -> Result<CompletedPackage, PackageFailure> {
    let plan = build_command_plan(spec)?;
    let artifact_kind = plan.artifact_kind;
    fs::create_dir_all(&plan.output_dir).map_err(|error| {
        PackageFailure::new(format!(
            "无法创建产物输出目录 {}：{error}",
            plan.output_dir.display()
        ))
    })?;
    let script_text = path_text(&plan.script);
    let mut child = spawn_packager_process(&plan.args).map_err(|error| {
        let mut failure = PackageFailure::new(format!("无法启动 PowerShell 打包进程：{error}"));
        failure.script = Some(script_text.clone());
        failure
    })?;

    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    if let Some(mut pipe) = child.stdout.take() {
        let _ = pipe.read_to_end(&mut stdout);
    }
    if let Some(mut pipe) = child.stderr.take() {
        let _ = pipe.read_to_end(&mut stderr);
    }
    let status = child.wait().map_err(|error| {
        let mut failure = PackageFailure::new(format!("等待打包进程失败：{error}"));
        failure.script = Some(script_text.clone());
        failure
    })?;
    let mut output = String::from_utf8_lossy(&stdout).into_owned();
    if !stderr.is_empty() {
        if !output.trim().is_empty() {
            output.push('\n');
        }
        output.push_str(&String::from_utf8_lossy(&stderr));
    }
    let output_tail = compact_output_tail(&output);
    let exit_code = status.code();
    if !status.success() {
        let mut failure = PackageFailure::new(format!(
            "{} 打包失败（退出码 {}）：{}",
            artifact_kind.label(),
            exit_code.unwrap_or(-1),
            if output_tail.is_empty() {
                "脚本未提供错误输出"
            } else {
                &output_tail
            }
        ));
        failure.exit_code = exit_code;
        failure.script = Some(script_text);
        failure.output_tail = output_tail;
        return Err(failure);
    }

    let parsed = parse_packager_output(&output);
    let reported_path = match artifact_kind {
        ArtifactKind::Apk => parsed.apk_path,
        ArtifactKind::Exe => parsed.package_exe_path,
    };
    let Some(reported_path) = reported_path.filter(|value| !value.trim().is_empty()) else {
        let mut failure = PackageFailure::new(format!(
            "打包脚本返回成功，但没有报告 {} 产物路径：{}",
            artifact_kind.label(),
            if output_tail.is_empty() {
                "无脚本输出"
            } else {
                &output_tail
            }
        ));
        failure.exit_code = exit_code;
        failure.script = Some(script_text);
        failure.output_tail = output_tail;
        return Err(failure);
    };
    let mut artifact_path = PathBuf::from(reported_path.trim());
    if !artifact_path.is_absolute() {
        let root = plan
            .script
            .parent()
            .and_then(Path::parent)
            .unwrap_or_else(|| Path::new("."));
        artifact_path = root.join(artifact_path);
    }
    let metadata = fs::metadata(&artifact_path).map_err(|error| {
        let mut failure = PackageFailure::new(format!(
            "脚本报告产物不存在 {}：{error}",
            artifact_path.display()
        ));
        failure.exit_code = exit_code;
        failure.script = Some(script_text.clone());
        failure.output_tail = output_tail.clone();
        failure
    })?;
    if !metadata.is_file() || metadata.len() == 0 {
        let mut failure = PackageFailure::new(format!(
            "脚本报告的产物不是非空文件：{}",
            artifact_path.display()
        ));
        failure.exit_code = exit_code;
        failure.script = Some(script_text.clone());
        failure.output_tail = output_tail.clone();
        return Err(failure);
    }
    let computed_sha256 = file_sha256(&artifact_path).map_err(|error| {
        let mut failure = PackageFailure::new(format!(
            "无法读取产物校验值 {}：{error}",
            artifact_path.display()
        ));
        failure.exit_code = exit_code;
        failure.script = Some(script_text.clone());
        failure.output_tail = output_tail.clone();
        failure
    })?;
    if let Some(reported_sha) = parsed.sha256.as_deref() {
        if !reported_sha.eq_ignore_ascii_case(&computed_sha256) {
            let mut failure = PackageFailure::new(format!(
                "产物 SHA-256 与脚本报告不一致：{}",
                artifact_path.display()
            ));
            failure.exit_code = exit_code;
            failure.script = Some(script_text);
            failure.output_tail = output_tail;
            return Err(failure);
        }
    }
    Ok(CompletedPackage {
        artifact_kind,
        artifact_path,
        artifact_bytes: metadata.len(),
        sha256: computed_sha256,
        script: script_text,
        output_tail,
    })
}

fn spawn_packager_process(args: &[String]) -> std::io::Result<std::process::Child> {
    match Command::new("pwsh.exe")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => Ok(child),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Command::new("powershell.exe")
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
        }
        Err(error) => Err(error),
    }
}

fn build_command_plan(spec: &PackageJobSpec) -> Result<PackageCommandPlan, PackageFailure> {
    let artifact_kind =
        ArtifactKind::from_platform(spec.result.target_platform).map_err(PackageFailure::new)?;
    let script_relative = manifest_string(&spec.manifest, "builder")
        .ok_or_else(|| PackageFailure::new("请求清单缺少 builder 脚本"))?;
    let script = find_packaging_script(script_relative).ok_or_else(|| {
        PackageFailure::new(format!(
            "未找到打包脚本：{script_relative}（从当前目录和可执行文件目录向上查找）"
        ))
    })?;
    let project_root = script
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| PackageFailure::new("无法从打包脚本位置解析项目根目录"))?
        .to_path_buf();
    let output_dir = match spec.result.target_platform {
        RuntimePlatform::Android => project_root
            .join("release")
            .join("gamelaucher_android")
            .join("packed"),
        RuntimePlatform::Windows => project_root
            .join("release")
            .join("cross_platform_packages")
            .join("windows"),
        platform => {
            return Err(PackageFailure::new(format!(
                "{} 没有默认产物输出目录",
                platform.display_label()
            )));
        }
    };
    let action = manifest_string(&spec.manifest, "builderAction")
        .ok_or_else(|| PackageFailure::new("请求清单缺少 builderAction"))?;
    let engine_id = manifest_string(&spec.manifest, "engine")
        .map(str::to_owned)
        .unwrap_or_else(|| spec.result.engine.id().to_owned());
    let game_path = manifest_string(&spec.manifest, "gamePath")
        .map(str::to_owned)
        .unwrap_or_else(|| spec.result.package_path.clone());
    let start_file = manifest_string(&spec.manifest, "startFile")
        .map(str::to_owned)
        .or_else(|| spec.result.start_file.clone())
        .unwrap_or_default();

    let mut args = vec![
        "-NoProfile".to_owned(),
        "-ExecutionPolicy".to_owned(),
        "Bypass".to_owned(),
        "-File".to_owned(),
        path_text(&script),
        "-Action".to_owned(),
        action.to_owned(),
        "-Engine".to_owned(),
        engine_id,
        "-GamePath".to_owned(),
        game_path,
        "-OutputDir".to_owned(),
        path_text(&output_dir),
    ];
    if let Some(variant) =
        manifest_string(&spec.manifest, "runtimeVariant").filter(|value| !value.trim().is_empty())
    {
        args.push("-RuntimeVariant".to_owned());
        args.push(variant.to_owned());
    }
    match spec.result.target_platform {
        RuntimePlatform::Android => {
            if start_file.is_empty() {
                return Err(PackageFailure::new("Android 打包缺少启动入口"));
            }
            args.push("-StartFile".to_owned());
            args.push(start_file);
            args.push("-SelectedAndroidAbis".to_owned());
            if spec.result.selected_android_abis.is_empty() {
                return Err(PackageFailure::new("Android 打包未选择 ABI"));
            }
            args.extend(
                spec.result
                    .selected_android_abis
                    .iter()
                    .map(|abi| abi.native_abi().to_owned()),
            );
            for key in [
                "selectedGameSourcePath",
                "selectedGameSourceKind",
                "selectedGameStagingPath",
            ] {
                if let Some(value) = manifest_string(&spec.manifest, key) {
                    args.push(format!("-{}", pascal_case(key)));
                    args.push(value.to_owned());
                }
            }
        }
        RuntimePlatform::Windows => {
            args.insert(5, "-Platform".to_owned());
            args.insert(6, "windows".to_owned());
            if !start_file.is_empty() {
                args.push("-StartFile".to_owned());
                args.push(start_file);
            }
        }
        platform => {
            return Err(PackageFailure::new(format!(
                "{} 没有可用的脚本参数映射",
                platform.display_label()
            )));
        }
    }

    let snapshot = spec
        .manifest
        .get("runtimeSettingsSnapshot")
        .and_then(Value::as_object)
        .ok_or_else(|| PackageFailure::new("请求清单缺少 runtimeSettingsSnapshot"))?;
    for (key, value) in snapshot {
        if !key.starts_with("runtime") || RUNTIME_ARGUMENT_EXCLUSIONS.contains(&key.as_str()) {
            continue;
        }
        let Some(value) = value.as_str() else {
            return Err(PackageFailure::new(format!(
                "运行设置快照字段 {key} 不是字符串，无法传给打包脚本"
            )));
        };
        args.push(format!("-{}", pascal_case(key)));
        args.push(value.to_owned());
    }
    if spec.result.customization.has_overrides() {
        args.extend(customization_script_arguments(
            &spec.manifest,
            spec.result.target_platform == RuntimePlatform::Android,
        ));
    }
    Ok(PackageCommandPlan {
        script,
        output_dir,
        args,
        artifact_kind,
    })
}

fn customization_script_arguments(manifest: &Value, include_android: bool) -> Vec<String> {
    let mut args = Vec::new();
    for (key, argument) in [
        ("packageApplicationId", "-PackageApplicationId"),
        ("packageGameTitle", "-PackageGameTitle"),
        ("packageIconSourcePath", "-PackageIconPath"),
    ] {
        if let Some(value) = manifest_string(manifest, key).filter(|value| !value.is_empty()) {
            args.push(argument.to_owned());
            args.push(value.to_owned());
        }
    }
    if let Some(profile) = manifest
        .get("builtInVirtualControlProfile")
        .filter(|value| !value.is_null())
    {
        args.push("-PackageVirtualControlProfileJson".to_owned());
        args.push(serde_json::to_string(profile).unwrap_or_else(|_| "{}".to_owned()));
    }
    if include_android {
        for (key, argument) in [
            ("packageVersionName", "-PackageVersionName"),
            ("packageVersionCode", "-PackageVersionCode"),
            ("packageMinSdk", "-PackageMinSdk"),
            ("packageTargetSdk", "-PackageTargetSdk"),
        ] {
            if let Some(value) = manifest.get(key) {
                match value {
                    Value::String(text) if !text.is_empty() => {
                        args.push(argument.to_owned());
                        args.push(text.clone());
                    }
                    Value::Number(number) => {
                        args.push(argument.to_owned());
                        args.push(number.to_string());
                    }
                    _ => {}
                }
            }
        }
    }
    args
}

fn manifest_string<'a>(manifest: &'a Value, key: &str) -> Option<&'a str> {
    manifest.get(key).and_then(Value::as_str)
}

fn pascal_case(value: &str) -> String {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn parse_packager_output(output: &str) -> ParsedPackagerOutput {
    let mut parsed = ParsedPackagerOutput::default();
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(value) = trimmed.strip_prefix("package_sha256:") {
            parsed.sha256 = Some(value.trim().to_owned());
        } else if let Some(value) = trimmed.strip_prefix("sha256:") {
            parsed.sha256 = Some(value.trim().to_owned());
        } else if let Some(value) = trimmed.strip_prefix("package_exe:") {
            parsed.package_exe_path = Some(value.trim().to_owned());
        } else if let Some(value) = trimmed.strip_prefix("apk:") {
            parsed.apk_path = Some(value.trim().to_owned());
        }
    }
    parsed
}

fn compact_output_tail(output: &str) -> String {
    let lines: Vec<_> = output
        .lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty()
                && !line.contains('\u{fffd}')
                && !line.starts_with("+ CategoryInfo")
                && !line.starts_with("+ FullyQualifiedErrorId")
                && !line.starts_with("+ ~")
        })
        .collect();
    let joined = lines
        .iter()
        .rev()
        .take(8)
        .rev()
        .copied()
        .collect::<Vec<_>>()
        .join(" | ");
    truncate_chars(&joined, 1200)
}

fn truncate_chars(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_owned();
    }
    let skip = value.chars().count().saturating_sub(max_chars);
    format!("…{}", value.chars().skip(skip).collect::<String>())
}

fn file_sha256(path: &Path) -> std::io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn timestamp() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_else(|_| "unknown-time".to_owned())
}

fn write_result_record(request_path: &Path, record: &Value) -> std::io::Result<PathBuf> {
    let result_path = request_path.with_extension("result.json");
    if let Some(parent) = result_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temp_path = result_path.with_extension(format!(
        "result.tmp-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos())
    ));
    fs::write(
        &temp_path,
        serde_json::to_vec_pretty(record)
            .map_err(|error| std::io::Error::other(error.to_string()))?,
    )?;
    if result_path.exists() {
        fs::remove_file(&result_path)?;
    }
    fs::rename(&temp_path, &result_path)?;
    Ok(result_path)
}

fn find_packaging_script(relative: &str) -> Option<PathBuf> {
    let mut roots = Vec::new();
    let mut seen = HashSet::new();
    let mut push_ancestors = |start: Option<PathBuf>| {
        let Some(start) = start else {
            return;
        };
        for ancestor in start.ancestors() {
            let key = ancestor.to_path_buf();
            if seen.insert(key.clone()) {
                roots.push(key);
            }
        }
    };
    push_ancestors(env::current_dir().ok());
    push_ancestors(
        env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(Path::to_path_buf)),
    );
    #[cfg(debug_assertions)]
    push_ancestors(Some(PathBuf::from(env!("CARGO_MANIFEST_DIR"))));
    for root in roots {
        let candidate = root.join(relative);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package_editor::{
        AndroidPackageCustomization, DirectPackageCustomization, GameEngineType,
    };

    fn job_spec(target: RuntimePlatform) -> PackageJobSpec {
        let (script, action, engine) = match target {
            RuntimePlatform::Android => (
                "command/Invoke-EngineApkPackager.ps1",
                "PackageGameLaucherApk",
                "kr2",
            ),
            RuntimePlatform::Windows => (
                "command/Invoke-CrossPlatformGamePackager.ps1",
                "PackageWindowsExe",
                "windows",
            ),
            _ => panic!("unsupported test target"),
        };
        let game_path = env::temp_dir().join("must-you-package-plan-game");
        let manifest = json!({
            "builder": script,
            "builderAction": action,
            "engine": engine,
            "gamePath": path_text(&game_path),
            "startFile": "Game.exe",
            "selectedGameSourcePath": path_text(&game_path),
            "selectedGameSourceKind": "directory",
            "selectedGameStagingPath": path_text(&game_path),
            "packageApplicationId": "com.example.game",
            "packageGameTitle": "Example Game",
            "packageIconSourcePath": null,
            "packageVersionName": "1.2.3",
            "packageVersionCode": 7,
            "packageMinSdk": 29,
            "packageTargetSdk": 36,
            "builtInVirtualControlProfile": null,
            "runtimeSettingsSnapshot": {
                "runtimePerformanceLabel": "balanced",
                "runtimeWineDirectXMode": "dxvk",
                "runtimeMenuRequired": "True",
                "runtimeGraphicsPackageSizeEvidenceSource": "filesystem"
            }
        });
        PackageJobSpec {
            initial_task: PackageTask {
                id: 1,
                title: "test".into(),
                status: PackageTaskStatus::Queued,
                progress: None,
                detail: String::new(),
            },
            request_path: game_path.join("request.json"),
            manifest,
            result: PackageGameEditorResult {
                source_path: path_text(&game_path),
                package_path: path_text(&game_path),
                engine: if target == RuntimePlatform::Android {
                    GameEngineType::Kr2
                } else {
                    GameEngineType::Windows
                },
                runtime_variant: None,
                start_file: Some("Game.exe".into()),
                target_platform: target,
                selected_android_abis: vec![crate::package_editor::AndroidAbi::Arm64V8a],
                customization: DirectPackageCustomization {
                    application_id: Some("com.example.game".into()),
                    game_title: Some("Example Game".into()),
                    icon_path: None,
                    virtual_control_profile: None,
                    android_package: AndroidPackageCustomization {
                        version_name: Some("1.2.3".into()),
                        version_code: Some(7),
                        min_sdk: Some(29),
                        target_sdk: Some(36),
                    },
                },
                runtime_settings: json!({}),
            },
        }
    }

    #[test]
    fn parser_reads_apk_exe_and_both_hash_keys() {
        let apk = parse_packager_output(
            "result: pass\napk: C:\\out\\game.apk\nsha256: ABC123\npackage_exe: C:\\out\\game.exe\npackage_sha256: DEF456\n",
        );
        assert_eq!(apk.apk_path.as_deref(), Some("C:\\out\\game.apk"));
        assert_eq!(apk.package_exe_path.as_deref(), Some("C:\\out\\game.exe"));
        assert_eq!(apk.sha256.as_deref(), Some("DEF456"));
    }

    #[test]
    fn output_tail_is_bounded_and_keeps_last_error_lines() {
        let output = (0..30)
            .map(|index| format!("line-{index}"))
            .collect::<Vec<_>>()
            .join("\n");
        let tail = compact_output_tail(&output);
        assert!(tail.contains("line-29"));
        assert!(tail.contains("line-22"));
        assert!(!tail.contains("line-0"));
        assert!(tail.chars().count() <= 1201);
    }

    #[test]
    fn sha256_matches_known_bytes() {
        let path = env::temp_dir().join(format!("must-you-package-sha-{}.bin", std::process::id()));
        fs::write(&path, b"abc").unwrap();
        assert_eq!(
            file_sha256(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn artifact_kind_labels_match_platform_contract() {
        assert_eq!(
            ArtifactKind::from_platform(RuntimePlatform::Android)
                .unwrap()
                .label(),
            "APK"
        );
        assert_eq!(
            ArtifactKind::from_platform(RuntimePlatform::Windows)
                .unwrap()
                .label(),
            "EXE"
        );
        assert!(ArtifactKind::from_platform(RuntimePlatform::Linux).is_err());
    }

    #[test]
    fn android_plan_matches_flutter_script_arguments_and_omits_non_parameters() {
        let plan = build_command_plan(&job_spec(RuntimePlatform::Android)).unwrap();
        assert!(plan.script.ends_with("Invoke-EngineApkPackager.ps1"));
        assert!(
            plan.output_dir
                .ends_with(Path::new("release/gamelaucher_android/packed"))
        );
        for required in [
            "-Action",
            "PackageGameLaucherApk",
            "-SelectedAndroidAbis",
            "arm64-v8a",
            "-SelectedGameSourceKind",
            "directory",
            "-RuntimePerformanceLabel",
            "balanced",
            "-PackageApplicationId",
            "com.example.game",
            "-PackageVersionName",
            "1.2.3",
        ] {
            assert!(
                plan.args.iter().any(|value| value == required),
                "{required}"
            );
        }
        assert!(
            !plan
                .args
                .iter()
                .any(|value| value == "-RuntimeMenuRequired")
        );
        assert!(
            !plan
                .args
                .iter()
                .any(|value| value == "-RuntimeGraphicsPackageSizeEvidenceSource")
        );
    }

    #[test]
    fn windows_plan_uses_platform_action_and_omits_android_customization() {
        let plan = build_command_plan(&job_spec(RuntimePlatform::Windows)).unwrap();
        assert!(
            plan.script
                .ends_with("Invoke-CrossPlatformGamePackager.ps1")
        );
        assert!(
            plan.output_dir
                .ends_with(Path::new("release/cross_platform_packages/windows"))
        );
        for required in [
            "-Platform",
            "windows",
            "-Action",
            "PackageWindowsExe",
            "-RuntimeWineDirectXMode",
            "dxvk",
            "-PackageApplicationId",
            "com.example.game",
        ] {
            assert!(
                plan.args.iter().any(|value| value == required),
                "{required}"
            );
        }
        assert!(!plan.args.iter().any(|value| value == "-PackageVersionName"));
        assert!(
            !plan
                .args
                .iter()
                .any(|value| value == "-SelectedAndroidAbis")
        );
    }
}
