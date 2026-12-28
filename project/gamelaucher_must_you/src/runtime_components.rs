//! Runtime component catalogue and on-disk installation inspection.
//!
//! Descriptor names, descriptions and target restrictions mirror the Flutter
//! `RuntimeComponentCatalog` and `EngineRuntimeCatalog`. The native host reads
//! installed manifests from the same application-support directory so existing
//! Flutter installations remain visible.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use rustui::core::MaterialIcon;

use crate::resource_settings::default_storage_root;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimePlatform {
    Windows,
    Android,
    Linux,
    Macos,
    Ios,
}

impl RuntimePlatform {
    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Android => "android",
            Self::Linux => "linux",
            Self::Macos => "macos",
            Self::Ios => "ios",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeComponentKind {
    Engine,
    Model,
    Shell,
}

impl RuntimeComponentKind {
    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Engine => "engine",
            Self::Model => "model",
            Self::Shell => "shell",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Engine => "引擎",
            Self::Model => "模型",
            Self::Shell => "打包壳",
        }
    }

    pub const fn icon(self) -> MaterialIcon {
        match self {
            Self::Engine => MaterialIcon::Memory,
            Self::Model => MaterialIcon::AutoAwesome,
            Self::Shell => MaterialIcon::Android,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeComponentSource {
    Project,
    Official,
    Custom,
}

impl RuntimeComponentSource {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Project => "项目改版（默认）",
            Self::Official => "官方仓库",
            Self::Custom => "自定义",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuntimeTarget {
    pub platform: RuntimePlatform,
    pub abi: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuntimeTrustedRelease {
    pub sha256: &'static str,
    pub purpose: &'static str,
    pub source_name: &'static str,
    pub license_name: &'static str,
    pub hardware_requirements: &'static str,
    pub version: &'static str,
    pub size_bytes: u64,
    pub max_installed_bytes: u64,
    pub file_name: &'static str,
    pub artifact_url: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuntimeComponentDescriptor {
    pub id: &'static str,
    pub display_name: &'static str,
    pub kind: RuntimeComponentKind,
    pub repository: &'static str,
    pub payload_class: &'static str,
    pub runner_api: &'static str,
    pub requires: &'static [&'static str],
    pub manifest_asset_name: &'static str,
    pub official_manifest_url: Option<&'static str>,
    pub default_downloadable: bool,
    pub tested_targets: &'static [RuntimeTarget],
    pub supported_platforms: &'static [RuntimePlatform],
    pub blocker: Option<&'static str>,
    pub trusted_release: Option<RuntimeTrustedRelease>,
}

impl RuntimeComponentDescriptor {
    pub fn supports_platform(&self, platform: RuntimePlatform) -> bool {
        self.supported_platforms.contains(&platform)
    }
}

pub fn client_target() -> (RuntimePlatform, &'static str) {
    if cfg!(target_os = "android") {
        let abi = if cfg!(target_arch = "aarch64") {
            "arm64-v8a"
        } else if cfg!(target_arch = "arm") {
            "armeabi-v7a"
        } else {
            "x86_64"
        };
        (RuntimePlatform::Android, abi)
    } else {
        WINDOWS_TARGET
    }
}

pub const WINDOWS_TARGET: (RuntimePlatform, &str) = (RuntimePlatform::Windows, "x64");

const ANDROID_ARM64: &[RuntimeTarget] = &[RuntimeTarget {
    platform: RuntimePlatform::Android,
    abi: "arm64-v8a",
}];
const WINDOWS_X64: &[RuntimeTarget] = &[RuntimeTarget {
    platform: RuntimePlatform::Windows,
    abi: "x64",
}];
const ANDROID_ONLY: &[RuntimePlatform] = &[RuntimePlatform::Android];
const ANDROID_WINDOWS: &[RuntimePlatform] = &[RuntimePlatform::Android, RuntimePlatform::Windows];
const WINDOWS_ONLY: &[RuntimePlatform] = &[RuntimePlatform::Windows];

const RIFE: RuntimeTrustedRelease = RuntimeTrustedRelease {
    sha256: "d8e4d772d26cd8006ef0ad0bc82eb191b53c68677d1ae2f42506d74cbbbea606",
    purpose: "使用 RIFE v4.6 对两帧图像生成真实的中间帧，用于 2 倍插帧。",
    source_name: "nihui/rife-ncnn-vulkan GitHub Release 20221029",
    license_name: "MIT License",
    hardware_requirements: "Windows x64；支持 Vulkan 的 Intel、AMD 或 NVIDIA GPU；需要可用的显卡驱动。套件为便携版，不需要 CUDA 或 Python。",
    version: "20221029",
    size_bytes: 431_540_241,
    max_installed_bytes: 512 * 1024 * 1024,
    file_name: "rife-ncnn-vulkan-20221029-windows.zip",
    artifact_url: "https://github.com/nihui/rife-ncnn-vulkan/releases/download/20221029/rife-ncnn-vulkan-20221029-windows.zip",
};

const REAL_ESRGAN: RuntimeTrustedRelease = RuntimeTrustedRelease {
    sha256: "abc02804e17982a3be33675e4d471e91ea374e65b70167abc09e31acb412802d",
    purpose: "使用 Real-ESRGAN animevideov3 官方 ncnn Vulkan 模型执行真实 2 倍图像超分。",
    source_name: "xinntao/Real-ESRGAN GitHub Release v0.2.5.0",
    license_name: "BSD 3-Clause License",
    hardware_requirements: "Windows x64；支持 Vulkan 的 GPU 与可用显卡驱动。便携套件已包含 ncnn runner 与模型，不需要 CUDA 或 Python。",
    version: "v0.2.5.0-20220424",
    size_bytes: 45_474_481,
    max_installed_bytes: 64 * 1024 * 1024,
    file_name: "realesrgan-ncnn-vulkan-20220424-windows.zip",
    artifact_url: "https://github.com/xinntao/Real-ESRGAN/releases/download/v0.2.5.0/realesrgan-ncnn-vulkan-20220424-windows.zip",
};

pub const RUNTIME_COMPONENTS: &[RuntimeComponentDescriptor] = &[
    RuntimeComponentDescriptor {
        id: "wine",
        display_name: "Wine (project optimized)",
        kind: RuntimeComponentKind::Engine,
        repository: "Gamelauncher-engine-wine",
        payload_class: "runner",
        runner_api: "wine-process-v1",
        requires: &[],
        manifest_asset_name: "runtime-component-manifest.json",
        official_manifest_url: None,
        default_downloadable: true,
        tested_targets: ANDROID_ARM64,
        supported_platforms: ANDROID_ONLY,
        blocker: None,
        trusted_release: None,
    },
    RuntimeComponentDescriptor {
        id: "gamenative-wine32",
        display_name: "GameNative / Box86 Wine32",
        kind: RuntimeComponentKind::Engine,
        repository: "Gamelauncher-engine-wine",
        payload_class: "runner",
        runner_api: "gamenative-box86-wine32-host-v1",
        requires: &[],
        manifest_asset_name: "gamenative-wine32-runtime-component-manifest.json",
        official_manifest_url: None,
        default_downloadable: false,
        tested_targets: &[],
        supported_platforms: ANDROID_ONLY,
        blocker: Some("GameNative Wine32 外置运行时尚未完成生产与发布审计"),
        trusted_release: None,
    },
    RuntimeComponentDescriptor {
        id: "krkr",
        display_name: "KRKR",
        kind: RuntimeComponentKind::Engine,
        repository: "Gamelauncher-engine-krkr",
        payload_class: "runner",
        runner_api: "krkr-process-v1",
        requires: &[],
        manifest_asset_name: "runtime-component-manifest.json",
        official_manifest_url: None,
        default_downloadable: true,
        tested_targets: &[],
        supported_platforms: ANDROID_WINDOWS,
        blocker: None,
        trusted_release: None,
    },
    RuntimeComponentDescriptor {
        id: "ons",
        display_name: "ONS",
        kind: RuntimeComponentKind::Engine,
        repository: "Gamelauncher-engine-onscripter",
        payload_class: "runner",
        runner_api: "ons-process-v1",
        requires: &[],
        manifest_asset_name: "runtime-component-manifest.json",
        official_manifest_url: None,
        default_downloadable: true,
        tested_targets: &[],
        supported_platforms: ANDROID_WINDOWS,
        blocker: None,
        trusted_release: None,
    },
    RuntimeComponentDescriptor {
        id: "easyrpg",
        display_name: "EasyRPG",
        kind: RuntimeComponentKind::Engine,
        repository: "Gamelauncher-engine-easyrpg",
        payload_class: "runner",
        runner_api: "easyrpg-process-v1",
        requires: &[],
        manifest_asset_name: "runtime-component-manifest.json",
        official_manifest_url: None,
        default_downloadable: true,
        tested_targets: &[],
        supported_platforms: WINDOWS_ONLY,
        blocker: None,
        trusted_release: None,
    },
    RuntimeComponentDescriptor {
        id: "rife",
        display_name: "RIFE ncnn Vulkan",
        kind: RuntimeComponentKind::Model,
        repository: "nihui/rife-ncnn-vulkan",
        payload_class: "suite",
        runner_api: "rife-ncnn-v4.6",
        requires: &[],
        manifest_asset_name: "runtime-component-manifest.json",
        official_manifest_url: None,
        default_downloadable: true,
        tested_targets: WINDOWS_X64,
        supported_platforms: WINDOWS_ONLY,
        blocker: None,
        trusted_release: Some(RIFE),
    },
    RuntimeComponentDescriptor {
        id: "realesrgan",
        display_name: "Real-ESRGAN ncnn Vulkan",
        kind: RuntimeComponentKind::Model,
        repository: "xinntao/Real-ESRGAN",
        payload_class: "suite",
        runner_api: "realesrgan-ncnn-v1",
        requires: &[],
        manifest_asset_name: "runtime-component-manifest.json",
        official_manifest_url: None,
        default_downloadable: true,
        tested_targets: WINDOWS_X64,
        supported_platforms: WINDOWS_ONLY,
        blocker: None,
        trusted_release: Some(REAL_ESRGAN),
    },
    RuntimeComponentDescriptor {
        id: "wine-android-shell",
        display_name: "Wine Android packaging shell",
        kind: RuntimeComponentKind::Shell,
        repository: "Gamelauncher-engine-wine",
        payload_class: "runner",
        runner_api: "wine-android-package-shell-v1",
        requires: &[],
        manifest_asset_name: "packaging-shell-manifest.json",
        official_manifest_url: None,
        default_downloadable: false,
        tested_targets: &[],
        supported_platforms: ANDROID_ONLY,
        blocker: None,
        trusted_release: None,
    },
    RuntimeComponentDescriptor {
        id: "krkr-android-shell",
        display_name: "KRKR Android packaging shell",
        kind: RuntimeComponentKind::Shell,
        repository: "Gamelauncher-engine-krkr",
        payload_class: "runner",
        runner_api: "krkr-android-package-shell-v1",
        requires: &[],
        manifest_asset_name: "packaging-shell-manifest.json",
        official_manifest_url: None,
        default_downloadable: false,
        tested_targets: &[],
        supported_platforms: ANDROID_ONLY,
        blocker: None,
        trusted_release: None,
    },
    RuntimeComponentDescriptor {
        id: "ons-android-shell",
        display_name: "ONS Android packaging shell",
        kind: RuntimeComponentKind::Shell,
        repository: "Gamelauncher-engine-onscripter",
        payload_class: "runner",
        runner_api: "ons-android-package-shell-v1",
        requires: &[],
        manifest_asset_name: "packaging-shell-manifest.json",
        official_manifest_url: None,
        default_downloadable: false,
        tested_targets: &[],
        supported_platforms: ANDROID_ONLY,
        blocker: None,
        trusted_release: None,
    },
    RuntimeComponentDescriptor {
        id: "easyrpg-android-shell",
        display_name: "EasyRPG Android packaging shell",
        kind: RuntimeComponentKind::Shell,
        repository: "Gamelauncher-engine-easyrpg",
        payload_class: "runner",
        runner_api: "easyrpg-android-package-shell-v1",
        requires: &[],
        manifest_asset_name: "packaging-shell-manifest.json",
        official_manifest_url: None,
        default_downloadable: false,
        tested_targets: &[],
        supported_platforms: ANDROID_ONLY,
        blocker: None,
        trusted_release: None,
    },
    RuntimeComponentDescriptor {
        id: "webview-android-shell",
        display_name: "Internal WebView Android packaging shell",
        kind: RuntimeComponentKind::Shell,
        repository: "Gamelauncher-engine-webview",
        payload_class: "runner",
        runner_api: "android-webview-package-shell-v1",
        requires: &[],
        manifest_asset_name: "packaging-shell-manifest.json",
        official_manifest_url: None,
        default_downloadable: false,
        tested_targets: &[],
        supported_platforms: ANDROID_ONLY,
        blocker: None,
        trusted_release: None,
    },
];

pub fn component(id: &str) -> Option<&'static RuntimeComponentDescriptor> {
    RUNTIME_COMPONENTS
        .iter()
        .find(|component| component.id == id)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeEngineId {
    Kr2,
    Artemis,
    Tyrano,
    Rpg,
    RpgRgss,
    Rmmz,
    Vn,
    WebOther,
    Ons,
    Renpy,
    Godot,
    Siglus,
    Windows,
}

impl RuntimeEngineId {
    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Kr2 => "kr2",
            Self::Artemis => "artemis",
            Self::Tyrano => "tyrano",
            Self::Rpg => "rpg",
            Self::RpgRgss => "rpgRgss",
            Self::Rmmz => "rmmz",
            Self::Vn => "vn",
            Self::WebOther => "webOther",
            Self::Ons => "ons",
            Self::Renpy => "renpy",
            Self::Godot => "godot",
            Self::Siglus => "siglus",
            Self::Windows => "windows",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Kr2 => "KR2",
            Self::Artemis => "Artemis",
            Self::Tyrano => "Tyrano",
            Self::Rpg => "RPG Maker 2000/2003",
            Self::RpgRgss => "RPG Maker XP/VX/VX Ace",
            Self::Rmmz => "RPG Maker MV/MZ",
            Self::Vn => "VN",
            Self::WebOther => "WebOther",
            Self::Ons => "ONS",
            Self::Renpy => "Ren'Py",
            Self::Godot => "Godot",
            Self::Siglus => "Siglus / SL",
            Self::Windows => "Wine",
        }
    }

    pub const fn icon(self) -> MaterialIcon {
        match self {
            Self::Kr2 => MaterialIcon::AutoStoriesOutlined,
            Self::Artemis => MaterialIcon::ViewQuiltOutlined,
            Self::Tyrano => MaterialIcon::AutoAwesomeMotionRounded,
            Self::Rpg => MaterialIcon::GridViewRounded,
            Self::RpgRgss => MaterialIcon::LayersOutlined,
            Self::Rmmz => MaterialIcon::ViewDayOutlined,
            Self::Vn => MaterialIcon::ArticleOutlined,
            Self::WebOther => MaterialIcon::LanguageRounded,
            Self::Ons => MaterialIcon::AppsRounded,
            Self::Renpy => MaterialIcon::AutoStoriesOutlined,
            Self::Godot => MaterialIcon::ExtensionOutlined,
            Self::Siglus => MaterialIcon::AutoAwesomeOutlined,
            Self::Windows => MaterialIcon::DevicesOutlined,
        }
    }

    /// Flutter uses per-engine accent colours in its visuals extension. The
    /// shared icon widget accepts theme roles, so the nearest semantic role is
    /// retained until custom-colour icon tokens are available.
    pub const fn accent(self) -> rustui::core::ColorRole {
        use rustui::core::ColorRole;
        match self {
            Self::Kr2 | Self::Rmmz => ColorRole::Tertiary,
            Self::Artemis | Self::Tyrano | Self::Siglus => ColorRole::Secondary,
            Self::Rpg => ColorRole::Primary,
            Self::RpgRgss | Self::WebOther | Self::Windows => ColorRole::Primary,
            Self::Vn | Self::Renpy => ColorRole::Error,
            Self::Ons => ColorRole::Error,
            Self::Godot => ColorRole::Primary,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuntimeEngineDescriptor {
    pub engine: RuntimeEngineId,
    pub runtime_component_id: Option<&'static str>,
    pub scope: &'static str,
    pub detection: &'static str,
    pub backend_description: &'static str,
    pub usage_flow: &'static str,
}

pub const RUNTIME_ENGINES: &[RuntimeEngineDescriptor] = &[
    RuntimeEngineDescriptor {
        engine: RuntimeEngineId::Kr2,
        runtime_component_id: Some("krkr"),
        scope: "KiriKiri2 / KiriKiri Z / KAG 视觉小说与 Galgame。",
        detection: "识别 XP3、startup.tjs、config.tjs 与常见 KRKR/KAG 启动器。",
        backend_description: "使用按需下载的 KRKR 原生运行组件。",
        usage_flow: "扫描 KRKR 游戏 → 准备 KRKR runtime → 原生启动或生成 KRKR 直装包。",
    },
    RuntimeEngineDescriptor {
        engine: RuntimeEngineId::Artemis,
        runtime_component_id: None,
        scope: "Artemis 脚本型视觉小说与其本地 Web 资源。",
        detection: "通过 Artemis 脚本、资源目录和启动页特征识别。",
        backend_description: "使用应用内 WebView / Artemis 兼容适配层，无需单独下载。",
        usage_flow: "扫描 Artemis 内容 → 应用内兼容层解析 → WebView 启动或打包。",
    },
    RuntimeEngineDescriptor {
        engine: RuntimeEngineId::Tyrano,
        runtime_component_id: None,
        scope: "TyranoScript / TyranoBuilder 导出的视觉小说。",
        detection: "识别 Tyrano 的 index.html、tyrano 与 data 目录等导出结构。",
        backend_description: "使用应用内 WebView 与 Tyrano 兼容适配层，无需单独下载。",
        usage_flow: "扫描 Tyrano 导出 → 选择入口页 → WebView 启动或生成 Web 直装包。",
    },
    RuntimeEngineDescriptor {
        engine: RuntimeEngineId::Rpg,
        runtime_component_id: Some("easyrpg"),
        scope: "RPG Maker 2000 / 2003 游戏。",
        detection: "识别 RPG_RT.ldb、LMT/LMU 等 RPG2000/2003 数据文件。",
        backend_description: "使用按需下载的 EasyRPG 原生运行组件。",
        usage_flow: "扫描 RPG2000/2003 → 准备 EasyRPG → 原生启动或生成 EasyRPG 直装包。",
    },
    RuntimeEngineDescriptor {
        engine: RuntimeEngineId::RpgRgss,
        runtime_component_id: Some("wine"),
        scope: "RPG Maker XP / VX / VX Ace，以及 mkxp-z 兼容发行包。",
        detection: "识别 .rgssad / .rgss2a / .rgss3a、Game.ini、Data 数据与 mkxp.json。",
        backend_description: "保留 RGSS 独立引擎身份；当前下载并复用 Wine 兼容运行组件。",
        usage_flow: "识别 RGSS 代际 → 准备 Wine runtime → 以对应 EXE 启动；XP/VX/VX Ace/mkxp-z 作为 Runtime Variant 保留。",
    },
    RuntimeEngineDescriptor {
        engine: RuntimeEngineId::Rmmz,
        runtime_component_id: None,
        scope: "RPG Maker MV / MZ 的 HTML5 / JavaScript 游戏。",
        detection: "识别 www、js、data 与 RPG Maker MV/MZ Web 导出结构。",
        backend_description: "使用应用内 WebView 运行时，无需单独下载。",
        usage_flow: "扫描 MV/MZ → 定位 HTML 入口 → WebView 启动或生成 Web 直装包。",
    },
    RuntimeEngineDescriptor {
        engine: RuntimeEngineId::Vn,
        runtime_component_id: None,
        scope: "可直接由浏览器运行的视觉小说 Web 导出。",
        detection: "识别常见 VN Web 框架、入口页与资源目录。",
        backend_description: "使用应用内视觉小说 WebView 兼容运行时，无需单独下载。",
        usage_flow: "扫描 VN Web → 选择入口 → 应用内 WebView 启动。",
    },
    RuntimeEngineDescriptor {
        engine: RuntimeEngineId::WebOther,
        runtime_component_id: None,
        scope: "不属于专用引擎分类的本地 HTML / JavaScript 游戏。",
        detection: "识别通用 index.html 与本地 Web 资源结构。",
        backend_description: "使用应用内通用 WebView 运行时，无需单独下载。",
        usage_flow: "扫描本地 Web → 选择入口页 → 通用 WebView 启动。",
    },
    RuntimeEngineDescriptor {
        engine: RuntimeEngineId::Ons,
        runtime_component_id: Some("ons"),
        scope: "NScripter / ONScripter 系视觉小说与 Galgame。",
        detection: "识别 0.txt、00.txt、nscript.dat、nscr_sec.dat 等脚本入口。",
        backend_description: "使用按需下载的 ONScripterYuri 原生运行组件。",
        usage_flow: "扫描 ONS 游戏 → 准备 ONS runtime → 原生启动或生成 ONS 直装包。",
    },
    RuntimeEngineDescriptor {
        engine: RuntimeEngineId::Renpy,
        runtime_component_id: Some("wine"),
        scope: "Ren'Py Windows 发行包；保留 Ren'Py 7.x / 8.x Runtime Variant。",
        detection: "识别 renpy/common、game 脚本目录、RenPy Windows 启动 EXE 与版本证据。",
        backend_description: "保留 Ren'Py 独立引擎身份；当前下载并复用 Wine 兼容运行组件。",
        usage_flow: "识别 Ren'Py 与 7/8 代际 → 准备 Wine runtime → 启动游戏 EXE；未来可替换为专用 Ren'Py backend。",
    },
    RuntimeEngineDescriptor {
        engine: RuntimeEngineId::Godot,
        runtime_component_id: Some("wine"),
        scope: "Godot Windows standalone 导出游戏。",
        detection: "识别 Godot EXE 与同名/伴随 .pck 资源包。",
        backend_description: "保留 Godot 独立引擎身份；当前下载并复用 Wine 兼容运行组件。",
        usage_flow: "扫描 Godot Windows 导出 → 准备 Wine runtime → 启动 Godot EXE。",
    },
    RuntimeEngineDescriptor {
        engine: RuntimeEngineId::Siglus,
        runtime_component_id: Some("wine"),
        scope: "VisualArt’s SiglusEngine（SL）视觉小说与 Galgame。",
        detection: "识别 SiglusEngine.exe / Siglus.exe、Gameexe.dat、Scene.pck 等标记。",
        backend_description: "保留 Siglus / SL 独立引擎身份；当前下载并复用 Wine 兼容运行组件。",
        usage_flow: "扫描 Siglus/SL → 准备 Wine runtime → 启动 SiglusEngine 可执行文件。",
    },
    RuntimeEngineDescriptor {
        engine: RuntimeEngineId::Windows,
        runtime_component_id: Some("wine"),
        scope: "未命中更具体引擎规则的 Windows EXE / BAT / CMD / COM 游戏。",
        detection: "使用 Windows 启动文件解析与候选评分；具体引擎优先于此通用回退。",
        backend_description: "使用按需下载的 Wine 兼容运行组件。",
        usage_flow: "选择/扫描 Windows 游戏 → 准备 Wine runtime → 按最佳可执行入口启动。",
    },
];

pub fn auxiliary_components() -> Vec<&'static RuntimeComponentDescriptor> {
    let mapped: Vec<&str> = RUNTIME_ENGINES
        .iter()
        .filter_map(|engine| engine.runtime_component_id)
        .collect();
    RUNTIME_COMPONENTS
        .iter()
        .filter(|component| {
            component.kind != RuntimeComponentKind::Engine || !mapped.contains(&component.id)
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LocalInstallState {
    #[default]
    NotInstalled,
    Unverified,
    Downloaded,
}

impl LocalInstallState {
    pub const fn label(self) -> &'static str {
        match self {
            Self::NotInstalled => "未安装",
            Self::Unverified => "安装记录不完整，需重新安装",
            Self::Downloaded => "已下载并导入，尚未通过载荷结构校验",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalInstallation {
    pub version: String,
    pub directory: PathBuf,
    pub file_count: usize,
    pub total_bytes: u64,
    pub state: LocalInstallState,
}

#[derive(Default)]
pub struct LocalInstallIndex {
    root: PathBuf,
    entries: Vec<(&'static str, Option<LocalInstallation>)>,
}

impl LocalInstallIndex {
    pub fn scan(root: PathBuf) -> Self {
        let entries = RUNTIME_COMPONENTS
            .iter()
            .map(|descriptor| {
                (
                    descriptor.id,
                    scan_installation(&root, descriptor, client_target()),
                )
            })
            .collect();
        Self { root, entries }
    }

    pub fn refresh(root: PathBuf) -> Self {
        Self::scan(root)
    }

    pub fn default_root() -> PathBuf {
        #[cfg(target_os = "android")]
        return crate::android_host::files_dir()
            .expect("Android app storage was initialized before opening the library");
        #[cfg(not(target_os = "android"))]
        default_storage_root()
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn get(&self, component_id: &str) -> Option<&LocalInstallation> {
        self.entries
            .iter()
            .find(|(id, _)| *id == component_id)
            .and_then(|(_, installation)| installation.as_ref())
    }
}

pub(crate) fn scan_installation(
    root: &Path,
    descriptor: &RuntimeComponentDescriptor,
    target: (RuntimePlatform, &str),
) -> Option<LocalInstallation> {
    let component_root = root
        .join("components")
        .join(descriptor.kind.wire_name())
        .join(descriptor.id);
    if !component_root.is_dir() {
        return None;
    }
    let mut manifests = Vec::new();
    collect_install_manifests(&component_root, &mut manifests, 0);
    manifests.sort_by(|left, right| {
        modified(right)
            .cmp(&modified(left))
            .then_with(|| right.cmp(left))
    });
    let manifest = manifests.into_iter().find(|path| {
        path.parent()
            .is_some_and(|dir| dir.ends_with(Path::new(target.0.wire_name()).join(target.1)))
    })?;
    let Some(parent) = manifest.parent() else {
        return None;
    };
    let data: serde_json::Value = serde_json::from_slice(&fs::read(&manifest).ok()?).ok()?;
    if data
        .get("schemaVersion")
        .and_then(serde_json::Value::as_u64)
        != Some(2)
        || data.get("id").and_then(serde_json::Value::as_str) != Some(descriptor.id)
        || data.get("kind").and_then(serde_json::Value::as_str) != Some(descriptor.kind.wire_name())
        || data.get("platform").and_then(serde_json::Value::as_str) != Some(target.0.wire_name())
        || data.get("abi").and_then(serde_json::Value::as_str) != Some(target.1)
    {
        return None;
    }
    let version = data
        .get("version")
        .and_then(serde_json::Value::as_str)?
        .trim();
    if version.is_empty() {
        return None;
    }
    let (file_count, total_bytes) = directory_payload_stats(parent, 0, 20_000);
    Some(LocalInstallation {
        version: version.to_owned(),
        directory: parent.to_path_buf(),
        file_count,
        total_bytes,
        state: if file_count == 0 {
            LocalInstallState::Unverified
        } else {
            LocalInstallState::Downloaded
        },
    })
}

fn collect_install_manifests(directory: &Path, output: &mut Vec<PathBuf>, depth: usize) {
    if depth > 8 {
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
        let path = entry.path();
        if file_type.is_dir() {
            collect_install_manifests(&path, output, depth + 1);
        } else if file_type.is_file() && entry.file_name() == "installed-manifest.json" {
            output.push(path);
        }
    }
}

fn directory_payload_stats(directory: &Path, depth: usize, remaining: usize) -> (usize, u64) {
    if depth > 16 || remaining == 0 {
        return (0, 0);
    }
    let Ok(entries) = fs::read_dir(directory) else {
        return (0, 0);
    };
    let mut count = 0;
    let mut bytes = 0;
    for entry in entries.flatten() {
        if count >= remaining {
            break;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            let (child_count, child_bytes) =
                directory_payload_stats(&path, depth + 1, remaining - count);
            count += child_count;
            bytes += child_bytes;
        } else if file_type.is_file() && entry.file_name() != "installed-manifest.json" {
            count += 1;
            bytes += entry.metadata().map(|metadata| metadata.len()).unwrap_or(0);
        }
    }
    (count, bytes)
}

fn modified(path: &Path) -> SystemTime {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .unwrap_or(UNIX_EPOCH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_matches_flutter_engine_and_auxiliary_counts() {
        assert_eq!(RUNTIME_ENGINES.len(), 13);
        assert_eq!(RUNTIME_COMPONENTS.len(), 12);
        assert_eq!(auxiliary_components().len(), 8);
        assert_eq!(
            component("krkr").map(|item| item.display_name),
            Some("KRKR")
        );
        assert_eq!(
            component("gamenative-wine32").and_then(|item| item.blocker),
            Some("GameNative Wine32 外置运行时尚未完成生产与发布审计")
        );
    }
}
