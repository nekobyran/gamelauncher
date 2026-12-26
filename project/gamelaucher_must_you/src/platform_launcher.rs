//! External launcher routing mirrored from Flutter `PlatformLauncherService`,
//! `ExternalLauncherCatalog` and `PlatformLaunchTarget`.
//!
//! Only launchers with a public, verified target-receiving contract receive the
//! selected game path. Every other Android application is opened without a
//! target and reported as a degraded launch.

use std::path::Path;

use crate::engine_status::AndroidPackageProbe;
use crate::state::PlatformLaunchTarget;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LauncherAvailabilityState {
    Available,
    Degraded,
    Unavailable,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct LauncherAvailability {
    pub launcher_id: String,
    pub state: Option<LauncherAvailabilityState>,
    pub evidence: String,
    pub reason: String,
    pub can_open_target: bool,
    pub resolved_package_id: Option<String>,
    pub resolved_version_name: Option<String>,
    pub resolved_version_code: Option<i64>,
    pub resolved_executable_path: Option<String>,
}

impl LauncherAvailability {
    pub fn can_launch(&self) -> bool {
        matches!(
            self.state,
            Some(LauncherAvailabilityState::Available | LauncherAvailabilityState::Degraded)
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlatformLaunchResult {
    pub started: bool,
    pub degraded: bool,
    pub message: String,
    pub resolved_package_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LauncherChoice {
    pub id: Option<&'static str>,
    pub label: &'static str,
}

pub const ANDROID_LAUNCHER_CHOICES: &[LauncherChoice] = &[
    LauncherChoice {
        id: None,
        label: "应用内引擎",
    },
    LauncherChoice {
        id: Some("ppsspp"),
        label: "PPSSPP",
    },
    LauncherChoice {
        id: Some("winlator"),
        label: "Winlator",
    },
    LauncherChoice {
        id: Some("gameHub"),
        label: "盖世 / GameHub",
    },
    LauncherChoice {
        id: Some("azaharPlus"),
        label: "AzaharPlus",
    },
    LauncherChoice {
        id: Some("joiPlayRpgm"),
        label: "JoiPlay RPGM 1.22.00",
    },
    LauncherChoice {
        id: Some("systemApplication"),
        label: "其他 Android 应用",
    },
];

pub const DESKTOP_LAUNCHER_CHOICES: &[LauncherChoice] = &[
    LauncherChoice {
        id: None,
        label: "应用内引擎",
    },
    LauncherChoice {
        id: Some("customExecutable"),
        label: "外置 EXE / 可执行程序",
    },
];

pub fn launcher_choices(android: bool) -> &'static [LauncherChoice] {
    if android {
        ANDROID_LAUNCHER_CHOICES
    } else {
        DESKTOP_LAUNCHER_CHOICES
    }
}

pub fn launcher_label(id: Option<&str>) -> &'static str {
    match id {
        None => "应用内引擎",
        Some("customExecutable") => "外置 EXE / 可执行程序",
        Some("ppsspp") => "PPSSPP",
        Some("winlator") => "Winlator",
        Some("gameHub") => "盖世 / GameHub",
        Some("azaharPlus") => "AzaharPlus",
        Some("joiPlayRpgm") => "JoiPlay RPGM 1.22.00",
        Some("systemApplication") => "其他 Android 应用",
        Some(other) => {
            let _ = other;
            "未知外置启动器"
        }
    }
}

fn spec_parts(
    launcher_id: &str,
) -> (
    &'static [&'static str],
    &'static [&'static str],
    &'static [(&'static str, &'static str)],
    bool,
) {
    if launcher_id == "systemApplication" {
        return (&[], &[], &[], false);
    }
    match crate::engine_status::android_launcher_spec(launcher_id) {
        Some(spec) => (
            spec.launch_packages,
            spec.required_packages,
            spec.required_version_names,
            spec.target_passing_verified,
        ),
        None => (&[], &[], &[], false),
    }
}

fn merge_packages(first: Option<&str>, rest: &[&str]) -> Vec<String> {
    let mut packages: Vec<String> = Vec::new();
    let mut push = |value: &str| {
        let value = value.trim();
        if !value.is_empty() && !packages.iter().any(|existing| existing == value) {
            packages.push(value.to_owned());
        }
    };
    if let Some(custom) = first {
        push(custom);
    }
    for package in rest {
        push(package);
    }
    packages
}

pub fn android_launch_packages(launcher_id: &str, custom_package_id: Option<&str>) -> Vec<String> {
    let (candidates, _, _, _) = spec_parts(launcher_id);
    merge_packages(custom_package_id, candidates)
}

pub fn android_probe_packages(launcher_id: &str, custom_package_id: Option<&str>) -> Vec<String> {
    let (candidates, required, _, _) = spec_parts(launcher_id);
    let mut all: Vec<&str> = Vec::new();
    all.extend(candidates.iter().copied());
    all.extend(required.iter().copied());
    merge_packages(custom_package_id, &all)
}

pub fn probe(target: &PlatformLaunchTarget) -> LauncherAvailability {
    let Some(launcher_id) = target.normalized_launcher_id() else {
        return LauncherAvailability {
            state: Some(LauncherAvailabilityState::Unavailable),
            evidence: "missing_launcher_id".into(),
            reason: "未选择外置启动器。".into(),
            ..LauncherAvailability::default()
        };
    };
    if target.is_windows_executable() {
        return probe_executable(target, launcher_id);
    }
    if launcher_id != "systemApplication"
        && crate::engine_status::android_launcher_spec(launcher_id).is_none()
    {
        return LauncherAvailability {
            launcher_id: launcher_id.to_owned(),
            state: Some(LauncherAvailabilityState::Unavailable),
            evidence: format!("launcherId={launcher_id}"),
            reason: "未知的外置启动器。".into(),
            ..LauncherAvailability::default()
        };
    }
    let package_ids = android_probe_packages(launcher_id, target.normalized_package_id());
    if package_ids.is_empty() {
        return LauncherAvailability {
            launcher_id: launcher_id.to_owned(),
            state: Some(LauncherAvailabilityState::Unavailable),
            evidence: "android_package_candidates=empty".into(),
            reason: "请填写 Android 应用包名。".into(),
            ..LauncherAvailability::default()
        };
    }
    #[cfg(target_os = "android")]
    {
        let mut probes = Vec::new();
        for package_id in &package_ids {
            match crate::android_host::probe_package(package_id) {
                Ok(probe) => probes.push(probe),
                Err(error) => {
                    return LauncherAvailability {
                        launcher_id: launcher_id.to_owned(),
                        state: Some(LauncherAvailabilityState::Unavailable),
                        evidence: "platform_error=probe".into(),
                        reason: format!("Android 包管理器探测失败：{error}"),
                        ..LauncherAvailability::default()
                    };
                }
            }
        }
        evaluate_android_launcher(launcher_id, target.normalized_package_id(), &probes)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = package_ids;
        LauncherAvailability {
            launcher_id: launcher_id.to_owned(),
            state: Some(LauncherAvailabilityState::Unsupported),
            evidence: format!("host={}", host_name()),
            reason: "当前平台尚未实现应用程序包探测。".into(),
            ..LauncherAvailability::default()
        }
    }
}

#[cfg(not(target_os = "android"))]
fn host_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "ios") {
        "ios"
    } else {
        "linux"
    }
}

fn probe_executable(target: &PlatformLaunchTarget, launcher_id: &str) -> LauncherAvailability {
    if cfg!(target_os = "android") || cfg!(target_os = "ios") {
        return LauncherAvailability {
            launcher_id: launcher_id.to_owned(),
            state: Some(LauncherAvailabilityState::Unsupported),
            evidence: format!("host={}", if cfg!(target_os = "android") { "android" } else { "ios" }),
            reason: "当前平台不允许直接启动外置可执行文件。".into(),
            ..LauncherAvailability::default()
        };
    }
    let executable = target
        .executable_path
        .as_deref()
        .map(str::trim)
        .unwrap_or("");
    if executable.is_empty() {
        return LauncherAvailability {
            launcher_id: launcher_id.to_owned(),
            state: Some(LauncherAvailabilityState::Unavailable),
            evidence: "executable_path=empty".into(),
            reason: "未设置外置可执行文件。".into(),
            ..LauncherAvailability::default()
        };
    }
    if !Path::new(executable).is_file() {
        return LauncherAvailability {
            launcher_id: launcher_id.to_owned(),
            state: Some(LauncherAvailabilityState::Unavailable),
            evidence: format!("executable={executable}; exists=false"),
            reason: "外置可执行文件不存在或不是文件。".into(),
            ..LauncherAvailability::default()
        };
    }
    LauncherAvailability {
        launcher_id: launcher_id.to_owned(),
        state: Some(LauncherAvailabilityState::Available),
        evidence: format!("executable={executable}; exists=true"),
        reason: "外置可执行文件可启动。".into(),
        can_open_target: true,
        resolved_executable_path: Some(executable.to_owned()),
        ..LauncherAvailability::default()
    }
}

fn probe_evidence(probes: &[AndroidPackageProbe], requested: &[String]) -> String {
    if probes.is_empty() {
        return format!("packages={}; response=empty", requested.join(","));
    }
    probes
        .iter()
        .map(|probe| {
            format!(
                "{}:installed={},launchable={},version={},code={}",
                probe.package_id,
                probe.installed,
                probe.launchable,
                probe.version_name.as_deref().unwrap_or("unknown"),
                probe
                    .version_code
                    .map(|value| value.to_string())
                    .unwrap_or_else(|| "unknown".to_owned())
            )
        })
        .collect::<Vec<_>>()
        .join(";")
}

pub fn evaluate_android_launcher(
    launcher_id: &str,
    custom_package_id: Option<&str>,
    probes: &[AndroidPackageProbe],
) -> LauncherAvailability {
    let (candidates, required, required_versions, target_passing_verified) =
        spec_parts(launcher_id);
    let launch_ids = merge_packages(custom_package_id, candidates);
    let mut probe_source: Vec<&str> = candidates.to_vec();
    probe_source.extend(required.iter().copied());
    let probe_ids = merge_packages(custom_package_id, &probe_source);
    let evidence = probe_evidence(probes, &probe_ids);
    let probe_for = |package_id: &str| {
        probes
            .iter()
            .find(|probe| probe.package_id == package_id)
    };
    let Some(launch_probe) = launch_ids.iter().find_map(|package_id| {
        probe_for(package_id).filter(|probe| probe.installed && probe.launchable)
    }) else {
        return LauncherAvailability {
            launcher_id: launcher_id.to_owned(),
            state: Some(LauncherAvailabilityState::Unavailable),
            evidence,
            reason: "未检测到可启动的外置应用。".into(),
            ..LauncherAvailability::default()
        };
    };
    let missing_required: Vec<&str> = required
        .iter()
        .copied()
        .filter(|package_id| !probe_for(package_id).is_some_and(|probe| probe.installed))
        .collect();
    if !missing_required.is_empty() {
        return LauncherAvailability {
            launcher_id: launcher_id.to_owned(),
            state: Some(LauncherAvailabilityState::Unavailable),
            evidence,
            reason: format!("缺少必需插件：{}", missing_required.join(", ")),
            resolved_package_id: Some(launch_probe.package_id.clone()),
            resolved_version_name: launch_probe.version_name.clone(),
            resolved_version_code: launch_probe.version_code,
            ..LauncherAvailability::default()
        };
    }
    let version_mismatches: Vec<String> = required_versions
        .iter()
        .filter_map(|(package_id, required_version)| {
            let actual = probe_for(package_id)
                .and_then(|probe| probe.version_name.as_deref())
                .unwrap_or("unknown");
            (actual != *required_version)
                .then(|| format!("{package_id}={actual}，要求 {required_version}"))
        })
        .collect();
    let version_mismatch = !version_mismatches.is_empty();
    let can_open_target = target_passing_verified && !version_mismatch;
    let state = if version_mismatch || !target_passing_verified {
        LauncherAvailabilityState::Degraded
    } else {
        LauncherAvailabilityState::Available
    };
    let reason = if version_mismatch {
        format!(
            "应用可启动，但插件版本不匹配：{}",
            version_mismatches.join("; ")
        )
    } else if target_passing_verified {
        "外置应用及目标传递契约可用。".into()
    } else {
        "可打开外置应用，但需在应用内选择游戏文件。".into()
    };
    LauncherAvailability {
        launcher_id: launcher_id.to_owned(),
        state: Some(state),
        evidence,
        reason,
        can_open_target,
        resolved_package_id: Some(launch_probe.package_id.clone()),
        resolved_version_name: launch_probe.version_name.clone(),
        resolved_version_code: launch_probe.version_code,
        resolved_executable_path: None,
    }
}

pub fn launch(target: &PlatformLaunchTarget, game_path: &str) -> Result<PlatformLaunchResult, String> {
    let availability = probe(target);
    if !availability.can_launch() {
        return Err(availability.reason);
    }
    if target.is_windows_executable() {
        let executable = availability
            .resolved_executable_path
            .as_deref()
            .ok_or_else(|| "未设置外置可执行文件。".to_owned())?;
        let arguments: Vec<String> = target
            .arguments
            .iter()
            .map(|argument| {
                if argument == "{game}" {
                    game_path.to_owned()
                } else {
                    argument.clone()
                }
            })
            .collect();
        let mut command = std::process::Command::new(executable);
        command.args(&arguments);
        if let Some(parent) = Path::new(executable).parent() {
            command.current_dir(parent);
        }
        command
            .spawn()
            .map_err(|error| format!("外置可执行程序启动失败：{error}"))?;
        return Ok(PlatformLaunchResult {
            started: true,
            degraded: false,
            message: "外置可执行程序已启动。".into(),
            resolved_package_id: None,
        });
    }
    let launcher_id = target
        .normalized_launcher_id()
        .ok_or_else(|| "未选择外置启动器。".to_owned())?;
    #[cfg(target_os = "android")]
    {
        let packages =
            android_launch_packages(launcher_id, target.normalized_package_id());
        let result = crate::android_host::launch_application(
            &packages,
            launcher_id,
            game_path,
            availability.can_open_target,
        )?;
        if !result.started {
            return Err(result.message);
        }
        let degraded = !result.can_open_target;
        Ok(PlatformLaunchResult {
            started: true,
            degraded,
            message: if degraded {
                "外置应用已打开，请在应用内选择游戏文件。".into()
            } else {
                "外置应用已打开游戏。".into()
            },
            resolved_package_id: result.package_id,
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (launcher_id, game_path, availability);
        Err("当前平台尚未实现外置应用启动。".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::GameEntry;

    fn probe_for(package_id: &str, installed: bool, launchable: bool, version: Option<&str>, code: Option<i64>) -> AndroidPackageProbe {
        AndroidPackageProbe {
            package_id: package_id.to_owned(),
            installed,
            launchable,
            version_name: version.map(str::to_owned),
            version_code: code,
        }
    }

    #[test]
    fn ppsspp_contract_marks_target_passing_available_and_other_apps_degraded() {
        let ppsspp = vec![probe_for("org.ppsspp.ppsspp", true, true, Some("1.18"), Some(11800))];
        let available = evaluate_android_launcher("ppsspp", None, &ppsspp);
        assert_eq!(available.state, Some(LauncherAvailabilityState::Available));
        assert!(available.can_open_target && available.can_launch());
        assert_eq!(available.reason, "外置应用及目标传递契约可用。");
        assert_eq!(available.resolved_package_id.as_deref(), Some("org.ppsspp.ppsspp"));
        assert_eq!(available.resolved_version_code, Some(11800));

        let winlator = vec![probe_for("com.winlator", true, true, Some("7.1"), Some(71))];
        let degraded = evaluate_android_launcher("winlator", None, &winlator);
        assert_eq!(degraded.state, Some(LauncherAvailabilityState::Degraded));
        assert!(!degraded.can_open_target && degraded.can_launch());
        assert_eq!(degraded.reason, "可打开外置应用，但需在应用内选择游戏文件。");

        let missing = evaluate_android_launcher("ppsspp", None, &[]);
        assert_eq!(missing.state, Some(LauncherAvailabilityState::Unavailable));
        assert!(!missing.can_launch());
        assert_eq!(missing.reason, "未检测到可启动的外置应用。");
        assert!(missing.evidence.contains("packages=org.ppsspp.ppsspp,org.ppsspp.ppssppgold,org.ppsspp.ppsspplegacy"));
    }

    #[test]
    fn joiplay_plugin_requirements_and_custom_package_rules_match_source() {
        let main_only = vec![probe_for("cyou.joiplay.joiplay", true, true, Some("1.22.00"), Some(122))];
        let missing = evaluate_android_launcher("joiPlayRpgm", None, &main_only);
        assert_eq!(missing.state, Some(LauncherAvailabilityState::Unavailable));
        assert_eq!(missing.reason, "缺少必需插件：cyou.joiplay.rpgm");

        let wrong_plugin = vec![
            probe_for("cyou.joiplay.joiplay", true, true, Some("1.22.00"), Some(122)),
            probe_for("cyou.joiplay.rpgm", true, false, Some("1.21.00"), Some(121)),
        ];
        let degraded = evaluate_android_launcher("joiPlayRpgm", None, &wrong_plugin);
        assert_eq!(degraded.state, Some(LauncherAvailabilityState::Degraded));
        assert!(!degraded.can_open_target && degraded.can_launch());
        assert!(degraded.reason.contains("cyou.joiplay.rpgm=1.21.00，要求 1.22.00"));

        let no_package = PlatformLaunchTarget {
            kind: "platformApplication".into(),
            launcher_id: Some("systemApplication".into()),
            ..PlatformLaunchTarget::default()
        };
        assert_eq!(probe(&no_package).reason, "请填写 Android 应用包名。");

        let custom = PlatformLaunchTarget {
            kind: "platformApplication".into(),
            launcher_id: Some("systemApplication".into()),
            package_id: Some("com.example.emulator".into()),
            ..PlatformLaunchTarget::default()
        };
        if !cfg!(target_os = "android") {
            let unsupported = probe(&custom);
            assert_eq!(unsupported.state, Some(LauncherAvailabilityState::Unsupported));
            assert_eq!(unsupported.reason, "当前平台尚未实现应用程序包探测。");
        }
        let custom_probe = vec![probe_for("com.example.emulator", true, true, Some("2.0"), Some(20))];
        let evaluated = evaluate_android_launcher("systemApplication", Some("com.example.emulator"), &custom_probe);
        assert_eq!(evaluated.state, Some(LauncherAvailabilityState::Degraded));
        assert!(!evaluated.can_open_target);
        assert_eq!(evaluated.resolved_package_id.as_deref(), Some("com.example.emulator"));
    }

    #[test]
    fn platform_launch_target_roundtrips_flutter_json_keys() {
        let json = r#"{
            "title": "Lumines",
            "path": "/storage/emulated/0/Download/lumines.iso",
            "platformLaunchTarget": {
                "kind": "platformApplication",
                "launcherId": "ppsspp",
                "packageId": "org.ppsspp.ppssppgold",
                "arguments": ["--fast"]
            }
        }"#;
        let game: GameEntry = serde_json::from_str(json).unwrap();
        let target = game.external_launch_target().unwrap();
        assert!(!target.is_built_in());
        assert_eq!(target.normalized_launcher_id(), Some("ppsspp"));
        assert_eq!(target.normalized_package_id(), Some("org.ppsspp.ppssppgold"));
        assert_eq!(target.arguments, ["--fast"]);
        let stored = serde_json::to_value(&game).unwrap();
        assert_eq!(stored["platformLaunchTarget"]["launcherId"], "ppsspp");
        assert_eq!(stored["platformLaunchTarget"]["packageId"], "org.ppsspp.ppssppgold");
        assert_eq!(stored["platformLaunchTarget"]["arguments"][0], "--fast");

        let built_in: GameEntry = serde_json::from_str(r#"{"path":"/tmp/game"}"#).unwrap();
        assert!(built_in.external_launch_target().is_none());
        let explicit: GameEntry = serde_json::from_str(
            r#"{"path":"/tmp/game","platformLaunchTarget":{"kind":"builtInEngine"}}"#,
        )
        .unwrap();
        assert!(explicit.external_launch_target().is_none());
        assert!(explicit.platform_launch_target.is_some());
    }

    #[test]
    fn launcher_choices_and_labels_match_flutter_editor() {
        assert_eq!(ANDROID_LAUNCHER_CHOICES.len(), 7);
        assert_eq!(ANDROID_LAUNCHER_CHOICES[0].label, "应用内引擎");
        assert_eq!(launcher_label(Some("joiPlayRpgm")), "JoiPlay RPGM 1.22.00");
        assert_eq!(launcher_label(Some("systemApplication")), "其他 Android 应用");
        assert_eq!(DESKTOP_LAUNCHER_CHOICES[1].label, "外置 EXE / 可执行程序");
    }

    #[test]
    fn resolved_runtime_path_matches_launch_target_rules() {
        let mut game = GameEntry {
            path: "/storage/emulated/0/Games/Demo".into(),
            ..GameEntry::default()
        };
        assert_eq!(game.resolved_runtime_path(), "/storage/emulated/0/Games/Demo");
        game.launch_target = Some("data/system/initialize.tjs".into());
        assert_eq!(game.resolved_runtime_path(), "/storage/emulated/0/Games/Demo");
        game.launch_target = Some("script/start.tjs".into());
        assert_eq!(game.resolved_runtime_path(), "/storage/emulated/0/Games/Demo/script");
        game.launch_target_is_file = true;
        assert_eq!(
            game.resolved_runtime_path(),
            "/storage/emulated/0/Games/Demo/script/start.tjs"
        );
        game.launch_target = Some("/absolute/other".into());
        assert_eq!(game.resolved_runtime_path(), "/storage/emulated/0/Games/Demo");
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn desktop_custom_executable_probe_and_missing_path() {
        let missing = PlatformLaunchTarget {
            kind: "windowsExecutable".into(),
            launcher_id: Some("customExecutable".into()),
            executable_path: Some("Z:/missing/tool.exe".into()),
            ..PlatformLaunchTarget::default()
        };
        let availability = probe(&missing);
        assert_eq!(availability.state, Some(LauncherAvailabilityState::Unavailable));
        assert_eq!(availability.reason, "外置可执行文件不存在或不是文件。");

        let game = PlatformLaunchTarget {
            kind: "windowsExecutable".into(),
            launcher_id: Some("customExecutable".into()),
            executable_path: None,
            ..PlatformLaunchTarget::default()
        };
        assert_eq!(probe(&game).reason, "未设置外置可执行文件。");
    }
}
