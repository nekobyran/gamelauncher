//! Pure backend contract for the direct-package editor.
//!
//! This module validates editor results, builds the `format = 1` request
//! manifest consumed by the real packaging scripts, and atomically writes the
//! request JSON. Writing a request never creates or claims a package artifact.

use std::collections::HashSet;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};

pub const PACKAGE_REQUEST_FORMAT: u32 = 1;
pub const PACKAGE_REQUEST_SOURCE: &str = "GameLaucher";
pub const BUILT_IN_VIRTUAL_CONTROL_PROFILE_CODEC: &str = "gamelaucher.virtual-controls.v1";
pub const DEFAULT_PACKAGE_REQUEST_DIR_NAME: &str = "apk-package-requests";
pub const ANDROID_COMPILE_SDK: i32 = 36;
pub const ANDROID_DEFAULT_MIN_SDK: i32 = 24;
pub const ANDROID_DEFAULT_TARGET_SDK: i32 = 36;
pub const ANDROID_PACKAGE_FORMAT: &str = "apk";
pub const ANDROID_SIGNING_MODE: &str = "on-device-or-debug-certificate";

const PACKAGE_APK_SCRIPT: &str = "command/Invoke-EngineApkPackager.ps1";
const PACKAGE_WINDOWS_EXE_SCRIPT: &str = "command/Invoke-CrossPlatformGamePackager.ps1";
const PACKAGE_APK_ACTION: &str = "PackageGameLaucherApk";
const PACKAGE_WINDOWS_EXE_ACTION: &str = "PackageWindowsExe";
const PACKAGE_SIZE_TRIM_REASON: &str =
    "slim-selected-engine-selected-abis-large-models-driver-blobs-generated-cache-excluded";
const PACKAGE_SIZE_EVIDENCE_SOURCE: &str =
    "filesystem-enumeration-selected-game-engine-assets-android-jniLibs";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageEditorError {
    pub code: String,
    pub message: String,
}

impl PackageEditorError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    fn invalid(code: &str, message: impl Into<String>) -> Self {
        Self::new(code, message)
    }
}

impl fmt::Display for PackageEditorError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for PackageEditorError {}

pub type PackageEditorResult<T> = std::result::Result<T, PackageEditorError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuntimePlatform {
    Android,
    Windows,
    Linux,
    Macos,
    Ios,
    Any,
}

impl RuntimePlatform {
    pub const DIRECT_TARGETS: [Self; 5] = [
        Self::Android,
        Self::Windows,
        Self::Linux,
        Self::Macos,
        Self::Ios,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Android => "android",
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Macos => "macos",
            Self::Ios => "ios",
            Self::Any => "any",
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::Android => "Android",
            Self::Windows => "Windows",
            Self::Linux => "Linux",
            Self::Macos => "macOS",
            Self::Ios => "iOS",
            Self::Any => "Any",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AndroidAbi {
    #[serde(rename = "arm64-v8a")]
    Arm64V8a,
    #[serde(rename = "armeabi-v7a")]
    ArmeabiV7a,
    #[serde(rename = "x86_64")]
    X86_64,
}

impl AndroidAbi {
    pub const ALL: [Self; 3] = [Self::Arm64V8a, Self::ArmeabiV7a, Self::X86_64];

    pub fn native_abi(self) -> &'static str {
        match self {
            Self::Arm64V8a => "arm64-v8a",
            Self::ArmeabiV7a => "armeabi-v7a",
            Self::X86_64 => "x86_64",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Arm64V8a => "ARMv8 64-bit",
            Self::ArmeabiV7a => "ARMv7",
            Self::X86_64 => "x86_64",
        }
    }

    pub fn family(self) -> &'static str {
        match self {
            Self::Arm64V8a => "armv8",
            Self::ArmeabiV7a => "armv7",
            Self::X86_64 => "x86",
        }
    }

    pub fn bitness(self) -> u8 {
        match self {
            Self::Arm64V8a | Self::X86_64 => 64,
            Self::ArmeabiV7a => 32,
        }
    }

    pub fn parse_user_value(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "arm64-v8a" | "arm64" | "armv8" | "aarch64" | "android-arm64" => Some(Self::Arm64V8a),
            "armeabi-v7a" | "arm" | "armv7" | "android-arm" => Some(Self::ArmeabiV7a),
            "x86_64" | "x64" | "amd64" | "android-x64" => Some(Self::X86_64),
            _ => None,
        }
    }

    pub fn windows_runtime_min_sdk(self) -> Option<i32> {
        match self {
            Self::Arm64V8a => Some(29),
            Self::ArmeabiV7a => Some(31),
            Self::X86_64 => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GameEngineType {
    #[serde(rename = "kr2")]
    Kr2,
    #[serde(rename = "artemis")]
    Artemis,
    #[serde(rename = "tyrano")]
    Tyrano,
    #[serde(rename = "rpg")]
    Rpg,
    #[serde(rename = "rpgRgss")]
    RpgRgss,
    #[serde(rename = "rmmz")]
    Rmmz,
    #[serde(rename = "vn")]
    Vn,
    #[serde(rename = "webOther")]
    WebOther,
    #[serde(rename = "ons")]
    Ons,
    #[serde(rename = "renpy")]
    Renpy,
    #[serde(rename = "godot")]
    Godot,
    #[serde(rename = "siglus")]
    Siglus,
    #[serde(rename = "windows")]
    Windows,
}

impl GameEngineType {
    pub const ALL: [Self; 13] = [
        Self::Kr2,
        Self::Artemis,
        Self::Tyrano,
        Self::Rpg,
        Self::RpgRgss,
        Self::Rmmz,
        Self::Vn,
        Self::WebOther,
        Self::Ons,
        Self::Renpy,
        Self::Godot,
        Self::Siglus,
        Self::Windows,
    ];

    pub fn id(self) -> &'static str {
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

    pub fn label(self) -> &'static str {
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

    pub fn runtime_label(self) -> &'static str {
        match self {
            Self::Kr2 => "Downloaded KRKR runtime",
            Self::Artemis => "Artemis script adapter",
            Self::Tyrano => "Tyrano-style Web runtime",
            Self::Rpg => "Downloaded EasyRPG runtime",
            Self::RpgRgss => "Downloaded Wine compatibility runtime",
            Self::Rmmz => "RPG Maker MV/MZ Web runtime",
            Self::Vn => "Visual Novel Web runtime",
            Self::WebOther => "Generic local Web runtime",
            Self::Ons => "Downloaded ONScripterYuri runtime",
            Self::Renpy => "Downloaded Wine compatibility runtime",
            Self::Godot => "Downloaded Wine compatibility runtime",
            Self::Siglus => "Downloaded Wine compatibility runtime",
            Self::Windows => "Downloaded Wine compatibility runtime",
        }
    }

    pub fn from_id(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|engine| engine.id() == value.trim())
    }

    pub fn uses_wine_compatibility_runtime(self) -> bool {
        matches!(
            self,
            Self::RpgRgss | Self::Renpy | Self::Godot | Self::Siglus | Self::Windows
        )
    }

    fn uses_android_web_runtime(self) -> bool {
        matches!(
            self,
            Self::Artemis | Self::Tyrano | Self::Rmmz | Self::Vn | Self::WebOther
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GameRuntimeVariant {
    #[serde(rename = "renpy-7")]
    Renpy7,
    #[serde(rename = "renpy-8")]
    Renpy8,
    #[serde(rename = "rgss-xp")]
    RgssXp,
    #[serde(rename = "rgss-vx")]
    RgssVx,
    #[serde(rename = "rgss-vx-ace")]
    RgssVxAce,
    #[serde(rename = "mkxp-z")]
    MkxpZ,
}

impl GameRuntimeVariant {
    pub fn id(self) -> &'static str {
        match self {
            Self::Renpy7 => "renpy-7",
            Self::Renpy8 => "renpy-8",
            Self::RgssXp => "rgss-xp",
            Self::RgssVx => "rgss-vx",
            Self::RgssVxAce => "rgss-vx-ace",
            Self::MkxpZ => "mkxp-z",
        }
    }

    pub fn engine(self) -> GameEngineType {
        match self {
            Self::Renpy7 | Self::Renpy8 => GameEngineType::Renpy,
            Self::RgssXp | Self::RgssVx | Self::RgssVxAce | Self::MkxpZ => GameEngineType::RpgRgss,
        }
    }

    pub fn from_id(value: &str) -> Option<Self> {
        match value.trim() {
            "renpy-7" => Some(Self::Renpy7),
            "renpy-8" => Some(Self::Renpy8),
            "rgss-xp" => Some(Self::RgssXp),
            "rgss-vx" => Some(Self::RgssVx),
            "rgss-vx-ace" => Some(Self::RgssVxAce),
            "mkxp-z" => Some(Self::MkxpZ),
            _ => None,
        }
    }

    pub fn supports_engine(self, engine: GameEngineType) -> bool {
        self.engine() == engine
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PackageHost {
    Windows,
    Android,
    Linux,
    Macos,
    Ios,
    Unsupported,
}

impl PackageHost {
    pub fn current() -> Self {
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(target_os = "android")]
        {
            Self::Android
        }
        #[cfg(target_os = "linux")]
        {
            Self::Linux
        }
        #[cfg(target_os = "macos")]
        {
            Self::Macos
        }
        #[cfg(target_os = "ios")]
        {
            Self::Ios
        }
        #[cfg(not(any(
            target_os = "windows",
            target_os = "android",
            target_os = "linux",
            target_os = "macos",
            target_os = "ios"
        )))]
        {
            Self::Unsupported
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::Android => "Android",
            Self::Linux => "Linux",
            Self::Macos => "macOS",
            Self::Ios => "iOS",
            Self::Unsupported => "unknown host",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectPackageTargetPlan {
    pub platform: RuntimePlatform,
    pub artifact_label: String,
    pub allowed: bool,
    pub action_label: String,
    pub reason: String,
}

impl DirectPackageTargetPlan {
    pub fn target_platform(&self) -> &'static str {
        self.platform.display_label()
    }

    pub fn ui_line(&self) -> String {
        let status = if self.allowed {
            "可生成"
        } else {
            "fail-fast"
        };
        format!(
            "{} {}: {} · {} · {}",
            self.target_platform(),
            self.artifact_label,
            status,
            self.action_label,
            self.reason
        )
    }

    pub fn to_contract_json(&self) -> Value {
        json!({
            "targetPlatform": self.target_platform(),
            "artifactLabel": self.artifact_label,
            "allowed": self.allowed,
            "actionLabel": self.action_label,
            "reason": self.reason,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageBuilderSelection {
    pub script: &'static str,
    pub action: &'static str,
}

pub fn builder_selection_for(
    platform: RuntimePlatform,
) -> PackageEditorResult<PackageBuilderSelection> {
    match platform {
        RuntimePlatform::Windows => Ok(PackageBuilderSelection {
            script: PACKAGE_WINDOWS_EXE_SCRIPT,
            action: PACKAGE_WINDOWS_EXE_ACTION,
        }),
        RuntimePlatform::Android => Ok(PackageBuilderSelection {
            script: PACKAGE_APK_SCRIPT,
            action: PACKAGE_APK_ACTION,
        }),
        _ => Err(PackageEditorError::invalid(
            "unsupported_target",
            format!(
                "{} 没有可用的直装打包脚本，不能生成请求或占位产物",
                platform.display_label()
            ),
        )),
    }
}

pub fn target_plans_for_host(host: PackageHost) -> Vec<DirectPackageTargetPlan> {
    let is_windows = host == PackageHost::Windows;
    let is_android = host == PackageHost::Android;
    let is_linux = host == PackageHost::Linux;
    let is_macos = host == PackageHost::Macos;
    let host_label = host.label();
    vec![
        DirectPackageTargetPlan {
            platform: RuntimePlatform::Android,
            artifact_label: "APK".into(),
            allowed: is_windows || is_android,
            action_label: "PackageAndroidApk / on-device direct APK".into(),
            reason: if is_windows {
                "Windows host 可构建 Android 直装 APK".into()
            } else if is_android {
                "Android 本端可生成直装 APK".into()
            } else {
                format!("wrong-host: {host_label} 不能伪造 Android APK")
            },
        },
        DirectPackageTargetPlan {
            platform: RuntimePlatform::Windows,
            artifact_label: "EXE".into(),
            allowed: is_windows,
            action_label: "PackageWindowsExe".into(),
            reason: if is_windows {
                "Windows 本端可生成 EXE".into()
            } else {
                "wrong-host: Windows EXE 需要 Windows 主机".into()
            },
        },
        DirectPackageTargetPlan {
            platform: RuntimePlatform::Linux,
            artifact_label: "bundle".into(),
            allowed: is_linux,
            action_label: "PackageLinuxBundle".into(),
            reason: if is_linux {
                "Linux 本端可生成 bundle".into()
            } else {
                "wrong-host: Linux bundle 需要 Linux 主机或 Linux CI".into()
            },
        },
        DirectPackageTargetPlan {
            platform: RuntimePlatform::Macos,
            artifact_label: "app".into(),
            allowed: is_macos,
            action_label: "PackageMacOSApp".into(),
            reason: if is_macos {
                "macOS 本端可生成 app".into()
            } else {
                "wrong-host: macOS app 需要 macOS + Xcode".into()
            },
        },
        DirectPackageTargetPlan {
            platform: RuntimePlatform::Ios,
            artifact_label: "app/IPA".into(),
            allowed: is_macos,
            action_label: "PackageIOSApp".into(),
            reason: if is_macos {
                "macOS + Xcode/signing 可生成 iOS app/IPA".into()
            } else {
                "wrong-host: iOS app/IPA 需要 macOS + Xcode/signing".into()
            },
        },
    ]
}

pub fn windows_target_plans() -> Vec<DirectPackageTargetPlan> {
    target_plans_for_host(PackageHost::Windows)
}

pub fn resolve_target_plan(
    platform: RuntimePlatform,
    host: PackageHost,
) -> PackageEditorResult<DirectPackageTargetPlan> {
    let plan = target_plans_for_host(host)
        .into_iter()
        .find(|plan| plan.platform == platform)
        .ok_or_else(|| {
            PackageEditorError::invalid(
                "unsupported_target",
                format!("不支持的目标平台：{}", platform.display_label()),
            )
        })?;
    if !plan.allowed {
        return Err(PackageEditorError::invalid(
            "wrong_host",
            plan.reason.clone(),
        ));
    }
    builder_selection_for(platform)?;
    Ok(plan)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AndroidPackageCustomization {
    #[serde(default)]
    pub version_name: Option<String>,
    #[serde(default)]
    pub version_code: Option<i64>,
    #[serde(default)]
    pub min_sdk: Option<i32>,
    #[serde(default)]
    pub target_sdk: Option<i32>,
}

impl AndroidPackageCustomization {
    pub fn has_overrides(&self) -> bool {
        self.version_name
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty())
            || self.version_code.is_some()
            || self.min_sdk.is_some()
            || self.target_sdk.is_some()
    }

    pub fn resolve_with_min_sdk_floor(
        &self,
        runtime_min_sdk_floor: Option<i32>,
    ) -> PackageEditorResult<ResolvedAndroidPackageCustomization> {
        let default_min_sdk = runtime_min_sdk_floor.unwrap_or(ANDROID_DEFAULT_MIN_SDK);
        let version_name = self
            .version_name
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("1.0.0")
            .to_owned();
        validate_android_version_name(&version_name)?;
        let version_code = self.version_code.unwrap_or(1);
        validate_android_version_code(version_code)?;
        let min_sdk = self.min_sdk.unwrap_or(default_min_sdk);
        validate_android_min_sdk(min_sdk)?;
        let target_sdk = self.target_sdk.unwrap_or(ANDROID_DEFAULT_TARGET_SDK);
        validate_android_target_sdk(target_sdk)?;
        if target_sdk < min_sdk {
            return Err(PackageEditorError::invalid(
                "target_sdk_below_min_sdk",
                "targetSdk 不能低于 minSdk",
            ));
        }
        Ok(ResolvedAndroidPackageCustomization {
            version_name,
            version_code,
            min_sdk,
            target_sdk,
            metadata_source: if self.has_overrides() {
                "package-editor"
            } else {
                "project-defaults"
            }
            .into(),
        })
    }

    pub fn resolve(&self) -> PackageEditorResult<ResolvedAndroidPackageCustomization> {
        self.resolve_with_min_sdk_floor(None)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedAndroidPackageCustomization {
    pub version_name: String,
    pub version_code: i64,
    pub min_sdk: i32,
    pub target_sdk: i32,
    pub metadata_source: String,
}

impl ResolvedAndroidPackageCustomization {
    pub fn package_format(&self) -> &'static str {
        ANDROID_PACKAGE_FORMAT
    }

    pub fn compile_sdk(&self) -> i32 {
        ANDROID_COMPILE_SDK
    }

    pub fn signing_mode(&self) -> &'static str {
        ANDROID_SIGNING_MODE
    }

    pub fn to_manifest_json(&self) -> Map<String, Value> {
        let mut map = Map::new();
        map.insert(
            "androidPackageParametersSource".into(),
            json!(self.metadata_source),
        );
        map.insert("packageVersionName".into(), json!(self.version_name));
        map.insert("packageVersionCode".into(), json!(self.version_code));
        map.insert("packageMinSdk".into(), json!(self.min_sdk));
        map.insert("packageTargetSdk".into(), json!(self.target_sdk));
        map.insert("packageCompileSdk".into(), json!(ANDROID_COMPILE_SDK));
        map.insert("packageOutputFormat".into(), json!(ANDROID_PACKAGE_FORMAT));
        map.insert("packageSigningMode".into(), json!(ANDROID_SIGNING_MODE));
        map.insert("packageCompileSdkEditable".into(), json!(false));
        map.insert("packageOutputFormatEditable".into(), json!(false));
        map.insert("packageSigningModeEditable".into(), json!(false));
        map
    }

    pub fn to_script_arguments(&self) -> Vec<String> {
        vec![
            "-PackageVersionName".into(),
            self.version_name.clone(),
            "-PackageVersionCode".into(),
            self.version_code.to_string(),
            "-PackageMinSdk".into(),
            self.min_sdk.to_string(),
            "-PackageTargetSdk".into(),
            self.target_sdk.to_string(),
        ]
    }
}

pub fn validate_android_version_name(value: &str) -> PackageEditorResult<()> {
    if value.trim().is_empty() || value.chars().count() > 64 || value.contains(['\r', '\n', '\0']) {
        return Err(PackageEditorError::invalid(
            "invalid_android_version_name",
            "版本名称需为 1–64 个字符且不能换行",
        ));
    }
    Ok(())
}

pub fn validate_android_version_code(value: i64) -> PackageEditorResult<()> {
    if !(1..=2_100_000_000).contains(&value) {
        return Err(PackageEditorError::invalid(
            "invalid_android_version_code",
            "versionCode 需在 1–2100000000 之间",
        ));
    }
    Ok(())
}

pub fn validate_android_min_sdk(value: i32) -> PackageEditorResult<()> {
    if !(ANDROID_DEFAULT_MIN_SDK..=ANDROID_COMPILE_SDK).contains(&value) {
        return Err(PackageEditorError::invalid(
            "invalid_android_min_sdk",
            "minSdk 需在 24–36 之间",
        ));
    }
    Ok(())
}

pub fn validate_android_target_sdk(value: i32) -> PackageEditorResult<()> {
    if !(ANDROID_DEFAULT_MIN_SDK..=ANDROID_COMPILE_SDK).contains(&value) {
        return Err(PackageEditorError::invalid(
            "invalid_android_target_sdk",
            "targetSdk 需在 24–36 之间",
        ));
    }
    Ok(())
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DirectPackageCustomization {
    #[serde(default)]
    pub application_id: Option<String>,
    #[serde(default)]
    pub game_title: Option<String>,
    #[serde(default)]
    pub icon_path: Option<String>,
    #[serde(default)]
    pub virtual_control_profile: Option<Value>,
    #[serde(default)]
    pub android_package: AndroidPackageCustomization,
}

impl DirectPackageCustomization {
    pub fn has_overrides(&self) -> bool {
        self.application_id
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty())
            || self
                .game_title
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty())
            || self
                .icon_path
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty())
            || self.virtual_control_profile.is_some()
            || self.android_package.has_overrides()
    }

    pub fn resolve(
        &self,
        game_path: &Path,
        engine: GameEngineType,
        runtime_min_sdk_floor: Option<i32>,
        launcher_owned_windows: bool,
    ) -> PackageEditorResult<ResolvedDirectPackageCustomization> {
        let inferred_title = title_from_game_path(game_path);
        let resolved_title = self
            .game_title
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .unwrap_or(inferred_title);
        validate_game_title(&resolved_title)?;

        let resolved_application_id = self
            .application_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| default_application_id(&resolved_title, engine));
        validate_application_id(
            &resolved_application_id,
            engine.uses_wine_compatibility_runtime(),
        )?;

        let resolved_icon_path = match self
            .icon_path
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            Some(path) => Some(validate_icon_path(path)?),
            None => None,
        };

        let resolved_profile = match self.virtual_control_profile.as_ref() {
            Some(profile) => Some(normalize_virtual_control_profile(
                profile,
                launcher_owned_windows,
            )?),
            None => None,
        };
        let android_package = self
            .android_package
            .resolve_with_min_sdk_floor(runtime_min_sdk_floor)?;

        Ok(ResolvedDirectPackageCustomization {
            application_id: resolved_application_id,
            game_title: resolved_title,
            icon_path: resolved_icon_path,
            virtual_control_profile: resolved_profile,
            android_package,
            metadata_source: if self.has_overrides() {
                "package-editor"
            } else {
                "inferred"
            }
            .into(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedDirectPackageCustomization {
    pub application_id: String,
    pub game_title: String,
    pub icon_path: Option<String>,
    pub virtual_control_profile: Option<Value>,
    pub android_package: ResolvedAndroidPackageCustomization,
    pub metadata_source: String,
}

impl ResolvedDirectPackageCustomization {
    pub fn icon_mode(&self) -> &'static str {
        if self.icon_path.is_some() {
            "custom"
        } else {
            "selected-exe-or-default"
        }
    }

    pub fn to_manifest_map(&self) -> Map<String, Value> {
        let mut map = Map::new();
        map.insert("packageMetadataSource".into(), json!(self.metadata_source));
        map.insert("packageApplicationId".into(), json!(self.application_id));
        map.insert("packageGameTitle".into(), json!(self.game_title));
        map.insert("packageIconMode".into(), json!(self.icon_mode()));
        map.insert("packageIconSourcePath".into(), json!(self.icon_path));
        map.extend(self.android_package.to_manifest_json());
        let profile = self.virtual_control_profile.as_ref();
        map.insert(
            "builtInVirtualControlProfileEnabled".into(),
            json!(profile.is_some()),
        );
        map.insert(
            "builtInVirtualControlProfileCodec".into(),
            if profile.is_some() {
                json!(BUILT_IN_VIRTUAL_CONTROL_PROFILE_CODEC)
            } else {
                Value::Null
            },
        );
        map.insert(
            "builtInVirtualControlProfile".into(),
            profile.cloned().unwrap_or(Value::Null),
        );
        map
    }

    pub fn to_script_arguments(&self, include_android_package_parameters: bool) -> Vec<String> {
        let mut args = vec![
            "-PackageApplicationId".into(),
            self.application_id.clone(),
            "-PackageGameTitle".into(),
            self.game_title.clone(),
        ];
        if let Some(icon) = &self.icon_path {
            args.push("-PackageIconPath".into());
            args.push(icon.clone());
        }
        if let Some(profile) = &self.virtual_control_profile {
            args.push("-PackageVirtualControlProfileJson".into());
            args.push(serde_json::to_string(profile).unwrap_or_else(|_| "{}".into()));
        }
        if include_android_package_parameters {
            args.extend(self.android_package.to_script_arguments());
        }
        args
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PackageGameSourceSelection {
    pub source_path: String,
    pub package_path: String,
    pub engine: GameEngineType,
    #[serde(default)]
    pub runtime_variant: Option<GameRuntimeVariant>,
    #[serde(default)]
    pub suggested_title: String,
}

impl PackageGameSourceSelection {
    pub fn validate(&self) -> PackageEditorResult<ResolvedPackageSource> {
        validate_runtime_variant(self.engine, self.runtime_variant)?;
        resolve_package_source(&self.source_path, &self.package_path)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PackageGameEditorResult {
    pub source_path: String,
    pub package_path: String,
    pub engine: GameEngineType,
    #[serde(default)]
    pub runtime_variant: Option<GameRuntimeVariant>,
    #[serde(default)]
    pub start_file: Option<String>,
    pub target_platform: RuntimePlatform,
    pub selected_android_abis: Vec<AndroidAbi>,
    #[serde(default)]
    pub customization: DirectPackageCustomization,
    #[serde(default = "empty_object")]
    pub runtime_settings: Value,
}

fn empty_object() -> Value {
    Value::Object(Map::new())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedPackageSource {
    pub selected_game_path: String,
    pub selected_game_source_path: String,
    pub selected_game_source_kind: String,
    pub selected_game_staging_path: String,
}

impl ResolvedPackageSource {
    pub fn to_manifest_map(&self) -> Map<String, Value> {
        let mut map = Map::new();
        map.insert("selectedGamePath".into(), json!(self.selected_game_path));
        map.insert(
            "selectedGameSourcePath".into(),
            json!(self.selected_game_source_path),
        );
        map.insert(
            "selectedGameSourceKind".into(),
            json!(self.selected_game_source_kind),
        );
        map.insert(
            "selectedGameStagingPath".into(),
            json!(self.selected_game_staging_path),
        );
        map
    }
}

pub fn resolve_package_source(
    source_path: &str,
    package_path: &str,
) -> PackageEditorResult<ResolvedPackageSource> {
    let source_raw = source_path.trim();
    if source_raw.is_empty() {
        return Err(PackageEditorError::invalid(
            "missing_source",
            "必须选择游戏来源",
        ));
    }
    let package_raw = package_path.trim();
    if package_raw.is_empty() {
        return Err(PackageEditorError::invalid(
            "missing_package_root",
            "必须提供已解压或已暂存的真实游戏目录",
        ));
    }
    let source = absolute_clean(Path::new(source_raw))?;
    let package = absolute_clean(Path::new(package_raw))?;
    let source_meta = fs::symlink_metadata(&source).map_err(|error| {
        PackageEditorError::invalid(
            "source_not_found",
            format!("游戏来源不存在或不可读取：{}（{error}）", source.display()),
        )
    })?;
    if !(source_meta.is_file() || source_meta.is_dir()) {
        return Err(PackageEditorError::invalid(
            "invalid_source",
            format!("所选来源不是普通文件或目录：{}", source.display()),
        ));
    }
    let package_meta = fs::symlink_metadata(&package).map_err(|error| {
        PackageEditorError::invalid(
            "missing_package_root",
            format!("打包载荷目录不存在：{}（{error}）", package.display()),
        )
    })?;
    if !package_meta.is_dir() {
        return Err(PackageEditorError::invalid(
            "invalid_package_root",
            format!("打包载荷必须是真实目录：{}", package.display()),
        ));
    }
    if is_zip_archive(&package) {
        return Err(PackageEditorError::invalid(
            "archive_requires_extracted_directory",
            "打包载荷不能是 ZIP 归档，必须先经用户确认解压为真实目录",
        ));
    }
    let source_kind = if is_zip_archive(&source) {
        if source_meta.is_dir() {
            return Err(PackageEditorError::invalid(
                "invalid_source",
                "ZIP 来源必须是压缩文件，不能是名称以 .zip 结尾的目录",
            ));
        }
        if paths_equal(&source, &package) {
            return Err(PackageEditorError::invalid(
                "archive_requires_extracted_directory",
                "ZIP 来源必须保留原压缩包作为证据，打包载荷必须指向解压后的真实目录",
            ));
        }
        "zip-archive"
    } else if source_meta.is_dir() {
        "directory"
    } else {
        "file"
    };
    let package_string = path_to_string(&package);
    let source_string = path_to_string(&source);
    Ok(ResolvedPackageSource {
        selected_game_path: package_string.clone(),
        selected_game_source_path: source_string,
        selected_game_source_kind: source_kind.into(),
        selected_game_staging_path: package_string,
    })
}

pub fn normalize_start_file(value: Option<&str>) -> PackageEditorResult<String> {
    let raw = value.unwrap_or("").trim();
    if raw.is_empty() {
        return Err(PackageEditorError::invalid(
            "missing_start_file",
            "必须明确选择并确认游戏启动入口",
        ));
    }
    if raw.contains('\0') {
        return Err(PackageEditorError::invalid(
            "invalid_start_file",
            "启动入口不能包含 NUL 字符",
        ));
    }
    let normalized = raw.replace('\\', "/");
    let normalized = normalized.trim();
    if normalized.starts_with('/')
        || normalized.starts_with("//")
        || has_windows_drive_prefix(normalized)
    {
        return Err(PackageEditorError::invalid(
            "invalid_start_file",
            format!("启动入口必须是载荷目录内的相对路径：{raw}"),
        ));
    }
    let mut parts = Vec::new();
    for part in normalized.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return Err(PackageEditorError::invalid(
                "invalid_start_file",
                format!("启动入口不能跳出载荷目录：{raw}"),
            ));
        }
        parts.push(part);
    }
    if parts.is_empty() {
        return Err(PackageEditorError::invalid(
            "missing_start_file",
            "启动入口不能为空",
        ));
    }
    Ok(parts.join("/"))
}

fn has_windows_drive_prefix(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/'
}

pub fn sanitize_file_name_component(value: &str) -> String {
    let mut safe = String::new();
    let mut in_replacement = false;
    for character in value.chars() {
        if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-') {
            safe.push(character);
            in_replacement = false;
        } else if !in_replacement {
            safe.push('-');
            in_replacement = true;
        }
    }
    let trimmed = safe.trim_matches('-');
    if trimmed.is_empty() {
        "game".into()
    } else {
        trimmed.into()
    }
}

pub fn default_request_output_root(documents_dir: &Path) -> PathBuf {
    documents_dir.join(DEFAULT_PACKAGE_REQUEST_DIR_NAME)
}

pub fn title_from_game_path(game_path: &Path) -> String {
    let metadata = fs::metadata(game_path).ok();
    if metadata.as_ref().is_some_and(|value| value.is_dir()) {
        game_path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("game")
            .to_owned()
    } else {
        game_path
            .file_stem()
            .and_then(|value| value.to_str())
            .unwrap_or("game")
            .to_owned()
    }
}

pub fn validate_game_title(value: &str) -> PackageEditorResult<()> {
    if value.trim().is_empty() || value.chars().count() > 80 || value.contains(['\r', '\n', '\0']) {
        return Err(PackageEditorError::invalid(
            "invalid_game_title",
            "游戏名称需为 1–80 个字符且不能换行",
        ));
    }
    Ok(())
}

pub fn validate_application_id(
    value: &str,
    launcher_owned_windows: bool,
) -> PackageEditorResult<()> {
    if value == "org.github.gamelauncher.app" {
        return Err(PackageEditorError::invalid(
            "reserved_application_id",
            "打包应用包名不能与启动器包名相同",
        ));
    }
    let valid_shape = value.len() < 128
        && value.split('.').count() >= 2
        && value.split('.').all(|segment| {
            let mut chars = segment.chars();
            chars
                .next()
                .is_some_and(|first| first.is_ascii_alphabetic())
                && chars.all(|character| character.is_ascii_alphanumeric() || character == '_')
        });
    if !valid_shape {
        return Err(PackageEditorError::invalid(
            "invalid_application_id",
            "包名需含至少两段、每段以字母开头，且必须短于 128 个 ASCII 字符",
        ));
    }
    if launcher_owned_windows && value.len() > 60 {
        return Err(PackageEditorError::invalid(
            "application_id_too_long_for_wine",
            format!(
                "android_packaging_application_id_socket_path_too_long：Windows 游戏直装包名不能超过 60 个 UTF-8 字节，当前为 {} 字节",
                value.len()
            ),
        ));
    }
    Ok(())
}

pub fn default_application_id(game_title: &str, engine: GameEngineType) -> String {
    let normalized_title = game_title.trim().to_lowercase();
    let mut id_part = String::new();
    let mut separator = false;
    for character in normalized_title.chars() {
        if character.is_ascii_lowercase() || character.is_ascii_digit() {
            id_part.push(character);
            separator = false;
        } else if !separator && !id_part.is_empty() {
            id_part.push('.');
            separator = true;
        }
    }
    let trimmed = id_part.trim_matches('.');
    let readable = if trimmed.is_empty() {
        "game".to_owned()
    } else {
        trimmed
            .split('.')
            .filter(|segment| !segment.is_empty())
            .map(|segment| {
                if segment.starts_with(|character: char| character.is_ascii_lowercase()) {
                    segment.to_owned()
                } else {
                    format!("g{segment}")
                }
            })
            .collect::<Vec<_>>()
            .join(".")
    };
    if !engine.uses_wine_compatibility_runtime() {
        return format!(
            "org.github.gamelauncher.packed.{}.{}",
            engine.id(),
            readable
        );
    }

    let mut hasher = Sha256::new();
    hasher.update(engine.id().as_bytes());
    hasher.update([0]);
    hasher.update(normalized_title.as_bytes());
    let digest = hasher.finalize();
    let hash_hex = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let hash_segment = format!("h{}", &hash_hex[..10]);
    let prefix = "org.gamelauncher.pw";
    let readable_budget = 60usize
        .saturating_sub(prefix.len())
        .saturating_sub(hash_segment.len())
        .saturating_sub(2);
    let mut truncated = readable.as_str();
    if truncated.len() > readable_budget {
        let mut boundary = readable_budget;
        while !readable.is_char_boundary(boundary) {
            boundary = boundary.saturating_sub(1);
        }
        truncated = &readable[..boundary];
    }
    let truncated = truncated.trim_end_matches('.');
    let readable = if truncated.is_empty() {
        "game"
    } else {
        truncated
    };
    format!("{prefix}.{readable}.{hash_segment}")
}

pub fn validate_icon_path(value: &str) -> PackageEditorResult<String> {
    let path = absolute_clean(Path::new(value.trim()))?;
    let metadata = fs::metadata(&path).map_err(|_| {
        PackageEditorError::invalid(
            "invalid_icon_path",
            format!("游戏图标不存在：{}", path.display()),
        )
    })?;
    if !metadata.is_file() {
        return Err(PackageEditorError::invalid(
            "invalid_icon_path",
            format!("游戏图标不是普通文件：{}", path.display()),
        ));
    }
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !matches!(
        extension.as_str(),
        "png" | "jpg" | "jpeg" | "bmp" | "ico" | "exe"
    ) {
        return Err(PackageEditorError::invalid(
            "unsupported_icon_format",
            "图标仅支持 PNG、JPG、BMP、ICO 或 EXE",
        ));
    }
    Ok(path_to_string(&path))
}

pub fn validate_virtual_control_profile(profile: &Value) -> PackageEditorResult<()> {
    let object = profile.as_object().ok_or_else(|| {
        PackageEditorError::invalid(
            "invalid_virtual_control_profile",
            "虚拟按键方案必须是 JSON 对象",
        )
    })?;
    let id = object
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if id.is_empty() {
        return Err(PackageEditorError::invalid(
            "invalid_virtual_control_profile",
            "虚拟按键方案缺少非空 id",
        ));
    }
    let elements = object
        .get("elements")
        .and_then(Value::as_array)
        .filter(|elements| !elements.is_empty())
        .ok_or_else(|| {
            PackageEditorError::invalid(
                "invalid_virtual_control_profile",
                "虚拟按键方案必须包含至少一个真实 elements 元素",
            )
        })?;
    let mut ids = HashSet::new();
    for element in elements {
        let Some(element) = element.as_object() else {
            return Err(PackageEditorError::invalid(
                "invalid_virtual_control_profile",
                "虚拟按键元素必须是 JSON 对象",
            ));
        };
        let element_id = element
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if element_id.is_empty() || !ids.insert(element_id.to_owned()) {
            return Err(PackageEditorError::invalid(
                "invalid_virtual_control_profile",
                "虚拟按键元素必须具有唯一且非空的 id",
            ));
        }
        let kind = element.get("type").and_then(Value::as_str).unwrap_or("");
        if !matches!(kind, "button" | "joystick" | "touchpad" | "dpad" | "group") {
            return Err(PackageEditorError::invalid(
                "invalid_virtual_control_profile",
                format!("虚拟按键元素 {element_id} 的 type 不受支持：{kind}"),
            ));
        }
        for field in ["x", "y", "width", "height"] {
            if !element
                .get(field)
                .and_then(Value::as_f64)
                .is_some_and(f64::is_finite)
            {
                return Err(PackageEditorError::invalid(
                    "invalid_virtual_control_profile",
                    format!("虚拟按键元素 {element_id} 缺少有效数值字段 {field}"),
                ));
            }
        }
    }
    Ok(())
}

fn normalize_virtual_control_profile(
    profile: &Value,
    launcher_owned_windows: bool,
) -> PackageEditorResult<Value> {
    validate_virtual_control_profile(profile)?;
    let mut object = profile.as_object().cloned().ok_or_else(|| {
        PackageEditorError::invalid(
            "invalid_virtual_control_profile",
            "虚拟按键方案必须是 JSON 对象",
        )
    })?;
    object.insert(
        "codec".into(),
        json!(BUILT_IN_VIRTUAL_CONTROL_PROFILE_CODEC),
    );
    if launcher_owned_windows {
        object.insert("isApplied".into(), json!(true));
    }
    Ok(Value::Object(object))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SnapshotInputStyle {
    Snapshot,
    RuntimeSettings,
    AppSettings,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeSettingsData {
    screen_adaptive_enabled: bool,
    auto_landscape_enabled: bool,
    graphics_vsync_mode: String,
    graphics_evidence_export_enabled: bool,
    client_renderer: String,
    client_angle_backend: String,
    fps_limit_enabled: bool,
    target_fps: i64,
    upscale_mode: String,
    upscale_sharpness_percent: i64,
    frame_interpolation_mode: String,
    frame_interpolation_target_fps: i64,
    frame_interpolation_synthetic_budget: i64,
    frame_interpolation_max_source_gap: i64,
    frame_interpolation_drop_late_mode: String,
    floating_ball_opacity: f64,
    floating_ball_scale: f64,
    runtime_menu_dock_side: String,
    runtime_side_bar_enabled: bool,
    runtime_side_bar_width: f64,
    runtime_side_bar_opacity: f64,
    floating_ball_icon_mode: String,
    virtual_controls_enabled: bool,
    virtual_controls_layout: String,
    virtual_controls_opacity: f64,
    virtual_controls_scale: f64,
    virtual_controls_safe_margin: f64,
    virtual_controls_handedness: String,
    virtual_controls_haptic_feedback_enabled: bool,
    virtual_controls_edit_mode_enabled: bool,
    virtual_controls_combo_keys_enabled: bool,
    virtual_controls_long_press_enabled: bool,
    virtual_controls_rapid_fire_enabled: bool,
    virtual_controls_dpad_anchor_x: f64,
    virtual_controls_dpad_anchor_y: f64,
    virtual_controls_face_anchor_x: f64,
    virtual_controls_face_anchor_y: f64,
    virtual_controls_system_anchor_x: f64,
    virtual_controls_system_anchor_y: f64,
    virtual_controls_joystick_mode: String,
    virtual_controls_key_mouse_mapping: String,
    touch_mode: String,
    touch_gesture_menu_enabled: bool,
    touch_haptic_feedback_enabled: bool,
    touch_sensitivity: f64,
    touch_dead_zone: f64,
    low_latency_mode: bool,
    battery_saver_mode: bool,
    render_queue_mode: String,
    thread_policy: String,
    cpu_affinity_mode: String,
    texture_cache_mode: String,
    low_memory_mode: bool,
    package_size_optimization_enabled: bool,
    wine_compatibility_layer: String,
    wine_screen_size: String,
    wine_display_renderer: String,
    wine_present_mode: String,
    wine_graphics_driver: String,
    wine_direct_x_mode: String,
    wine_cpu_translator: String,
    wine_audio_driver: String,
    wine_input_mode: String,
    wine_cpu_core_limit: String,
    wine_skip_intro_video_decode: bool,
    wine_extra_env: String,
    wine_launch_args: String,
    wine_dinput_dll_mode: String,
    wine_dxvk_version: String,
    wine_vkd3d_version: String,
}

impl Default for RuntimeSettingsData {
    fn default() -> Self {
        Self {
            screen_adaptive_enabled: true,
            auto_landscape_enabled: true,
            graphics_vsync_mode: "auto".into(),
            graphics_evidence_export_enabled: false,
            client_renderer: "opengl".into(),
            client_angle_backend: "gles".into(),
            fps_limit_enabled: false,
            target_fps: 60,
            upscale_mode: "off".into(),
            upscale_sharpness_percent: 45,
            frame_interpolation_mode: "off".into(),
            frame_interpolation_target_fps: 0,
            frame_interpolation_synthetic_budget: -1,
            frame_interpolation_max_source_gap: 0,
            frame_interpolation_drop_late_mode: "auto".into(),
            floating_ball_opacity: 0.72,
            floating_ball_scale: 1.0,
            runtime_menu_dock_side: "right".into(),
            runtime_side_bar_enabled: true,
            runtime_side_bar_width: 320.0,
            runtime_side_bar_opacity: 0.96,
            floating_ball_icon_mode: "app-icon".into(),
            virtual_controls_enabled: false,
            virtual_controls_layout: "moonlight".into(),
            virtual_controls_opacity: 0.88,
            virtual_controls_scale: 1.0,
            virtual_controls_safe_margin: 18.0,
            virtual_controls_handedness: "right".into(),
            virtual_controls_haptic_feedback_enabled: true,
            virtual_controls_edit_mode_enabled: false,
            virtual_controls_combo_keys_enabled: true,
            virtual_controls_long_press_enabled: true,
            virtual_controls_rapid_fire_enabled: false,
            virtual_controls_dpad_anchor_x: -1.0,
            virtual_controls_dpad_anchor_y: -1.0,
            virtual_controls_face_anchor_x: -1.0,
            virtual_controls_face_anchor_y: -1.0,
            virtual_controls_system_anchor_x: -1.0,
            virtual_controls_system_anchor_y: -1.0,
            virtual_controls_joystick_mode: "dpad".into(),
            virtual_controls_key_mouse_mapping: "keyboard-mouse".into(),
            touch_mode: "direct".into(),
            touch_gesture_menu_enabled: true,
            touch_haptic_feedback_enabled: true,
            touch_sensitivity: 1.0,
            touch_dead_zone: 0.0,
            low_latency_mode: true,
            battery_saver_mode: false,
            render_queue_mode: "auto".into(),
            thread_policy: "auto".into(),
            cpu_affinity_mode: "auto".into(),
            texture_cache_mode: "balanced".into(),
            low_memory_mode: false,
            package_size_optimization_enabled: true,
            wine_compatibility_layer: "wine11".into(),
            wine_screen_size: "1280x720".into(),
            wine_display_renderer: "vulkan".into(),
            wine_present_mode: "mailbox".into(),
            wine_graphics_driver: "system".into(),
            wine_direct_x_mode: "wined3d".into(),
            wine_cpu_translator: "native-wow64".into(),
            wine_audio_driver: "pulse".into(),
            wine_input_mode: "auto".into(),
            wine_cpu_core_limit: "auto".into(),
            wine_skip_intro_video_decode: false,
            wine_extra_env: String::new(),
            wine_launch_args: String::new(),
            wine_dinput_dll_mode: "native".into(),
            wine_dxvk_version: "default".into(),
            wine_vkd3d_version: "default".into(),
        }
    }
}

macro_rules! bool_assign {
    ($object:expr, $style:expr, $data:expr, $field:ident, $snapshot:expr, $camel:expr, $snake:expr) => {
        $data.$field = bool_field($object, $style, $snapshot, $camel, $snake, $data.$field)?;
    };
}
macro_rules! int_assign {
    ($object:expr, $style:expr, $data:expr, $field:ident, $snapshot:expr, $camel:expr, $snake:expr) => {
        $data.$field = int_field($object, $style, $snapshot, $camel, $snake, $data.$field)?;
    };
}
macro_rules! double_assign {
    ($object:expr, $style:expr, $data:expr, $field:ident, $snapshot:expr, $camel:expr, $snake:expr, $min:expr, $max:expr) => {
        $data.$field = bounded_double_field(
            $object,
            $style,
            $snapshot,
            $camel,
            $snake,
            $data.$field,
            $min,
            $max,
            $camel,
        )?;
    };
}
macro_rules! anchor_assign {
    ($object:expr, $style:expr, $data:expr, $field:ident, $snapshot:expr, $camel:expr, $snake:expr) => {
        $data.$field = anchor_field($object, $style, $snapshot, $camel, $snake, $data.$field)?;
    };
}
macro_rules! enum_assign {
    ($object:expr, $style:expr, $data:expr, $field:ident, $snapshot:expr, $camel:expr, $snake:expr, $allowed:expr) => {{
        let fallback = $data.$field.clone();
        $data.$field = enum_field(
            $object, $style, $snapshot, $camel, $snake, $allowed, &fallback,
        )?;
    }};
}
macro_rules! string_assign {
    ($object:expr, $style:expr, $data:expr, $field:ident, $snapshot:expr, $camel:expr, $snake:expr, $allow_empty:expr) => {{
        let fallback = $data.$field.clone();
        $data.$field = string_field(
            $object,
            $style,
            $snapshot,
            $camel,
            $snake,
            &fallback,
            $allow_empty,
        )?;
    }};
}

fn parse_runtime_settings<S: Serialize + ?Sized>(
    input: &S,
) -> PackageEditorResult<(RuntimeSettingsData, bool)> {
    let value = serde_json::to_value(input).map_err(|error| {
        PackageEditorError::invalid(
            "invalid_runtime_settings",
            format!("运行参数无法序列化：{error}"),
        )
    })?;
    let object = value.as_object().ok_or_else(|| {
        PackageEditorError::invalid(
            "invalid_runtime_settings",
            "运行参数必须是 JSON 对象或可序列化的 AppSettings",
        )
    })?;
    let has_input = !object.is_empty();
    let style = detect_runtime_input_style(object);
    let mut data = RuntimeSettingsData::default();

    bool_assign!(
        object,
        style,
        data,
        screen_adaptive_enabled,
        "runtimeScreenAdaptiveEnabled",
        "screenAdaptiveEnabled",
        "screen_adaptive_enabled"
    );
    bool_assign!(
        object,
        style,
        data,
        auto_landscape_enabled,
        "runtimeAutoLandscapeEnabled",
        "autoLandscapeEnabled",
        "auto_landscape_enabled"
    );
    enum_assign!(
        object,
        style,
        data,
        graphics_vsync_mode,
        "runtimeGraphicsVsyncMode",
        "graphicsVsyncMode",
        "graphics_vsync_mode",
        &["auto", "on", "off"]
    );
    bool_assign!(
        object,
        style,
        data,
        graphics_evidence_export_enabled,
        "runtimeGraphicsEvidenceExportEnabled",
        "graphicsEvidenceExportEnabled",
        "graphics_evidence_export_enabled"
    );
    enum_assign!(
        object,
        style,
        data,
        client_renderer,
        "runtimeClientRenderer",
        "clientRenderer",
        "client_renderer",
        &["opengl", "vulkan", "angle", "skia", "impeller", "software"]
    );
    enum_assign!(
        object,
        style,
        data,
        client_angle_backend,
        "runtimeClientAngleBackend",
        "clientAngleBackend",
        "client_angle_backend",
        &["gles", "vulkan", "metal", "d3d"]
    );
    bool_assign!(
        object,
        style,
        data,
        fps_limit_enabled,
        "runtimeFpsLimitEnabled",
        "fpsLimitEnabled",
        "fps_limit_enabled"
    );
    int_assign!(
        object,
        style,
        data,
        target_fps,
        "runtimeTargetFps",
        "targetFps",
        "target_fps"
    );
    enum_assign!(
        object,
        style,
        data,
        upscale_mode,
        "runtimeUpscaleMode",
        "upscaleMode",
        "upscale_mode",
        &[
            "off",
            "bilinear",
            "edge-adaptive",
            "lanczos2",
            "sharp3x3",
            "nearest",
            "fsr",
            "fsr1",
            "nis",
            "cas",
            "fsrcnn",
            "fsrcnnx",
            "real-esrgan-lite",
            "anime4k",
            "integer",
            "xbrz",
            "scalehq",
        ]
    );
    int_assign!(
        object,
        style,
        data,
        upscale_sharpness_percent,
        "runtimeUpscaleSharpnessLevel",
        "upscaleSharpnessPercent",
        "upscale_sharpness_percent"
    );
    enum_assign!(
        object,
        style,
        data,
        frame_interpolation_mode,
        "runtimeFrameInterpolationMode",
        "frameInterpolationMode",
        "frame_interpolation_mode",
        &[
            "off",
            "frame-blend",
            "motion-adaptive",
            "block-motion",
            "motion",
            "rife",
            "gmfss",
            "afmf",
            "motion-2x",
        ]
    );
    int_assign!(
        object,
        style,
        data,
        frame_interpolation_target_fps,
        "runtimeFrameInterpolationTargetFps",
        "frameInterpolationTargetFps",
        "frame_interpolation_target_fps"
    );
    int_assign!(
        object,
        style,
        data,
        frame_interpolation_synthetic_budget,
        "runtimeFrameInterpolationSyntheticBudget",
        "frameInterpolationSyntheticBudget",
        "frame_interpolation_synthetic_budget"
    );
    int_assign!(
        object,
        style,
        data,
        frame_interpolation_max_source_gap,
        "runtimeFrameInterpolationMaxSourceGap",
        "frameInterpolationMaxSourceGap",
        "frame_interpolation_max_source_gap"
    );
    enum_assign!(
        object,
        style,
        data,
        frame_interpolation_drop_late_mode,
        "runtimeFrameInterpolationDropLateMode",
        "frameInterpolationDropLateMode",
        "frame_interpolation_drop_late_mode",
        &["auto", "keep", "drop"]
    );
    double_assign!(
        object,
        style,
        data,
        floating_ball_opacity,
        "runtimeFloatingBallOpacity",
        "floatingBallOpacity",
        "floating_ball_opacity",
        0.45,
        1.0
    );
    double_assign!(
        object,
        style,
        data,
        floating_ball_scale,
        "runtimeFloatingBallScale",
        "floatingBallScale",
        "floating_ball_scale",
        0.75,
        1.35
    );
    enum_assign!(
        object,
        style,
        data,
        runtime_menu_dock_side,
        "runtimeMenuDockSide",
        "runtimeMenuDockSide",
        "runtime_menu_dock_side",
        &["right", "left"]
    );
    bool_assign!(
        object,
        style,
        data,
        runtime_side_bar_enabled,
        "runtimeSideBarEnabled",
        "runtimeSideBarEnabled",
        "runtime_side_bar_enabled"
    );
    double_assign!(
        object,
        style,
        data,
        runtime_side_bar_width,
        "runtimeSideBarWidth",
        "runtimeSideBarWidth",
        "runtime_side_bar_width",
        260.0,
        420.0
    );
    double_assign!(
        object,
        style,
        data,
        runtime_side_bar_opacity,
        "runtimeSideBarOpacity",
        "runtimeSideBarOpacity",
        "runtime_side_bar_opacity",
        0.72,
        1.0
    );
    enum_assign!(
        object,
        style,
        data,
        floating_ball_icon_mode,
        "runtimeFloatingBallIconMode",
        "floatingBallIconMode",
        "floating_ball_icon_mode",
        &["app-icon", "gamepad"]
    );
    bool_assign!(
        object,
        style,
        data,
        virtual_controls_enabled,
        "runtimeVirtualControlsEnabled",
        "virtualControlsEnabled",
        "virtual_controls_enabled"
    );
    enum_assign!(
        object,
        style,
        data,
        virtual_controls_layout,
        "runtimeVirtualControlsLayout",
        "virtualControlsLayout",
        "virtual_controls_layout",
        &["moonlight", "galgame", "compact"]
    );
    double_assign!(
        object,
        style,
        data,
        virtual_controls_opacity,
        "runtimeVirtualControlsOpacity",
        "virtualControlsOpacity",
        "virtual_controls_opacity",
        0.35,
        1.0
    );
    double_assign!(
        object,
        style,
        data,
        virtual_controls_scale,
        "runtimeVirtualControlsScale",
        "virtualControlsScale",
        "virtual_controls_scale",
        0.75,
        1.35
    );
    double_assign!(
        object,
        style,
        data,
        virtual_controls_safe_margin,
        "runtimeVirtualControlsSafeMargin",
        "virtualControlsSafeMargin",
        "virtual_controls_safe_margin",
        8.0,
        48.0
    );
    enum_assign!(
        object,
        style,
        data,
        virtual_controls_handedness,
        "runtimeVirtualControlsHandedness",
        "virtualControlsHandedness",
        "virtual_controls_handedness",
        &["right", "left"]
    );
    bool_assign!(
        object,
        style,
        data,
        virtual_controls_haptic_feedback_enabled,
        "runtimeVirtualControlsHapticFeedbackEnabled",
        "virtualControlsHapticFeedbackEnabled",
        "virtual_controls_haptic_feedback_enabled"
    );
    bool_assign!(
        object,
        style,
        data,
        virtual_controls_edit_mode_enabled,
        "runtimeVirtualControlsEditModeEnabled",
        "virtualControlsEditModeEnabled",
        "virtual_controls_edit_mode_enabled"
    );
    bool_assign!(
        object,
        style,
        data,
        virtual_controls_combo_keys_enabled,
        "runtimeVirtualControlsComboKeysEnabled",
        "virtualControlsComboKeysEnabled",
        "virtual_controls_combo_keys_enabled"
    );
    bool_assign!(
        object,
        style,
        data,
        virtual_controls_long_press_enabled,
        "runtimeVirtualControlsLongPressEnabled",
        "virtualControlsLongPressEnabled",
        "virtual_controls_long_press_enabled"
    );
    bool_assign!(
        object,
        style,
        data,
        virtual_controls_rapid_fire_enabled,
        "runtimeVirtualControlsRapidFireEnabled",
        "virtualControlsRapidFireEnabled",
        "virtual_controls_rapid_fire_enabled"
    );
    anchor_assign!(
        object,
        style,
        data,
        virtual_controls_dpad_anchor_x,
        "runtimeVirtualControlsDpadAnchorX",
        "virtualControlsDpadAnchorX",
        "virtual_controls_dpad_anchor_x"
    );
    anchor_assign!(
        object,
        style,
        data,
        virtual_controls_dpad_anchor_y,
        "runtimeVirtualControlsDpadAnchorY",
        "virtualControlsDpadAnchorY",
        "virtual_controls_dpad_anchor_y"
    );
    anchor_assign!(
        object,
        style,
        data,
        virtual_controls_face_anchor_x,
        "runtimeVirtualControlsFaceAnchorX",
        "virtualControlsFaceAnchorX",
        "virtual_controls_face_anchor_x"
    );
    anchor_assign!(
        object,
        style,
        data,
        virtual_controls_face_anchor_y,
        "runtimeVirtualControlsFaceAnchorY",
        "virtualControlsFaceAnchorY",
        "virtual_controls_face_anchor_y"
    );
    anchor_assign!(
        object,
        style,
        data,
        virtual_controls_system_anchor_x,
        "runtimeVirtualControlsSystemAnchorX",
        "virtualControlsSystemAnchorX",
        "virtual_controls_system_anchor_x"
    );
    anchor_assign!(
        object,
        style,
        data,
        virtual_controls_system_anchor_y,
        "runtimeVirtualControlsSystemAnchorY",
        "virtualControlsSystemAnchorY",
        "virtual_controls_system_anchor_y"
    );
    enum_assign!(
        object,
        style,
        data,
        virtual_controls_joystick_mode,
        "runtimeVirtualControlsJoystickMode",
        "virtualControlsJoystickMode",
        "virtual_controls_joystick_mode",
        &["dpad", "left-stick", "hidden"]
    );
    enum_assign!(
        object,
        style,
        data,
        virtual_controls_key_mouse_mapping,
        "runtimeVirtualControlsKeyMouseMapping",
        "virtualControlsKeyMouseMapping",
        "virtual_controls_key_mouse_mapping",
        &["keyboard-mouse", "gamepad", "hybrid"]
    );
    enum_assign!(
        object,
        style,
        data,
        touch_mode,
        "runtimeTouchMode",
        "touchMode",
        "touch_mode",
        &[
            "direct",
            "trackpad",
            "trackpad-no-click",
            "relative",
            "gesture"
        ]
    );
    bool_assign!(
        object,
        style,
        data,
        touch_gesture_menu_enabled,
        "runtimeTouchGestureMenuEnabled",
        "touchGestureMenuEnabled",
        "touch_gesture_menu_enabled"
    );
    bool_assign!(
        object,
        style,
        data,
        touch_haptic_feedback_enabled,
        "runtimeTouchHapticFeedbackEnabled",
        "touchHapticFeedbackEnabled",
        "touch_haptic_feedback_enabled"
    );
    double_assign!(
        object,
        style,
        data,
        touch_sensitivity,
        "runtimeTouchSensitivity",
        "touchSensitivity",
        "touch_sensitivity",
        0.5,
        2.0
    );
    double_assign!(
        object,
        style,
        data,
        touch_dead_zone,
        "runtimeTouchDeadZone",
        "touchDeadZone",
        "touch_dead_zone",
        0.0,
        24.0
    );
    bool_assign!(
        object,
        style,
        data,
        low_latency_mode,
        "runtimeLowLatencyMode",
        "lowLatencyMode",
        "low_latency_mode"
    );
    bool_assign!(
        object,
        style,
        data,
        battery_saver_mode,
        "runtimeBatterySaverMode",
        "batterySaverMode",
        "battery_saver_mode"
    );
    enum_assign!(
        object,
        style,
        data,
        render_queue_mode,
        "runtimeRenderQueueMode",
        "renderQueueMode",
        "render_queue_mode",
        &["auto", "low-latency", "throughput"]
    );
    enum_assign!(
        object,
        style,
        data,
        thread_policy,
        "runtimeThreadPolicy",
        "threadPolicy",
        "thread_policy",
        &["auto", "performance", "balanced", "efficiency"]
    );
    enum_assign!(
        object,
        style,
        data,
        cpu_affinity_mode,
        "runtimeCpuAffinityMode",
        "cpuAffinityMode",
        "cpu_affinity_mode",
        &["auto", "big-cores", "all-cores", "little-cores"]
    );
    enum_assign!(
        object,
        style,
        data,
        texture_cache_mode,
        "runtimeTextureCacheMode",
        "textureCacheMode",
        "texture_cache_mode",
        &["balanced", "aggressive", "conservative"]
    );
    bool_assign!(
        object,
        style,
        data,
        low_memory_mode,
        "runtimeLowMemoryMode",
        "lowMemoryMode",
        "low_memory_mode"
    );
    bool_assign!(
        object,
        style,
        data,
        package_size_optimization_enabled,
        "runtimePackageSizeOptimizationEnabled",
        "packageSizeOptimizationEnabled",
        "package_size_optimization_enabled"
    );
    string_assign!(
        object,
        style,
        data,
        wine_compatibility_layer,
        "runtimeWineCompatibilityLayer",
        "wineCompatibilityLayer",
        "wine_compatibility_layer",
        false
    );
    string_assign!(
        object,
        style,
        data,
        wine_screen_size,
        "runtimeWineScreenSize",
        "wineScreenSize",
        "wine_screen_size",
        false
    );
    enum_assign!(
        object,
        style,
        data,
        wine_display_renderer,
        "runtimeWineDisplayRenderer",
        "wineDisplayRenderer",
        "wine_display_renderer",
        &["vulkan", "surfaceflinger", "gl"]
    );
    enum_assign!(
        object,
        style,
        data,
        wine_present_mode,
        "runtimeWinePresentMode",
        "winePresentMode",
        "wine_present_mode",
        &["fifo", "mailbox", "immediate", "relaxed"]
    );
    enum_assign!(
        object,
        style,
        data,
        wine_graphics_driver,
        "runtimeWineGraphicsDriver",
        "wineGraphicsDriver",
        "wine_graphics_driver",
        &[
            "system",
            "virgl",
            "system-vulkan",
            "wrapper-v2",
            "wrapper-leegao"
        ]
    );
    enum_assign!(
        object,
        style,
        data,
        wine_direct_x_mode,
        "runtimeWineDirectXMode",
        "wineDirectXMode",
        "wine_direct_x_mode",
        &["dxvk", "vkd3d", "wined3d"]
    );
    enum_assign!(
        object,
        style,
        data,
        wine_cpu_translator,
        "runtimeWineCpuTranslator",
        "wineCpuTranslator",
        "wine_cpu_translator",
        &[
            "box64-box86",
            "box64",
            "box86",
            "fex",
            "native-wow64",
            "native"
        ]
    );
    enum_assign!(
        object,
        style,
        data,
        wine_audio_driver,
        "runtimeWineAudioDriver",
        "wineAudioDriver",
        "wine_audio_driver",
        &["pulse", "alsa", "disabled", "aaudio", "wineandroid-managed"]
    );
    enum_assign!(
        object,
        style,
        data,
        wine_input_mode,
        "runtimeWineInputMode",
        "wineInputMode",
        "wine_input_mode",
        &["auto", "xinput"]
    );
    string_assign!(
        object,
        style,
        data,
        wine_cpu_core_limit,
        "runtimeWineCpuCoreLimit",
        "wineCpuCoreLimit",
        "wine_cpu_core_limit",
        false
    );
    bool_assign!(
        object,
        style,
        data,
        wine_skip_intro_video_decode,
        "runtimeWineSkipIntroVideoDecode",
        "wineSkipIntroVideoDecode",
        "wine_skip_intro_video_decode"
    );
    string_assign!(
        object,
        style,
        data,
        wine_extra_env,
        "runtimeWineExtraEnv",
        "wineExtraEnv",
        "wine_extra_env",
        true
    );
    string_assign!(
        object,
        style,
        data,
        wine_launch_args,
        "runtimeWineLaunchArgs",
        "wineLaunchArgs",
        "wine_launch_args",
        true
    );
    enum_assign!(
        object,
        style,
        data,
        wine_dinput_dll_mode,
        "runtimeWineDinputDllMode",
        "wineDinputDllMode",
        "wine_dinput_dll_mode",
        &["native", "builtin", "disabled", "wine-default"]
    );
    string_assign!(
        object,
        style,
        data,
        wine_dxvk_version,
        "runtimeWineDxvkVersion",
        "wineDxvkVersion",
        "wine_dxvk_version",
        false
    );
    string_assign!(
        object,
        style,
        data,
        wine_vkd3d_version,
        "runtimeWineVkd3dVersion",
        "wineVkd3dVersion",
        "wine_vkd3d_version",
        false
    );

    if !matches!(data.target_fps, 30 | 60 | 90 | 120 | 144 | 165 | 240) {
        return Err(invalid_runtime("targetFps 仅支持 30/60/90/120/144/165/240"));
    }
    if !(0..=100).contains(&data.upscale_sharpness_percent) {
        return Err(invalid_runtime("upscaleSharpnessPercent 需在 0–100 之间"));
    }
    if !matches!(
        data.frame_interpolation_target_fps,
        0 | 60 | 90 | 120 | 144 | 165 | 240
    ) {
        return Err(invalid_runtime(
            "frameInterpolationTargetFps 仅支持 0/60/90/120/144/165/240",
        ));
    }
    if !(-1..=4).contains(&data.frame_interpolation_synthetic_budget) {
        return Err(invalid_runtime(
            "frameInterpolationSyntheticBudget 需在 -1–4 之间",
        ));
    }
    if !(0..=4).contains(&data.frame_interpolation_max_source_gap) {
        return Err(invalid_runtime(
            "frameInterpolationMaxSourceGap 需在 0–4 之间",
        ));
    }
    if !matches!(
        data.wine_compatibility_layer.as_str(),
        "wine11" | "proton10-gamelauncher-modern" | "wine9.2-legacy"
    ) {
        return Err(invalid_runtime(
            "wineCompatibilityLayer 仅支持当前打包模板已声明的兼容层",
        ));
    }
    if !valid_wine_screen_size(&data.wine_screen_size) {
        return Err(invalid_runtime(
            "wineScreenSize 必须为宽 320–7680、高 240–4320 的 WxH 值",
        ));
    }
    if data.wine_cpu_core_limit != "auto"
        && !(1..=64).contains(&data.wine_cpu_core_limit.parse::<i32>().unwrap_or(-1))
    {
        return Err(invalid_runtime(
            "wineCpuCoreLimit 仅支持 auto 或 1–64 的整数",
        ));
    }
    if style == SnapshotInputStyle::AppSettings {
        apply_app_settings_wine_fields(object, &mut data);
    }
    Ok((data, has_input))
}

fn detect_runtime_input_style(object: &Map<String, Value>) -> SnapshotInputStyle {
    if object.keys().any(|key| {
        matches!(
            key.as_str(),
            "schema" | "runtimeMenuRequired" | "runtimeLowLatencyMode" | "runtimeWineDirectXMode"
        ) || (key.starts_with("runtime") && key.chars().nth(7).is_some_and(char::is_uppercase))
    }) {
        return SnapshotInputStyle::Snapshot;
    }
    if object.contains_key("pc_engine")
        || object.contains_key("dark")
        || object.contains_key("wine_direct_x_mode")
        || object.contains_key("screen_adaptive_enabled")
    {
        return SnapshotInputStyle::AppSettings;
    }
    SnapshotInputStyle::RuntimeSettings
}

fn lookup_field<'a>(
    object: &'a Map<String, Value>,
    style: SnapshotInputStyle,
    snapshot_key: &str,
    camel_key: &str,
    snake_key: &str,
) -> Option<&'a Value> {
    match style {
        SnapshotInputStyle::Snapshot => object.get(snapshot_key),
        SnapshotInputStyle::RuntimeSettings => {
            object.get(camel_key).or_else(|| object.get(snapshot_key))
        }
        SnapshotInputStyle::AppSettings => object.get(snake_key),
    }
}

fn bool_field(
    object: &Map<String, Value>,
    style: SnapshotInputStyle,
    snapshot_key: &str,
    camel_key: &str,
    snake_key: &str,
    default: bool,
) -> PackageEditorResult<bool> {
    let Some(value) = lookup_field(object, style, snapshot_key, camel_key, snake_key) else {
        return Ok(default);
    };
    match value {
        Value::Bool(value) => Ok(*value),
        Value::Number(number) => match number.as_i64() {
            Some(0) => Ok(false),
            Some(1) => Ok(true),
            _ => Err(invalid_runtime(&format!("{camel_key} 必须是布尔值"))),
        },
        Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
            "1" | "true" => Ok(true),
            "0" | "false" => Ok(false),
            _ => Err(invalid_runtime(&format!("{camel_key} 必须是布尔值"))),
        },
        _ => Err(invalid_runtime(&format!("{camel_key} 必须是布尔值"))),
    }
}

fn int_field(
    object: &Map<String, Value>,
    style: SnapshotInputStyle,
    snapshot_key: &str,
    camel_key: &str,
    snake_key: &str,
    default: i64,
) -> PackageEditorResult<i64> {
    let Some(value) = lookup_field(object, style, snapshot_key, camel_key, snake_key) else {
        return Ok(default);
    };
    match value {
        Value::Number(number) => number
            .as_i64()
            .ok_or_else(|| invalid_runtime(&format!("{camel_key} 必须是整数"))),
        Value::String(text) => text
            .trim()
            .parse::<i64>()
            .map_err(|_| invalid_runtime(&format!("{camel_key} 必须是整数"))),
        _ => Err(invalid_runtime(&format!("{camel_key} 必须是整数"))),
    }
}

fn double_field(
    object: &Map<String, Value>,
    style: SnapshotInputStyle,
    snapshot_key: &str,
    camel_key: &str,
    snake_key: &str,
    default: f64,
) -> PackageEditorResult<f64> {
    let Some(value) = lookup_field(object, style, snapshot_key, camel_key, snake_key) else {
        return Ok(default);
    };
    let parsed = match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse::<f64>().ok(),
        _ => None,
    };
    match parsed {
        Some(number) if number.is_finite() => Ok(number),
        _ => Err(invalid_runtime(&format!("{camel_key} 必须是有限数值"))),
    }
}

fn bounded_double_field(
    object: &Map<String, Value>,
    style: SnapshotInputStyle,
    snapshot_key: &str,
    camel_key: &str,
    snake_key: &str,
    default: f64,
    minimum: f64,
    maximum: f64,
    label: &str,
) -> PackageEditorResult<f64> {
    let value = double_field(object, style, snapshot_key, camel_key, snake_key, default)?;
    if !(minimum..=maximum).contains(&value) {
        return Err(invalid_runtime(&format!(
            "{label} 需在 {minimum}–{maximum} 之间"
        )));
    }
    Ok(value)
}

fn anchor_field(
    object: &Map<String, Value>,
    style: SnapshotInputStyle,
    snapshot_key: &str,
    camel_key: &str,
    snake_key: &str,
    default: f64,
) -> PackageEditorResult<f64> {
    let value = double_field(object, style, snapshot_key, camel_key, snake_key, default)?;
    if value < 0.0 {
        if value == -1.0 {
            return Ok(-1.0);
        }
        return Err(invalid_runtime(&format!(
            "{camel_key} 必须为 -1 或 0–1 之间的数值"
        )));
    }
    if value > 1.0 {
        return Err(invalid_runtime(&format!(
            "{camel_key} 必须为 -1 或 0–1 之间的数值"
        )));
    }
    Ok(value)
}

fn enum_field(
    object: &Map<String, Value>,
    style: SnapshotInputStyle,
    snapshot_key: &str,
    camel_key: &str,
    snake_key: &str,
    allowed: &[&str],
    default: &str,
) -> PackageEditorResult<String> {
    let Some(value) = lookup_field(object, style, snapshot_key, camel_key, snake_key) else {
        return Ok(default.to_owned());
    };
    let text = value
        .as_str()
        .ok_or_else(|| invalid_runtime(&format!("{camel_key} 必须是字符串")))?;
    if allowed.contains(&text) {
        Ok(text.to_owned())
    } else {
        Err(invalid_runtime(&format!("{camel_key} 不支持取值 {text:?}")))
    }
}

fn string_field(
    object: &Map<String, Value>,
    style: SnapshotInputStyle,
    snapshot_key: &str,
    camel_key: &str,
    snake_key: &str,
    default: &str,
    allow_empty: bool,
) -> PackageEditorResult<String> {
    let Some(value) = lookup_field(object, style, snapshot_key, camel_key, snake_key) else {
        return Ok(default.to_owned());
    };
    let text = value
        .as_str()
        .ok_or_else(|| invalid_runtime(&format!("{camel_key} 必须是字符串")))?;
    if !allow_empty && text.trim().is_empty() {
        return Err(invalid_runtime(&format!("{camel_key} 不能为空")));
    }
    Ok(if allow_empty {
        text.to_owned()
    } else {
        text.trim().to_owned()
    })
}

fn invalid_runtime(message: &str) -> PackageEditorError {
    PackageEditorError::invalid("invalid_runtime_settings", message)
}

fn valid_wine_screen_size(value: &str) -> bool {
    let Some((width, height)) = value.split_once('x') else {
        return false;
    };
    let (Ok(width), Ok(height)) = (width.parse::<i32>(), height.parse::<i32>()) else {
        return false;
    };
    (320..=7680).contains(&width) && (240..=4320).contains(&height)
}

fn apply_app_settings_wine_fields(object: &Map<String, Value>, data: &mut RuntimeSettingsData) {
    if let Some(mode) = object
        .get("wine_direct_x_mode")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| matches!(*value, "dxvk" | "vkd3d" | "wined3d"))
    {
        data.wine_direct_x_mode = mode.to_owned();
    }
    let Some(pc_engine) = object.get("pc_engine").and_then(Value::as_object) else {
        return;
    };
    if let Some(mode) = pc_engine
        .get("direct_x_mode")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| matches!(*value, "dxvk" | "vkd3d" | "wined3d"))
    {
        data.wine_direct_x_mode = mode.to_owned();
    }
    let width = pc_engine.get("desktop_width").and_then(Value::as_i64);
    let height = pc_engine.get("desktop_height").and_then(Value::as_i64);
    if let (Some(width), Some(height)) = (width, height) {
        let candidate = format!("{width}x{height}");
        if valid_wine_screen_size(&candidate) {
            data.wine_screen_size = candidate;
        }
    }
    if let Some(value) = pc_engine
        .get("dxvk_version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        data.wine_dxvk_version = value.to_owned();
    }
    if let Some(value) = pc_engine
        .get("vkd3d_version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        data.wine_vkd3d_version = value.to_owned();
    }
    if let Some(value) = pc_engine.get("environment").and_then(Value::as_str) {
        data.wine_extra_env = value.to_owned();
    }
    if let Some(value) = pc_engine.get("launch_arguments").and_then(Value::as_str) {
        data.wine_launch_args = value.to_owned();
    }
}

fn apply_virtual_profile_to_runtime(data: &mut RuntimeSettingsData, profile: &Value) {
    data.virtual_controls_enabled = true;
    data.virtual_controls_edit_mode_enabled = false;
    let Some(elements) = profile.get("elements").and_then(Value::as_array) else {
        return;
    };
    let find_center = |types: &[&str]| -> Option<(f64, f64)> {
        for element in elements.iter().rev() {
            let Some(object) = element.as_object() else {
                continue;
            };
            let kind = object.get("type").and_then(Value::as_str).unwrap_or("");
            if !types.contains(&kind) {
                continue;
            }
            let x = object.get("x")?.as_f64()?;
            let y = object.get("y")?.as_f64()?;
            let width = object.get("width")?.as_f64()?;
            let height = object.get("height")?.as_f64()?;
            return Some((
                (x + width / 2.0).clamp(0.0, 1.0),
                (y + height / 2.0).clamp(0.0, 1.0),
            ));
        }
        None
    };
    if let Some((x, y)) = find_center(&["dpad", "joystick"]) {
        data.virtual_controls_dpad_anchor_x = x;
        data.virtual_controls_dpad_anchor_y = y;
    }
    if let Some((x, y)) = find_center(&["button"]) {
        data.virtual_controls_face_anchor_x = x;
        data.virtual_controls_face_anchor_y = y;
    }
    if let Some((x, y)) = find_center(&["group", "touchpad"]) {
        data.virtual_controls_system_anchor_x = x;
        data.virtual_controls_system_anchor_y = y;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct WineRuntimeIdentity {
    compatibility_layer: &'static str,
    cpu_translator: &'static str,
    profile_label: &'static str,
    detail_label: &'static str,
}

fn apply_wine_identity(
    data: &mut RuntimeSettingsData,
    abi: AndroidAbi,
) -> PackageEditorResult<WineRuntimeIdentity> {
    let identity = match abi {
        AndroidAbi::Arm64V8a => WineRuntimeIdentity {
            compatibility_layer: "proton10-gamelauncher-modern",
            cpu_translator: "box64",
            profile_label: "Proton 10.0 Game Launcher Modern / Box64",
            detail_label: "源码改版 NC、圆角协议、Android IME 与 DirectWrite 策略（静态可用）",
        },
        AndroidAbi::ArmeabiV7a => WineRuntimeIdentity {
            compatibility_layer: "wine9.2-legacy",
            cpu_translator: "box86",
            profile_label: "Wine 9.2 Legacy / Box86",
            detail_label: "仅32位兼容回归；当前未包含现代 NC、圆角协议、Android IME 或 DirectWrite 改版",
        },
        AndroidAbi::X86_64 => {
            return Err(PackageEditorError::invalid(
                "abi_not_for_windows_wine",
                "Windows 游戏 Android 直装当前只支持 arm64-v8a / armeabi-v7a，x86_64 不适用",
            ));
        }
    };
    let is_armv7_system_vulkan =
        abi == AndroidAbi::ArmeabiV7a && data.wine_graphics_driver == "system-vulkan";
    match abi {
        AndroidAbi::Arm64V8a => {
            if data.wine_graphics_driver == "virgl" || data.wine_graphics_driver == "system-vulkan"
            {
                data.wine_graphics_driver = "system".into();
            } else if data.wine_graphics_driver == "wrapper-leegao" {
                // Supported arm64 wrapper branch.
            } else {
                data.wine_graphics_driver = "system".into();
            }
        }
        AndroidAbi::ArmeabiV7a => {
            if is_armv7_system_vulkan {
                if data.wine_direct_x_mode == "wined3d" {
                    return Err(invalid_runtime(
                        "armeabi-v7a system-vulkan 仅支持 dxvk 或 vkd3d",
                    ));
                }
            } else {
                data.wine_graphics_driver = "system".into();
                data.wine_direct_x_mode = "wined3d".into();
            }
        }
        AndroidAbi::X86_64 => unreachable!(),
    }
    data.wine_audio_driver = match data.wine_audio_driver.as_str() {
        "pulse" => "pulse".into(),
        "alsa" => "alsa".into(),
        "disabled" => "disabled".into(),
        _ => "wineandroid-managed".into(),
    };
    data.wine_compatibility_layer = identity.compatibility_layer.into();
    data.wine_cpu_translator = identity.cpu_translator.into();
    Ok(identity)
}

fn validate_runtime_variant(
    engine: GameEngineType,
    variant: Option<GameRuntimeVariant>,
) -> PackageEditorResult<()> {
    if let Some(variant) = variant {
        if !variant.supports_engine(engine) {
            return Err(PackageEditorError::invalid(
                "invalid_runtime_variant",
                format!("运行时变体 {} 不属于 {} 引擎", variant.id(), engine.id()),
            ));
        }
    }
    Ok(())
}

fn absolute_clean(path: &Path) -> PackageEditorResult<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| {
                PackageEditorError::invalid("io_error", format!("无法读取当前工作目录：{error}"))
            })?
            .join(path)
    };
    let mut clean = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !clean.pop() {
                    return Err(PackageEditorError::invalid(
                        "invalid_path",
                        format!("路径无法规范化：{}", path.display()),
                    ));
                }
            }
            other => clean.push(other.as_os_str()),
        }
    }
    Ok(clean)
}

fn is_zip_archive(path: &Path) -> bool {
    path.extension()
        .and_then(|value| value.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
}

fn paths_equal(left: &Path, right: &Path) -> bool {
    if cfg!(windows) {
        path_to_string(left).eq_ignore_ascii_case(&path_to_string(right))
    } else {
        left == right
    }
}

fn path_to_string(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[derive(Clone, Debug)]
pub struct ValidatedPackageEditor {
    pub source: ResolvedPackageSource,
    pub start_file: String,
    pub target_plan: DirectPackageTargetPlan,
    pub builder: PackageBuilderSelection,
    pub selected_android_abi: AndroidAbi,
    pub resolved_customization: ResolvedDirectPackageCustomization,
    runtime_data: RuntimeSettingsData,
    wine_identity: Option<WineRuntimeIdentity>,
    runtime_settings_had_input: bool,
}

pub fn validate_package_editor_result<S: Serialize + ?Sized>(
    result: &PackageGameEditorResult,
    runtime_settings: &S,
    host: PackageHost,
) -> PackageEditorResult<ValidatedPackageEditor> {
    let target_plan = resolve_target_plan(result.target_platform, host)?;
    let builder = builder_selection_for(result.target_platform)?;
    let source = resolve_package_source(&result.source_path, &result.package_path)?;
    validate_runtime_variant(result.engine, result.runtime_variant)?;
    let start_file = normalize_start_file(result.start_file.as_deref())?;
    if result.target_platform == RuntimePlatform::Android
        && result.engine.uses_wine_compatibility_runtime()
        && !start_file.to_ascii_lowercase().ends_with(".exe")
    {
        return Err(PackageEditorError::invalid(
            "invalid_start_file_for_android_wine",
            format!("Android Wine 直装启动入口必须是 .exe：{start_file}"),
        ));
    }
    if result.selected_android_abis.len() != 1 {
        return Err(PackageEditorError::invalid(
            "abi_count",
            format!(
                "直装包每次必须且只能选择一个 ABI，当前选择了 {} 个",
                result.selected_android_abis.len()
            ),
        ));
    }
    let abi = result.selected_android_abis[0];
    let runtime_min_sdk_floor = if result.target_platform == RuntimePlatform::Android
        && result.engine.uses_wine_compatibility_runtime()
    {
        Some(abi.windows_runtime_min_sdk().ok_or_else(|| {
            PackageEditorError::invalid(
                "abi_not_for_windows_wine",
                "Windows 游戏 Android 直装当前只支持 arm64-v8a / armeabi-v7a，x86_64 不适用",
            )
        })?)
    } else {
        None
    };
    let (mut runtime_data, runtime_settings_had_input) = parse_runtime_settings(runtime_settings)?;
    let resolved_customization = result.customization.resolve(
        Path::new(&source.selected_game_path),
        result.engine,
        runtime_min_sdk_floor,
        result.engine.uses_wine_compatibility_runtime(),
    )?;
    if let Some(floor) = runtime_min_sdk_floor {
        if resolved_customization.android_package.min_sdk < floor {
            return Err(PackageEditorError::invalid(
                "min_sdk_below_wine_runtime",
                format!(
                    "{} Windows 运行时要求 minSdk 至少为 {floor}",
                    abi.native_abi()
                ),
            ));
        }
    }
    if runtime_data.virtual_controls_enabled
        && resolved_customization.virtual_control_profile.is_none()
    {
        return Err(PackageEditorError::invalid(
            "virtual_controls_profile_required",
            "启用虚拟按键时必须选择一个真实虚拟按键方案",
        ));
    }
    if let Some(profile) = resolved_customization.virtual_control_profile.as_ref() {
        apply_virtual_profile_to_runtime(&mut runtime_data, profile);
    }
    let wine_identity = if runtime_min_sdk_floor.is_some() {
        Some(apply_wine_identity(&mut runtime_data, abi)?)
    } else {
        None
    };
    Ok(ValidatedPackageEditor {
        source,
        start_file,
        target_plan,
        builder,
        selected_android_abi: abi,
        resolved_customization,
        runtime_data,
        wine_identity,
        runtime_settings_had_input,
    })
}

#[derive(Clone, Copy, Debug)]
struct PathSize {
    exists: bool,
    file_count: u64,
    total_bytes: u64,
}

fn path_size(path: &Path) -> PathSize {
    if fs::symlink_metadata(path).is_err() {
        return PathSize {
            exists: false,
            file_count: 0,
            total_bytes: 0,
        };
    }
    let mut result = PathSize {
        exists: true,
        file_count: 0,
        total_bytes: 0,
    };
    let mut stack = vec![path.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(metadata) = fs::symlink_metadata(&current) else {
            continue;
        };
        if metadata.is_dir() {
            if let Ok(entries) = fs::read_dir(&current) {
                for entry in entries.flatten() {
                    stack.push(entry.path());
                }
            }
        } else if metadata.is_file() {
            result.file_count += 1;
            result.total_bytes = result.total_bytes.saturating_add(metadata.len());
        }
    }
    result
}

struct SizeEvidence {
    source: PathSize,
    staging: PathSize,
    engine_path: PathBuf,
    engine: PathSize,
    full_engine: PathSize,
    abi_libs: PathSize,
    abi_matrix: Value,
    missing: String,
    summary: String,
}

fn collect_size_evidence(
    validated: &ValidatedPackageEditor,
    engine: GameEngineType,
    abi: AndroidAbi,
) -> PackageEditorResult<SizeEvidence> {
    let cwd = std::env::current_dir().map_err(|error| {
        PackageEditorError::invalid("io_error", format!("无法读取当前工作目录：{error}"))
    })?;
    let source = path_size(Path::new(&validated.source.selected_game_source_path));
    let staging = path_size(Path::new(&validated.source.selected_game_staging_path));
    let engine_path = cwd.join("assets").join("engines").join(engine.id());
    let engine_size = path_size(&engine_path);
    let full_engine_size = path_size(&cwd.join("assets").join("engines"));
    let abi_lib_path = cwd
        .join("android")
        .join("app")
        .join("src")
        .join("main")
        .join("jniLibs")
        .join(abi.native_abi());
    let abi_libs = path_size(&abi_lib_path);
    let abi_path_string = path_to_string(&abi_lib_path);
    let abi_matrix = json!([{
        "abi": abi.native_abi(),
        "path": abi_path_string,
        "exists": abi_libs.exists,
        "fileCount": abi_libs.file_count,
        "totalBytes": abi_libs.total_bytes,
    }]);
    let mut missing = Vec::new();
    if !engine_size.exists {
        missing.push("selected_engine_asset_dir_missing".to_owned());
    }
    if !abi_libs.exists {
        missing.push(format!(
            "selected_android_abi_libs_missing={}",
            abi.native_abi()
        ));
    }
    let missing = if missing.is_empty() {
        "none".to_owned()
    } else {
        missing.join(";")
    };
    let summary = format!(
        "source=filesystem-enumeration-selected-game-engine-assets-android-jniLibs \
         gameBytes={} engineBytes={} abiNativeLibBytes={} missing={} trimReason={}",
        source.total_bytes,
        engine_size.total_bytes,
        abi_libs.total_bytes,
        missing,
        PACKAGE_SIZE_TRIM_REASON
    );
    Ok(SizeEvidence {
        source,
        staging,
        engine_path,
        engine: engine_size,
        full_engine: full_engine_size,
        abi_libs,
        abi_matrix,
        missing,
        summary,
    })
}

#[derive(Clone, Copy, Debug)]
struct AndroidAbiStatus {
    abi: AndroidAbi,
    availability: &'static str,
    runtime: &'static str,
    note: &'static str,
}

impl AndroidAbiStatus {
    fn to_json(self) -> Value {
        json!({
            "abi": self.abi.native_abi(),
            "label": self.abi.label(),
            "family": self.abi.family(),
            "availability": self.availability,
            "runtime": self.runtime,
            "note": self.note,
        })
    }
}

fn android_abi_statuses(engine: GameEngineType) -> Vec<AndroidAbiStatus> {
    let build_slot = |abi, runtime, note| AndroidAbiStatus {
        abi,
        availability: "build_slot",
        runtime,
        note,
    };
    let available = |abi, runtime, note| AndroidAbiStatus {
        abi,
        availability: "available",
        runtime,
        note,
    };
    if engine == GameEngineType::Rpg {
        return AndroidAbi::ALL
            .into_iter()
            .map(|abi| {
                build_slot(
                    abi,
                    "inapp.easyrpg.native",
                    "In-app EasyRPG native runtime build slot; bridge APK is forbidden.",
                )
            })
            .collect();
    }
    if engine.uses_wine_compatibility_runtime() {
        return vec![
            build_slot(
                AndroidAbi::Arm64V8a,
                "native.wine.source",
                "Native Wine Android runtime build slot; source of truth is upstream Wine, not a third-party launcher fork.",
            ),
            build_slot(
                AndroidAbi::ArmeabiV7a,
                "native.wine.source",
                "Native Wine Android runtime build slot; no packaged Wine ABI artifact exists yet.",
            ),
            build_slot(
                AndroidAbi::X86_64,
                "launcher-owned-native-x64",
                "Native x86_64 direct build requires a prepared runtime bundle and project JNI directory; game launch verification is required.",
            ),
        ];
    }
    match engine {
        GameEngineType::Kr2 => vec![
            available(
                AndroidAbi::Arm64V8a,
                "native.krkr",
                "KRKR arm64-v8a direct-install launch has verification evidence.",
            ),
            build_slot(
                AndroidAbi::ArmeabiV7a,
                "native.krkr",
                "ARMv7 shell/native build slot exists; KRKR runtime asset verification is pending.",
            ),
            available(
                AndroidAbi::X86_64,
                "native.krkr",
                "KRKR x86_64 asset is available; launch verification is still pending.",
            ),
        ],
        GameEngineType::Ons => vec![
            available(
                AndroidAbi::Arm64V8a,
                "native.onscripter",
                "ONS arm64-v8a direct-install launch has verification evidence.",
            ),
            available(
                AndroidAbi::ArmeabiV7a,
                "native.onscripter",
                "ONS armeabi-v7a assets are available; launch verification is still pending.",
            ),
            available(
                AndroidAbi::X86_64,
                "native.onscripter",
                "ONS x86_64 assets are available; launch verification is still pending.",
            ),
        ],
        _ if engine.uses_android_web_runtime() => vec![
            available(
                AndroidAbi::Arm64V8a,
                "android.webview",
                "arm64-v8a WebView direct-install launch has verification evidence.",
            ),
            build_slot(
                AndroidAbi::ArmeabiV7a,
                "android.webview",
                "android-arm target exists; shell APK and launch verification are pending.",
            ),
            available(
                AndroidAbi::X86_64,
                "android.webview",
                "x86_64 Flutter shell asset is available; launch verification is pending.",
            ),
        ],
        _ => Vec::new(),
    }
}

fn abi_list(statuses: &[AndroidAbiStatus], availability: &str) -> Vec<&'static str> {
    statuses
        .iter()
        .filter(|status| status.availability == availability)
        .map(|status| status.abi.native_abi())
        .collect()
}

#[path = "package_editor_manifests.rs"]
mod manifests;
use manifests::{REQUIRED_SNAPSHOT_KEYS_TEXT, build_runtime_snapshot};
pub use manifests::{
    android_abi_availability_manifest_for, android_runtime_readiness_manifest_for,
};
#[derive(Clone, Debug)]
pub struct PreparedPackageRequest {
    pub file_name: String,
    pub manifest: Value,
}

impl PreparedPackageRequest {
    pub fn write_atomic(&self, output_root: &Path) -> PackageEditorResult<WrittenPackageRequest> {
        write_json_atomically(output_root, &self.file_name, &self.manifest)?;
        Ok(WrittenPackageRequest {
            request_path: output_root.join(&self.file_name),
            file_name: self.file_name.clone(),
            manifest: self.manifest.clone(),
        })
    }
}

#[derive(Clone, Debug)]
pub struct WrittenPackageRequest {
    pub request_path: PathBuf,
    pub file_name: String,
    pub manifest: Value,
}

impl WrittenPackageRequest {
    /// Writing a request only schedules real packaging work. No APK/EXE exists
    /// until the external packaging script reports and verifies its artifact.
    pub fn produced_artifact(&self) -> bool {
        false
    }
}

pub fn prepare_package_request_for_host<S: Serialize + ?Sized>(
    result: &PackageGameEditorResult,
    runtime_settings: &S,
    created_at: OffsetDateTime,
    host: PackageHost,
) -> PackageEditorResult<PreparedPackageRequest> {
    let validated = validate_package_editor_result(result, runtime_settings, host)?;
    let sizes = collect_size_evidence(&validated, result.engine, validated.selected_android_abi)?;
    let snapshot = build_runtime_snapshot(&validated, &sizes);
    let customization = &validated.resolved_customization;
    let utc = created_at.to_offset(UtcOffset::UTC);
    let mut created_at_text = utc.format(&Rfc3339).map_err(|error| {
        PackageEditorError::invalid("invalid_timestamp", format!("UTC 时间格式失败：{error}"))
    })?;
    if created_at_text.ends_with("+00:00") {
        created_at_text.truncate(created_at_text.len() - 6);
        created_at_text.push('Z');
    }
    let stamp = created_at_text.replace([':', '.'], "-");
    let file_name = format!(
        "{}-{}-{}.json",
        sanitize_file_name_component(&customization.game_title),
        result.engine.id(),
        stamp
    );
    let plan = &validated.target_plan;
    let abi = validated.selected_android_abi;
    let mut manifest = Map::new();
    manifest.insert("format".into(), json!(PACKAGE_REQUEST_FORMAT));
    manifest.insert("source".into(), json!(PACKAGE_REQUEST_SOURCE));
    manifest.insert("engine".into(), json!(result.engine.id()));
    manifest.insert("engineLabel".into(), json!(result.engine.label()));
    if let Some(variant) = result.runtime_variant {
        manifest.insert("runtimeVariant".into(), json!(variant.id()));
    }
    manifest.insert("requestedEngine".into(), json!(result.engine.id()));
    manifest.insert("selectedEngine".into(), json!(result.engine.id()));
    manifest.insert(
        "engineSelection".into(),
        json!(format!("engine_selection_explicit={}", result.engine.id())),
    );
    manifest.insert("autoDetectedEngine".into(), Value::Null);
    manifest.insert(
        "gamePath".into(),
        json!(validated.source.selected_game_path),
    );
    manifest.extend(validated.source.to_manifest_map());
    manifest.insert(
        "selectedGameSourceFileCount".into(),
        json!(sizes.source.file_count),
    );
    manifest.insert(
        "selectedGameSourceBytes".into(),
        json!(sizes.source.total_bytes),
    );
    manifest.insert(
        "selectedGameStagingFileCount".into(),
        json!(sizes.staging.file_count),
    );
    manifest.insert(
        "selectedGameStagingBytes".into(),
        json!(sizes.staging.total_bytes),
    );
    manifest.insert(
        "selectedEngineAssetPath".into(),
        json!(path_to_string(&sizes.engine_path)),
    );
    manifest.insert(
        "selectedEngineAssetFileCount".into(),
        json!(sizes.engine.file_count),
    );
    manifest.insert(
        "selectedEngineAssetBytes".into(),
        json!(sizes.engine.total_bytes),
    );
    manifest.insert(
        "fullEngineAssetFileCount".into(),
        json!(sizes.full_engine.file_count),
    );
    manifest.insert(
        "fullEngineAssetBytes".into(),
        json!(sizes.full_engine.total_bytes),
    );
    manifest.insert(
        "selectedAndroidAbiNativeLibFileCount".into(),
        json!(sizes.abi_libs.file_count),
    );
    manifest.insert(
        "selectedAndroidAbiNativeLibBytes".into(),
        json!(sizes.abi_libs.total_bytes),
    );
    manifest.insert(
        "selectedAndroidAbiNativeLibSizeMatrix".into(),
        sizes.abi_matrix.clone(),
    );
    manifest.insert(
        "runtimeGraphicsPackageSizeEvidenceSource".into(),
        json!(PACKAGE_SIZE_EVIDENCE_SOURCE),
    );
    manifest.insert(
        "runtimeGraphicsPackageSizeMissingEvidence".into(),
        json!(sizes.missing),
    );
    manifest.insert(
        "runtimeGraphicsPackageSizeTrimReason".into(),
        json!(PACKAGE_SIZE_TRIM_REASON),
    );
    manifest.insert(
        "runtimeGraphicsPackageSizeEvidenceSummary".into(),
        json!(sizes.summary),
    );
    manifest.insert("gameKind".into(), json!("directory"));
    manifest.insert("title".into(), json!(customization.game_title));
    manifest.extend(customization.to_manifest_map());
    manifest.insert("startFile".into(), json!(validated.start_file));
    manifest.insert("selectedStartFile".into(), json!(validated.start_file));
    manifest.insert("selectedStartFileSource".into(), json!("explicit"));
    manifest.insert("autoDetectStartFileAttempted".into(), json!(false));
    manifest.insert("firstStartFileCandidate".into(), Value::Null);
    manifest.insert("selectedStartFileCandidate".into(), Value::Null);
    manifest.insert("selectedDesktopExecTarget".into(), Value::Null);
    manifest.insert("selectedShortcutPath".into(), Value::Null);
    manifest.insert("selectedAndroidPackageFormat".into(), Value::Null);
    manifest.insert("selectedIosPackageFormat".into(), Value::Null);
    manifest.insert("selectedAppleBundleExecutable".into(), Value::Null);
    manifest.insert("selectedStartFileKind".into(), Value::Null);
    manifest.insert("selectedCandidatePlatforms".into(), json!([]));
    manifest.insert("selectedArchiveRoot".into(), Value::Null);
    manifest.insert("selectedArchiveRelativePath".into(), Value::Null);
    manifest.insert("launchEvidence".into(), Value::Null);
    manifest.insert("launchEvidenceEngineId".into(), Value::Null);
    manifest.insert("launchEvidenceLaunchEntry".into(), Value::Null);
    manifest.insert("launchEvidenceRoute".into(), Value::Null);
    manifest.insert("launchEvidenceConfidence".into(), Value::Null);
    manifest.insert("launchEvidenceBlocker".into(), Value::Null);
    manifest.insert("launchEvidenceSummary".into(), Value::Null);
    manifest.insert("createdAt".into(), json!(created_at_text));
    manifest.insert(
        "androidAbiAvailability".into(),
        android_abi_availability_manifest_for(result.engine),
    );
    manifest.insert(
        "directPackageTargetPlatform".into(),
        json!(plan.target_platform()),
    );
    manifest.insert(
        "directPackageTargetArtifact".into(),
        json!(plan.artifact_label),
    );
    manifest.insert("directPackageTargetAllowed".into(), json!(plan.allowed));
    manifest.insert("directPackageTargetAction".into(), json!(plan.action_label));
    manifest.insert("directPackageTargetReason".into(), json!(plan.reason));
    manifest.insert(
        "directPackageSelectedAndroidAbis".into(),
        json!([abi.native_abi()]),
    );
    manifest.insert(
        "directPackageSelectedAndroidAbiLabels".into(),
        json!([abi.label()]),
    );
    manifest.insert(
        "directPackageSelectedAndroidAbiSummary".into(),
        json!(abi.native_abi()),
    );
    manifest.insert("directPackageStableEdition".into(), json!("full-engine"));
    manifest.insert(
        "directPackageSlimEdition".into(),
        json!("selected-engine-flutter-app"),
    );
    manifest.insert("directPackageBridgePolicy".into(), json!("forbidden"));
    manifest.insert(
        "runtimeReadiness".into(),
        android_runtime_readiness_manifest_for(result.engine),
    );
    manifest.insert("runtimeSettingsSnapshot".into(), snapshot);
    manifest.insert("builder".into(), json!(validated.builder.script));
    manifest.insert("builderAction".into(), json!(validated.builder.action));
    manifest.insert("producedArtifact".into(), json!(false));
    Ok(PreparedPackageRequest {
        file_name,
        manifest: Value::Object(manifest),
    })
}

pub fn create_package_request_manifest<S: Serialize + ?Sized>(
    result: &PackageGameEditorResult,
    runtime_settings: &S,
    created_at: OffsetDateTime,
    host: PackageHost,
) -> PackageEditorResult<PreparedPackageRequest> {
    prepare_package_request_for_host(result, runtime_settings, created_at, host)
}

pub fn create_package_request(result: &PackageGameEditorResult) -> PackageEditorResult<Value> {
    create_package_request_with_settings(result, &result.runtime_settings)
}

pub fn create_package_request_with_settings<S: Serialize + ?Sized>(
    result: &PackageGameEditorResult,
    runtime_settings: &S,
) -> PackageEditorResult<Value> {
    prepare_package_request_for_host(
        result,
        runtime_settings,
        OffsetDateTime::now_utc(),
        PackageHost::current(),
    )
    .map(|prepared| prepared.manifest)
}

pub fn write_package_request(
    result: &PackageGameEditorResult,
    output_root: &Path,
) -> PackageEditorResult<WrittenPackageRequest> {
    write_package_request_with_settings(result, &result.runtime_settings, output_root)
}

pub fn write_package_request_with_settings<S: Serialize + ?Sized>(
    result: &PackageGameEditorResult,
    runtime_settings: &S,
    output_root: &Path,
) -> PackageEditorResult<WrittenPackageRequest> {
    write_package_request_at(
        result,
        runtime_settings,
        output_root,
        OffsetDateTime::now_utc(),
        PackageHost::current(),
    )
}

pub fn write_package_request_at<S: Serialize + ?Sized>(
    result: &PackageGameEditorResult,
    runtime_settings: &S,
    output_root: &Path,
    created_at: OffsetDateTime,
    host: PackageHost,
) -> PackageEditorResult<WrittenPackageRequest> {
    let prepared = prepare_package_request_for_host(result, runtime_settings, created_at, host)?;
    prepared.write_atomic(output_root)
}

fn write_json_atomically(
    output_root: &Path,
    file_name: &str,
    manifest: &Value,
) -> PackageEditorResult<()> {
    if output_root.exists() && !output_root.is_dir() {
        return Err(PackageEditorError::invalid(
            "invalid_output_root",
            format!("请求输出根路径不是目录：{}", output_root.display()),
        ));
    }
    fs::create_dir_all(output_root).map_err(|error| {
        PackageEditorError::invalid(
            "io_error",
            format!("无法创建请求输出目录 {}：{error}", output_root.display()),
        )
    })?;
    let destination = output_root.join(file_name);
    if destination.exists() {
        return Err(PackageEditorError::invalid(
            "request_already_exists",
            format!("请求文件已存在，拒绝覆盖：{}", destination.display()),
        ));
    }
    let bytes = serde_json::to_vec_pretty(manifest).map_err(|error| {
        PackageEditorError::invalid("serialize_error", format!("请求 JSON 序列化失败：{error}"))
    })?;
    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
    let nano = OffsetDateTime::now_utc()
        .unix_timestamp_nanos()
        .unsigned_abs();
    let temp_path = loop {
        let sequence = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = output_root.join(format!(
            ".{file_name}.{}.{nano}.{sequence}.tmp",
            std::process::id()
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut file) => {
                let write_result = file.write_all(&bytes).and_then(|_| file.sync_all());
                if let Err(error) = write_result {
                    let _ = fs::remove_file(&candidate);
                    return Err(PackageEditorError::invalid(
                        "io_error",
                        format!("写入临时请求文件失败：{error}"),
                    ));
                }
                drop(file);
                break candidate;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(PackageEditorError::invalid(
                    "io_error",
                    format!("创建临时请求文件失败：{error}"),
                ));
            }
        }
    };
    if let Err(error) = fs::rename(&temp_path, &destination) {
        let _ = fs::remove_file(&temp_path);
        if destination.exists() {
            return Err(PackageEditorError::invalid(
                "request_already_exists",
                format!("请求文件已存在，拒绝覆盖：{}", destination.display()),
            ));
        }
        return Err(PackageEditorError::invalid(
            "io_error",
            format!("原子写入请求文件失败：{error}"),
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "package_editor_tests.rs"]
mod tests;
