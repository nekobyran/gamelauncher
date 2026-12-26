//! Engine and external-application status data used by the settings dialog.
//!
//! The built-in rows mirror Flutter's `ExternalLauncherCatalog`. Device-only
//! Android application probes are reported as unsupported on desktop hosts,
//! as in `PlatformLauncherService`. The Windows Android simulator performs a
//! real file and helper-process probe against the installed runtime.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineStatusDescriptor {
    pub id: &'static str,
    pub label: &'static str,
    pub evidence: &'static str,
    pub verified_targets: &'static [&'static str],
    pub summary: &'static str,
}

impl EngineStatusDescriptor {
    pub fn available(&self) -> bool {
        !self.verified_targets.is_empty()
    }
}

pub const BUILTIN_ENGINES: &[EngineStatusDescriptor] = &[
    EngineStatusDescriptor {
        id: "kr2",
        label: "KRKR",
        evidence: "GameEngineType.kr2 + bundled KR2 Android/native route",
        verified_targets: &["android-arm64-v8a", "windows-x64"],
        summary: "已内置原生 KRKR 运行链。",
    },
    EngineStatusDescriptor {
        id: "ons",
        label: "ONS",
        evidence: "GameEngineType.ons + bundled ONScripterYuri route",
        verified_targets: &["android-arm64-v8a", "windows-x64"],
        summary: "已内置 ONScripterYuri 原生运行链。",
    },
    EngineStatusDescriptor {
        id: "rpg",
        label: "RPG / EasyRPG",
        evidence: "GameEngineType.rpg + in-app native EasyRPG route",
        verified_targets: &["android-x86_64", "windows-x64"],
        summary: "已内置 EasyRPG 原生运行链；只展示已有真实启动证据的目标。",
    },
    EngineStatusDescriptor {
        id: "windows",
        label: "Wine",
        evidence: "GameEngineType.windows + signed bundled Wine/Proton + Box64/FEX GameNative route",
        verified_targets: &[],
        summary: "Android 包内已原生内置 Wine 兼容运行链；物理 ARM64 启动证据仍待补齐。",
    },
];

pub const BUILTIN_COMPATIBILITY_RUNTIMES: &[EngineStatusDescriptor] = &[
    EngineStatusDescriptor {
        id: "artemis",
        label: "Artemis",
        evidence: "GameEngineType.artemis + bundled in-app script/WebView route",
        verified_targets: &[],
        summary: "已内置平台 WebView 与 Artemis 脚本适配层；不是独立原生解释器。",
    },
    EngineStatusDescriptor {
        id: "tyrano",
        label: "Tyrano",
        evidence: "GameEngineType.tyrano + bundled in-app WebView route",
        verified_targets: &[],
        summary: "已内置平台 WebView 与 Tyrano 兼容适配层；不是独立原生解释器。",
    },
    EngineStatusDescriptor {
        id: "rmmz",
        label: "RPG Maker MV/MZ",
        evidence: "GameEngineType.rmmz + bundled in-app WebView route",
        verified_targets: &[],
        summary: "已内置平台 WebView 与 RPG Maker MV/MZ Web 运行适配层。",
    },
    EngineStatusDescriptor {
        id: "vn",
        label: "VN Web",
        evidence: "GameEngineType.vn + bundled in-app WebView route",
        verified_targets: &[],
        summary: "已内置平台 WebView 视觉小说兼容运行时。",
    },
    EngineStatusDescriptor {
        id: "webOther",
        label: "通用 Web",
        evidence: "GameEngineType.webOther + bundled in-app WebView route",
        verified_targets: &[],
        summary: "已内置平台 WebView 通用本地 Web 运行时。",
    },
    EngineStatusDescriptor {
        id: "rpgRgss",
        label: "RPG Maker XP/VX/VX Ace",
        evidence: "GameEngineType.rpgRgss + bundled Wine compatibility route",
        verified_targets: &[],
        summary: "RGSS 游戏已拥有独立引擎身份；当前内置路径复用 Wine，JoiPlay RPGM 仍可作为外置覆盖启动器。",
    },
    EngineStatusDescriptor {
        id: "renpy",
        label: "Ren'Py",
        evidence: "GameEngineType.renpy + bundled Wine compatibility route",
        verified_targets: &[],
        summary: "已独立识别与打包 Ren'Py Windows 游戏；当前复用内置 Wine 兼容层，不宣称原生 Ren'Py 解释器。",
    },
    EngineStatusDescriptor {
        id: "godot",
        label: "Godot",
        evidence: "GameEngineType.godot + bundled Wine compatibility route",
        verified_targets: &[],
        summary: "已独立识别与打包 Godot Windows 导出；当前复用内置 Wine 兼容层。",
    },
    EngineStatusDescriptor {
        id: "siglus",
        label: "Siglus / SL",
        evidence: "GameEngineType.siglus + bundled Wine compatibility route",
        verified_targets: &[],
        summary: "已独立识别与打包 VisualArt’s SiglusEngine（SL）游戏；当前复用内置 Wine 兼容层。",
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExternalLauncherStatusDescriptor {
    pub id: &'static str,
    pub label: &'static str,
    pub summary: &'static str,
}

pub const PROBED_EXTERNAL_LAUNCHERS: &[ExternalLauncherStatusDescriptor] = &[
    ExternalLauncherStatusDescriptor {
        id: "ppsspp",
        label: "PPSSPP",
        summary: "支持公开 ACTION_VIEW ROM 启动契约；GPL 开源，可研究内置，但仍需原生核心、许可证、输入与存储重构。",
    },
    ExternalLauncherStatusDescriptor {
        id: "winlator",
        label: "Winlator",
        summary: "依赖完整 Wine/Box64 容器；工程已有自有 Wine 路线，不重复嵌入。",
    },
    ExternalLauncherStatusDescriptor {
        id: "gameHub",
        label: "盖世 / GameHub",
        summary: "保持外置，不分发或捆绑第三方 APK；包名可由用户覆盖。",
    },
    ExternalLauncherStatusDescriptor {
        id: "azaharPlus",
        label: "AzaharPlus",
        summary: "GPL-2.0 开源，可研究内置；需 3DS 原生核心、许可证、输入和存储重构。",
    },
    ExternalLauncherStatusDescriptor {
        id: "joiPlayRpgm",
        label: "JoiPlay RPG Maker Plugin 1.22.00",
        summary: "JoiPlay 主程序与插件保持外置；不捆绑其 APK，版本需以设备实装信息验证。",
    },
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AndroidPackageProbe {
    pub package_id: String,
    pub installed: bool,
    pub launchable: bool,
    pub version_name: Option<String>,
    pub version_code: Option<i64>,
}

pub(crate) struct AndroidLauncherSpec {
    pub(crate) id: &'static str,
    pub(crate) launch_packages: &'static [&'static str],
    pub(crate) required_packages: &'static [&'static str],
    pub(crate) required_version_names: &'static [(&'static str, &'static str)],
    pub(crate) target_passing_verified: bool,
}

const ANDROID_LAUNCHER_SPECS: &[AndroidLauncherSpec] = &[
    AndroidLauncherSpec {
        id: "ppsspp",
        launch_packages: &[
            "org.ppsspp.ppsspp",
            "org.ppsspp.ppssppgold",
            "org.ppsspp.ppsspplegacy",
        ],
        required_packages: &[],
        required_version_names: &[],
        target_passing_verified: true,
    },
    AndroidLauncherSpec {
        id: "winlator",
        launch_packages: &["com.winlator"],
        required_packages: &[],
        required_version_names: &[],
        target_passing_verified: false,
    },
    AndroidLauncherSpec {
        id: "gameHub",
        launch_packages: &["com.xiaoji.egggame", "com.xj.landscape.launcher"],
        required_packages: &[],
        required_version_names: &[],
        target_passing_verified: false,
    },
    AndroidLauncherSpec {
        id: "azaharPlus",
        launch_packages: &["org.azahar_emu.azahar", "io.github.lime3ds.android"],
        required_packages: &[],
        required_version_names: &[],
        target_passing_verified: false,
    },
    AndroidLauncherSpec {
        id: "joiPlayRpgm",
        launch_packages: &["cyou.joiplay.joiplay"],
        required_packages: &["cyou.joiplay.rpgm"],
        required_version_names: &[("cyou.joiplay.rpgm", "1.22.00")],
        target_passing_verified: false,
    },
];

pub(crate) fn android_launcher_spec(id: &str) -> Option<&'static AndroidLauncherSpec> {
    ANDROID_LAUNCHER_SPECS.iter().find(|spec| spec.id == id)
}

pub(crate) fn android_probe_packages(spec: &AndroidLauncherSpec) -> Vec<&'static str> {
    let mut packages = Vec::new();
    for package in spec
        .launch_packages
        .iter()
        .chain(spec.required_packages.iter())
    {
        if !packages.contains(package) {
            packages.push(*package);
        }
    }
    packages
}

fn evaluate_android_launcher(id: &str, probes: &[AndroidPackageProbe]) -> ExternalAvailability {
    let Some(spec) = android_launcher_spec(id) else {
        return ExternalAvailability {
            state: ExternalAvailabilityState::Unsupported,
            reason: "未知的 Android 外置启动器。".into(),
            evidence: format!("launcherId={id}"),
            resolved_version_name: None,
        };
    };
    let evidence = if probes.is_empty() {
        format!(
            "packages={}; response=empty",
            android_probe_packages(spec).join(",")
        )
    } else {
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
    };
    let probe_for = |package_id: &str| probes.iter().find(|probe| probe.package_id == package_id);
    let launch_probe = spec.launch_packages.iter().find_map(|package_id| {
        probe_for(package_id).filter(|probe| probe.installed && probe.launchable)
    });
    let Some(launch_probe) = launch_probe else {
        return ExternalAvailability {
            state: ExternalAvailabilityState::Unavailable,
            reason: "未检测到可启动的外置应用。".into(),
            evidence,
            resolved_version_name: None,
        };
    };
    let missing_required: Vec<&str> = spec
        .required_packages
        .iter()
        .copied()
        .filter(|package_id| !probe_for(package_id).is_some_and(|probe| probe.installed))
        .collect();
    if !missing_required.is_empty() {
        return ExternalAvailability {
            state: ExternalAvailabilityState::Unavailable,
            reason: format!("缺少必需插件：{}", missing_required.join(", ")),
            evidence,
            resolved_version_name: launch_probe.version_name.clone(),
        };
    }
    let version_mismatches: Vec<String> = spec
        .required_version_names
        .iter()
        .filter_map(|(package_id, required)| {
            let actual = probe_for(package_id)
                .and_then(|probe| probe.version_name.as_deref())
                .unwrap_or("unknown");
            (actual != *required).then(|| format!("{package_id}={actual}，要求 {required}"))
        })
        .collect();
    if !version_mismatches.is_empty() {
        return ExternalAvailability {
            state: ExternalAvailabilityState::Degraded,
            reason: format!(
                "应用可启动，但插件版本不匹配：{}",
                version_mismatches.join("; ")
            ),
            evidence,
            resolved_version_name: launch_probe.version_name.clone(),
        };
    }
    if spec.target_passing_verified {
        ExternalAvailability {
            state: ExternalAvailabilityState::Available,
            reason: "外置应用及目标传递契约可用。".into(),
            evidence,
            resolved_version_name: launch_probe.version_name.clone(),
        }
    } else {
        ExternalAvailability {
            state: ExternalAvailabilityState::Degraded,
            reason: "可打开外置应用，但需在应用内选择游戏文件。".into(),
            evidence,
            resolved_version_name: launch_probe.version_name.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternalAvailabilityState {
    Available,
    Degraded,
    Unsupported,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalAvailability {
    pub state: ExternalAvailabilityState,
    pub reason: String,
    pub evidence: String,
    pub resolved_version_name: Option<String>,
}

impl ExternalAvailability {
    pub fn label(&self) -> &'static str {
        match self.state {
            ExternalAvailabilityState::Available => "可用",
            ExternalAvailabilityState::Degraded => "部分可用",
            ExternalAvailabilityState::Unsupported => "当前平台不支持",
            ExternalAvailabilityState::Unavailable => "未检测到",
        }
    }
}

pub fn probe_external_launcher(id: &str) -> ExternalAvailability {
    #[cfg(target_os = "android")]
    {
        let Some(spec) = android_launcher_spec(id) else {
            return evaluate_android_launcher(id, &[]);
        };
        let mut probes = Vec::new();
        for package_id in android_probe_packages(spec) {
            match crate::android_host::probe_package(package_id) {
                Ok(probe) => probes.push(probe),
                Err(error) => {
                    return ExternalAvailability {
                        state: ExternalAvailabilityState::Unavailable,
                        reason: format!("Android 包管理器探测失败：{error}"),
                        evidence: format!("package={package_id}"),
                        resolved_version_name: None,
                    };
                }
            }
        }
        return evaluate_android_launcher(id, &probes);
    }
    #[cfg(not(target_os = "android"))]
    {
        let host = if cfg!(target_os = "windows") {
            "windows"
        } else if cfg!(target_os = "macos") {
            "macos"
        } else if cfg!(target_os = "linux") {
            "linux"
        } else {
            "unsupported"
        };
        ExternalAvailability {
            state: ExternalAvailabilityState::Unsupported,
            reason: "当前平台尚未实现应用程序包探测。".into(),
            evidence: format!("host={host}"),
            resolved_version_name: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SimulatorState {
    Checking,
    Unsupported,
    Unavailable,
    Invalid,
    Ready,
    Running,
    Launching,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimulatorStatus {
    pub state: SimulatorState,
    pub message: String,
    pub runtime_root: Option<PathBuf>,
}

impl SimulatorStatus {
    pub fn checking() -> Self {
        Self {
            state: SimulatorState::Checking,
            message: "正在校验内置模拟器运行时…".into(),
            runtime_root: None,
        }
    }

    pub fn unsupported() -> Self {
        Self {
            state: SimulatorState::Unsupported,
            message: "仅 Windows 发行版提供内置 Android 模拟器。".into(),
            runtime_root: None,
        }
    }

    pub fn unavailable(runtime_root: PathBuf) -> Self {
        Self {
            state: SimulatorState::Unavailable,
            message: "模拟器运行时未随当前 Windows 发行版安装。".into(),
            runtime_root: Some(runtime_root),
        }
    }

    pub fn invalid(message: impl Into<String>, runtime_root: Option<PathBuf>) -> Self {
        Self {
            state: SimulatorState::Invalid,
            message: message.into(),
            runtime_root,
        }
    }

    pub fn ready(runtime_root: PathBuf) -> Self {
        Self {
            state: SimulatorState::Ready,
            message: "API 35 x86_64 精简壳镜像已通过完整性校验。".into(),
            runtime_root: Some(runtime_root),
        }
    }

    pub fn running(runtime_root: PathBuf) -> Self {
        Self {
            state: SimulatorState::Running,
            message: "Android 模拟器已启动。".into(),
            runtime_root: Some(runtime_root),
        }
    }

    pub fn can_launch(&self) -> bool {
        self.state == SimulatorState::Ready
    }
}

pub fn simulator_runtime_root(executable: &Path) -> PathBuf {
    executable
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("android-simulator")
}

pub fn probe_simulator() -> SimulatorStatus {
    let executable = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("."));
    probe_simulator_at(&executable, cfg!(target_os = "windows"))
}

pub fn probe_simulator_at(executable: &Path, is_windows: bool) -> SimulatorStatus {
    if !is_windows {
        return SimulatorStatus::unsupported();
    }
    let runtime_root = simulator_runtime_root(executable);
    let helper = runtime_root
        .join("bin")
        .join("gamelaucher-android-simulator.exe");
    if !helper.is_file() || !runtime_root.join("runtime-manifest.json").is_file() {
        return SimulatorStatus::unavailable(runtime_root);
    }
    match run_hidden(&helper, &["verify", "--runtime-root"], &runtime_root)
        .and_then(|output| helper_output(output, "模拟器运行时完整性校验失败。"))
    {
        Ok(()) => SimulatorStatus::ready(runtime_root),
        Err(message) => SimulatorStatus::invalid(message, Some(runtime_root)),
    }
}

pub fn launch_simulator(runtime_root: &Path) -> SimulatorStatus {
    if !cfg!(target_os = "windows") {
        return SimulatorStatus::unsupported();
    }
    let helper = runtime_root
        .join("bin")
        .join("gamelaucher-android-simulator.exe");
    if !helper.is_file() || !runtime_root.join("runtime-manifest.json").is_file() {
        return SimulatorStatus::unavailable(runtime_root.to_path_buf());
    }
    match run_hidden(&helper, &["launch", "--runtime-root"], runtime_root)
        .and_then(|output| helper_output(output, "Android 模拟器启动失败。"))
    {
        Ok(()) => SimulatorStatus::running(runtime_root.to_path_buf()),
        Err(message) => SimulatorStatus::invalid(message, Some(runtime_root.to_path_buf())),
    }
}

fn run_hidden(helper: &Path, flags: &[&str], runtime_root: &Path) -> Result<Output, String> {
    let root = runtime_root.to_string_lossy();
    let mut command = Command::new(helper);
    command
        .args(flags)
        .arg(root.as_ref())
        .current_dir(runtime_root);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.output().map_err(|error| error.to_string())
}

fn helper_output(output: Output, fallback: &str) -> Result<(), String> {
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Err(if stderr.is_empty() {
        fallback.to_owned()
    } else {
        stderr
    })
}

pub fn simulator_manifest_present(runtime_root: &Path) -> bool {
    fs::metadata(runtime_root.join("runtime-manifest.json"))
        .is_ok_and(|metadata| metadata.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(label: &str) -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "must-you-engine-status-{label}-{}-{nonce}",
            std::process::id()
        ))
    }

    #[test]
    fn catalog_matches_the_source_section_counts_and_wine_gap() {
        assert_eq!(BUILTIN_ENGINES.len(), 4);
        assert_eq!(BUILTIN_COMPATIBILITY_RUNTIMES.len(), 9);
        assert_eq!(PROBED_EXTERNAL_LAUNCHERS.len(), 5);
        assert!(!BUILTIN_ENGINES[3].available());
        assert!(BUILTIN_ENGINES[0].available());
    }

    #[test]
    fn desktop_external_launcher_probe_reports_platform_unsupported() {
        let availability = probe_external_launcher("ppsspp");
        if !cfg!(target_os = "android") {
            assert_eq!(availability.state, ExternalAvailabilityState::Unsupported);
            assert_eq!(availability.reason, "当前平台尚未实现应用程序包探测。");
            assert!(availability.evidence.starts_with("host="));
        }
    }

    #[test]
    fn android_launcher_probe_matches_target_and_plugin_rules() {
        let ppsspp =
            android_package_probe("org.ppsspp.ppsspp", true, true, Some("1.18"), Some(11800));
        let availability = evaluate_android_launcher("ppsspp", &[ppsspp]);
        assert_eq!(availability.state, ExternalAvailabilityState::Available);
        assert_eq!(availability.resolved_version_name.as_deref(), Some("1.18"));
        assert!(availability.reason.contains("目标传递契约可用"));

        let joiplay = android_package_probe(
            "cyou.joiplay.joiplay",
            true,
            true,
            Some("1.22.00"),
            Some(122),
        );
        let missing = evaluate_android_launcher("joiPlayRpgm", &[joiplay.clone()]);
        assert_eq!(missing.state, ExternalAvailabilityState::Unavailable);
        assert!(missing.reason.contains("缺少必需插件"));
        assert!(missing.reason.contains("cyou.joiplay.rpgm"));

        let wrong_plugin =
            android_package_probe("cyou.joiplay.rpgm", true, false, Some("1.21.00"), Some(121));
        let degraded = evaluate_android_launcher("joiPlayRpgm", &[joiplay, wrong_plugin]);
        assert_eq!(degraded.state, ExternalAvailabilityState::Degraded);
        assert!(degraded.reason.contains("插件版本不匹配"));
        assert!(
            degraded
                .evidence
                .contains("cyou.joiplay.rpgm:installed=true")
        );
    }

    fn android_package_probe(
        package_id: &str,
        installed: bool,
        launchable: bool,
        version_name: Option<&str>,
        version_code: Option<i64>,
    ) -> AndroidPackageProbe {
        AndroidPackageProbe {
            package_id: package_id.into(),
            installed,
            launchable,
            version_name: version_name.map(str::to_owned),
            version_code,
        }
    }

    #[test]
    fn simulator_probe_requires_manifest_and_helper_before_claiming_ready() {
        let root = temp_root("missing");
        let executable = root.join("GameLauncher.exe");
        fs::create_dir_all(&root).expect("temp root");
        let status = probe_simulator_at(&executable, true);
        assert_eq!(status.state, SimulatorState::Unavailable);
        assert_eq!(status.message, "模拟器运行时未随当前 Windows 发行版安装。");
        assert_eq!(status.runtime_root, Some(root.join("android-simulator")));
        assert!(!simulator_manifest_present(&root.join("android-simulator")));
        let _ = fs::remove_dir_all(root);
    }
}
