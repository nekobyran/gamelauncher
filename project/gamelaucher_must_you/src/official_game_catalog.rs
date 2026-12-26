//! Rust port of Flutter `OfficialGameCatalogService`.
//!
//! Source identity is presentation metadata only. Release versions, repository
//! details and download URLs come from the unauthenticated GitHub REST API;
//! failed sources remain visible as explicit errors instead of placeholder
//! releases. Asset classification uses generic filename evidence and never
//! selects launch or compatibility behaviour by game identity.

use std::{
    collections::HashMap,
    io::Read,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(25);
const MAXIMUM_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
const CACHE_TTL: Duration = Duration::from_secs(30 * 60);
const MAXIMUM_CONCURRENT_RESOLUTIONS: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfficialGameCategory {
    Platformer,
    Roguelike,
    #[default]
    Sandbox,
    Strategy,
    Simulation,
    Survival,
}

impl OfficialGameCategory {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Platformer => "platformer",
            Self::Roguelike => "roguelike",
            Self::Sandbox => "sandbox",
            Self::Strategy => "strategy",
            Self::Simulation => "simulation",
            Self::Survival => "survival",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Platformer => "平台跳跃",
            Self::Roguelike => "Roguelike",
            Self::Sandbox => "沙盒",
            Self::Strategy => "策略",
            Self::Simulation => "模拟",
            Self::Survival => "生存",
        }
    }

    pub fn from_id(id: Option<&str>) -> Self {
        match id {
            Some("platformer") => Self::Platformer,
            Some("roguelike") => Self::Roguelike,
            Some("strategy") => Self::Strategy,
            Some("simulation") => Self::Simulation,
            Some("survival") => Self::Survival,
            _ => Self::Sandbox,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfficialAssetPlatform {
    #[default]
    Windows,
    Linux,
    #[serde(rename = "macos")]
    Macos,
    Android,
    #[serde(rename = "ios")]
    Ios,
    #[serde(rename = "freebsd")]
    Freebsd,
    Source,
    Any,
}

impl OfficialAssetPlatform {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Macos => "macos",
            Self::Android => "android",
            Self::Ios => "ios",
            Self::Freebsd => "freebsd",
            Self::Source => "source",
            Self::Any => "any",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::Linux => "Linux",
            Self::Macos => "macOS",
            Self::Android => "Android",
            Self::Ios => "iOS",
            Self::Freebsd => "FreeBSD",
            Self::Source => "源码",
            Self::Any => "未标注平台",
        }
    }

    pub const fn declared_by_launcher(self) -> bool {
        matches!(
            self,
            Self::Windows | Self::Linux | Self::Macos | Self::Android
        )
    }

    pub fn from_id(id: Option<&str>) -> Self {
        match id {
            Some("windows") => Self::Windows,
            Some("linux") => Self::Linux,
            Some("macos") => Self::Macos,
            Some("android") => Self::Android,
            Some("ios") => Self::Ios,
            Some("freebsd") => Self::Freebsd,
            Some("source") => Self::Source,
            _ => Self::Any,
        }
    }

    const fn order(self) -> u8 {
        match self {
            Self::Windows => 0,
            Self::Linux => 1,
            Self::Macos => 2,
            Self::Android => 3,
            Self::Ios => 4,
            Self::Freebsd => 5,
            Self::Source => 6,
            Self::Any => 7,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfficialAssetArchitecture {
    #[serde(rename = "x86")]
    X86,
    #[serde(rename = "x64")]
    X64,
    #[serde(rename = "arm64")]
    Arm64,
    #[serde(rename = "armv7")]
    Armv7,
    Universal,
    #[default]
    Any,
}

impl OfficialAssetArchitecture {
    pub const fn id(self) -> &'static str {
        match self {
            Self::X86 => "x86",
            Self::X64 => "x64",
            Self::Arm64 => "arm64",
            Self::Armv7 => "armv7",
            Self::Universal => "universal",
            Self::Any => "any",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::X86 => "x86 (32-bit)",
            Self::X64 => "x86_64",
            Self::Arm64 => "ARM64 / arm64-v8a",
            Self::Armv7 => "ARMv7 / armeabi-v7a",
            Self::Universal => "通用",
            Self::Any => "未标注架构",
        }
    }

    pub fn from_id(id: Option<&str>) -> Self {
        match id {
            Some("x86") => Self::X86,
            Some("x64") => Self::X64,
            Some("arm64") => Self::Arm64,
            Some("armv7") => Self::Armv7,
            Some("universal") => Self::Universal,
            _ => Self::Any,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfficialAssetKind {
    #[serde(rename = "portable_archive")]
    PortableArchive,
    #[serde(rename = "appimage")]
    AppImage,
    #[serde(rename = "apk")]
    Apk,
    #[serde(rename = "dmg")]
    Dmg,
    #[serde(rename = "jar")]
    Jar,
    #[serde(rename = "flatpak")]
    Flatpak,
    #[serde(rename = "tar_archive")]
    TarArchive,
    Installer,
    #[serde(rename = "source_archive")]
    SourceArchive,
    Checksum,
    #[default]
    Metadata,
}

impl OfficialAssetKind {
    pub const fn id(self) -> &'static str {
        match self {
            Self::PortableArchive => "portable_archive",
            Self::AppImage => "appimage",
            Self::Apk => "apk",
            Self::Dmg => "dmg",
            Self::Jar => "jar",
            Self::Flatpak => "flatpak",
            Self::TarArchive => "tar_archive",
            Self::Installer => "installer",
            Self::SourceArchive => "source_archive",
            Self::Checksum => "checksum",
            Self::Metadata => "metadata",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::PortableArchive => "便携 ZIP 包",
            Self::AppImage => "AppImage",
            Self::Apk => "Android APK",
            Self::Dmg => "macOS DMG",
            Self::Jar => "Java JAR",
            Self::Flatpak => "Flatpak",
            Self::TarArchive => "tar 压缩包",
            Self::Installer => "安装程序",
            Self::SourceArchive => "源码包",
            Self::Checksum => "校验文件",
            Self::Metadata => "元数据文件",
        }
    }

    pub const fn is_portable_archive(self) -> bool {
        matches!(self, Self::PortableArchive)
    }

    pub const fn is_installable(self) -> bool {
        self.is_portable_archive()
    }

    pub const fn is_game_payload(self) -> bool {
        !matches!(self, Self::Checksum | Self::Metadata)
    }

    pub fn from_id(id: Option<&str>) -> Self {
        match id {
            Some("portable_archive") => Self::PortableArchive,
            Some("appimage") => Self::AppImage,
            Some("apk") => Self::Apk,
            Some("dmg") => Self::Dmg,
            Some("jar") => Self::Jar,
            Some("flatpak") => Self::Flatpak,
            Some("tar_archive") => Self::TarArchive,
            Some("installer") => Self::Installer,
            Some("source_archive") => Self::SourceArchive,
            Some("checksum") => Self::Checksum,
            _ => Self::Metadata,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfficialHostRequirement {
    pub platform: OfficialAssetPlatform,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfficialGameSource {
    pub id: String,
    pub title: String,
    pub owner: String,
    pub repository: String,
    pub summary: String,
    pub homepage: String,
    pub category: OfficialGameCategory,
    pub host_requirements: Vec<OfficialHostRequirement>,
    pub preferred_platforms: Vec<OfficialAssetPlatform>,
}

impl OfficialGameSource {
    fn new(
        id: &str,
        title: &str,
        owner: &str,
        repository: &str,
        summary: &str,
        homepage: &str,
        category: OfficialGameCategory,
        host_requirements: Vec<OfficialHostRequirement>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            owner: owner.into(),
            repository: repository.into(),
            summary: summary.into(),
            homepage: homepage.into(),
            category,
            host_requirements,
            preferred_platforms: vec![
                OfficialAssetPlatform::Windows,
                OfficialAssetPlatform::Linux,
                OfficialAssetPlatform::Macos,
                OfficialAssetPlatform::Android,
            ],
        }
    }

    pub fn slug(&self) -> String {
        format!("{}/{}", self.owner, self.repository)
    }

    pub fn repository_uri(&self) -> String {
        format!("https://github.com/{}", self.slug())
    }

    pub fn releases_page_uri(&self) -> String {
        format!("https://github.com/{}/releases", self.slug())
    }

    pub fn releases_api_url(&self) -> String {
        format!(
            "https://api.github.com/repos/{}/releases/latest",
            self.slug()
        )
    }

    pub fn repository_api_url(&self) -> String {
        format!("https://api.github.com/repos/{}", self.slug())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfficialGameAsset {
    pub name: String,
    pub download_url: Url,
    pub size_bytes: u64,
    pub platform: OfficialAssetPlatform,
    pub architecture: OfficialAssetArchitecture,
    pub kind: OfficialAssetKind,
    pub usable: bool,
    pub unusable_reason: Option<String>,
    pub install_strategy_note: Option<String>,
}

impl OfficialGameAsset {
    pub fn installable_by_launcher(&self) -> bool {
        self.usable
            && self.kind.is_installable()
            && matches!(
                self.platform,
                OfficialAssetPlatform::Windows
                    | OfficialAssetPlatform::Linux
                    | OfficialAssetPlatform::Macos
            )
    }

    pub fn size_label(&self) -> String {
        format_bytes(self.size_bytes)
    }
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "未知大小".into();
    }
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if value >= 100.0 || unit == 0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfficialGameRelease {
    pub source_id: String,
    pub tag: String,
    pub name: Option<String>,
    pub published_at: Option<String>,
    pub release_uri: String,
    pub prerelease: bool,
    pub notes_summary: String,
    pub assets: Vec<OfficialGameAsset>,
}

impl OfficialGameRelease {
    pub fn usable_assets(&self) -> impl Iterator<Item = &OfficialGameAsset> {
        self.assets.iter().filter(|asset| asset.usable)
    }

    pub fn installable_assets(&self) -> impl Iterator<Item = &OfficialGameAsset> {
        self.assets
            .iter()
            .filter(|asset| asset.installable_by_launcher())
    }

    pub fn display_version(&self) -> String {
        match self.name.as_deref().filter(|name| !name.is_empty()) {
            Some(name) => format!("{} · {name}", self.tag),
            None => self.tag.clone(),
        }
    }

    pub fn published_label(&self) -> String {
        let Some(raw) = self.published_at.as_deref() else {
            return "未标注".into();
        };
        let Ok(parsed) =
            time::OffsetDateTime::parse(raw, &time::format_description::well_known::Rfc3339)
        else {
            return raw.to_owned();
        };
        let offset = time::UtcOffset::current_local_offset().unwrap_or(parsed.offset());
        let local = parsed.to_offset(offset);
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.000",
            local.year(),
            u8::from(local.month()),
            local.day(),
            local.hour(),
            local.minute(),
            local.second()
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OfficialGameSourceInfo {
    pub license_spdx_id: Option<String>,
    pub description: Option<String>,
    pub homepage: Option<String>,
    pub stars: i64,
    pub default_branch: Option<String>,
    pub archived: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfficialGameEntry {
    pub source: OfficialGameSource,
    pub release: Option<OfficialGameRelease>,
    pub release_error: Option<String>,
    pub repository_info: Option<OfficialGameSourceInfo>,
}

impl OfficialGameEntry {
    pub fn usable_assets(&self) -> Vec<&OfficialGameAsset> {
        self.release
            .as_ref()
            .map(|release| release.usable_assets().collect())
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfficialGameDetail {
    pub source: OfficialGameSource,
    pub generated_at: time::OffsetDateTime,
    pub release: Option<OfficialGameRelease>,
    pub release_error: Option<String>,
    pub repository_info: Option<OfficialGameSourceInfo>,
}

impl OfficialGameDetail {
    pub fn has_release(&self) -> bool {
        self.release.is_some()
    }

    pub fn failed(&self) -> bool {
        self.release_error.is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfficialGameCatalogError {
    pub code: String,
    pub message: String,
    pub source_id: Option<String>,
    pub retryable: bool,
}

impl OfficialGameCatalogError {
    pub fn new(
        code: impl Into<String>,
        message: impl Into<String>,
        source_id: Option<&str>,
        retryable: bool,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            source_id: source_id.map(str::to_owned),
            retryable,
        }
    }
}

pub struct OfficialGameAssetClassifier;

impl OfficialGameAssetClassifier {
    pub fn classify(name: &str, download_url: Url, size_bytes: u64) -> OfficialGameAsset {
        let lower = name.to_ascii_lowercase();
        let kind = Self::kind_of(&lower);
        let platform = Self::platform_of(&lower, kind);
        let architecture = Self::architecture_of(&lower, kind);
        let unusable_reason = Self::unusable_reason(kind, platform, &download_url);
        let install_strategy_note =
            Self::install_strategy_note(kind, platform, unusable_reason.is_none());
        OfficialGameAsset {
            name: name.to_owned(),
            download_url,
            size_bytes,
            platform,
            architecture,
            kind,
            usable: unusable_reason.is_none(),
            unusable_reason,
            install_strategy_note,
        }
    }

    fn kind_of(lower: &str) -> OfficialAssetKind {
        if lower.ends_with(".sha256")
            || lower.ends_with(".sha256sum")
            || lower.ends_with(".sha256sums.txt")
            || lower.ends_with(".sha256sums")
            || lower.ends_with(".sig")
            || lower.ends_with(".asc")
            || lower.ends_with(".md5")
            || lower.contains("sha256sums")
        {
            return OfficialAssetKind::Checksum;
        }
        if lower.ends_with(".json")
            || lower.ends_with(".yml")
            || lower.ends_with(".yaml")
            || (lower.ends_with(".txt") && !lower.ends_with(".tar.txt"))
        {
            return OfficialAssetKind::Metadata;
        }
        if lower.ends_with(".tar.gz")
            || lower.ends_with(".tgz")
            || lower.ends_with(".tar.xz")
            || lower.ends_with(".tar.bz2")
            || lower.ends_with(".tar.zst")
            || lower.ends_with(".txz")
        {
            return if Self::looks_like_source(lower) {
                OfficialAssetKind::SourceArchive
            } else {
                OfficialAssetKind::TarArchive
            };
        }
        if lower.ends_with(".zip") {
            return if Self::looks_like_source(lower) {
                OfficialAssetKind::SourceArchive
            } else {
                OfficialAssetKind::PortableArchive
            };
        }
        if lower.ends_with(".appimage") {
            return OfficialAssetKind::AppImage;
        }
        if lower.ends_with(".flatpak") {
            return OfficialAssetKind::Flatpak;
        }
        if lower.ends_with(".apk") || lower.ends_with(".aab") {
            return OfficialAssetKind::Apk;
        }
        if lower.ends_with(".dmg") || lower.ends_with(".pkg") {
            return OfficialAssetKind::Dmg;
        }
        if lower.ends_with(".jar") {
            return OfficialAssetKind::Jar;
        }
        if lower.ends_with(".exe")
            || lower.ends_with(".msi")
            || lower.ends_with(".deb")
            || lower.ends_with(".rpm")
            || lower.ends_with(".run")
            || lower.ends_with(".sh")
        {
            return if Self::looks_like_source(lower) {
                OfficialAssetKind::SourceArchive
            } else {
                OfficialAssetKind::Installer
            };
        }
        OfficialAssetKind::Metadata
    }

    fn looks_like_source(lower: &str) -> bool {
        lower.contains("source")
            || lower.contains("src")
            || lower.contains("sourcecode")
            || lower.contains("-source-")
    }

    fn platform_of(lower: &str, kind: OfficialAssetKind) -> OfficialAssetPlatform {
        if lower.contains("freebsd") {
            return OfficialAssetPlatform::Freebsd;
        }
        if lower.contains("darwin")
            || lower.contains("macos")
            || lower.contains("osx")
            || lower.contains("_mac")
            || lower.contains("-mac.")
        {
            return OfficialAssetPlatform::Macos;
        }
        if kind == OfficialAssetKind::Dmg {
            return OfficialAssetPlatform::Macos;
        }
        if kind == OfficialAssetKind::AppImage
            || kind == OfficialAssetKind::Flatpak
            || lower.contains("linux")
            || lower.contains("appimage")
        {
            return OfficialAssetPlatform::Linux;
        }
        if lower.contains("android") || kind == OfficialAssetKind::Apk {
            return OfficialAssetPlatform::Android;
        }
        if lower.contains("ios") || lower.contains("iphoneos") {
            return OfficialAssetPlatform::Ios;
        }
        if lower.contains("win32")
            || lower.contains("win64")
            || lower.contains("windows")
            || lower.contains("win-")
            || lower.contains("-win.")
            || lower.contains("_win")
            || lower.contains("msvc")
            || lower.contains("mingw")
        {
            return OfficialAssetPlatform::Windows;
        }
        if kind == OfficialAssetKind::Installer {
            return OfficialAssetPlatform::Windows;
        }
        if kind == OfficialAssetKind::SourceArchive {
            return OfficialAssetPlatform::Source;
        }
        OfficialAssetPlatform::Any
    }

    fn architecture_of(lower: &str, kind: OfficialAssetKind) -> OfficialAssetArchitecture {
        if lower.contains("arm64-v8a") || lower.contains("arm64") || lower.contains("aarch64") {
            return OfficialAssetArchitecture::Arm64;
        }
        if lower.contains("armeabi-v7a")
            || lower.contains("armv7")
            || lower.contains("armeabi")
            || lower.contains("armhf")
        {
            return OfficialAssetArchitecture::Armv7;
        }
        if lower.contains("universal") || lower.contains("fat") {
            return OfficialAssetArchitecture::Universal;
        }
        if lower.contains("x86_64")
            || lower.contains("x86-64")
            || lower.contains("amd64")
            || lower.contains("x64")
            || lower.contains("win64")
            || lower.contains("_64")
            || lower.contains("-64")
        {
            return OfficialAssetArchitecture::X64;
        }
        if lower.contains("x86")
            || lower.contains("i686")
            || lower.contains("i386")
            || lower.contains("win32")
            || lower.contains("x32")
            || lower.contains("-x32")
        {
            return OfficialAssetArchitecture::X86;
        }
        let _ = kind;
        OfficialAssetArchitecture::Any
    }

    fn unusable_reason(
        kind: OfficialAssetKind,
        platform: OfficialAssetPlatform,
        download_url: &Url,
    ) -> Option<String> {
        if !kind.is_game_payload() {
            return Some(format!(
                "该文件不是游戏载荷（{}），仅作为发布元数据展示。",
                kind.label()
            ));
        }
        if kind == OfficialAssetKind::SourceArchive {
            return Some("这是源码包，必须自行编译后才能运行。".into());
        }
        if platform == OfficialAssetPlatform::Freebsd {
            return Some("FreeBSD 不在 GameLauncher 声明的平台范围内。".into());
        }
        if platform == OfficialAssetPlatform::Ios {
            return Some("iOS 需要 App Store 或 TestFlight 分发，不能由启动器直接导入。".into());
        }
        if platform == OfficialAssetPlatform::Any
            && matches!(
                kind,
                OfficialAssetKind::PortableArchive | OfficialAssetKind::TarArchive
            )
        {
            return Some("该压缩包没有标注目标平台，无法确定宿主兼容性。".into());
        }
        if download_url.scheme() != "https" || download_url.host_str().is_none_or(str::is_empty) {
            return Some("下载地址不是有效的 HTTPS 官方地址。".into());
        }
        None
    }

    fn install_strategy_note(
        kind: OfficialAssetKind,
        platform: OfficialAssetPlatform,
        usable: bool,
    ) -> Option<String> {
        if !usable {
            return None;
        }
        let note = match kind {
            OfficialAssetKind::PortableArchive => {
                if matches!(
                    platform,
                    OfficialAssetPlatform::Windows
                        | OfficialAssetPlatform::Linux
                        | OfficialAssetPlatform::Macos
                ) {
                    "启动器将下载官方构件、解压归档、识别引擎并导入游戏库。"
                } else {
                    "仅提供官方下载；请在目标平台手动解压。"
                }
            }
            OfficialAssetKind::AppImage => "仅提供官方下载；Linux 上需自行授予可执行权限后运行。",
            OfficialAssetKind::Flatpak => "仅提供官方下载；需通过系统 flatpak 安装。",
            OfficialAssetKind::Apk => {
                "仅提供官方下载；需由 Android 系统包安装器安装，启动器不代装。"
            }
            OfficialAssetKind::Dmg => "仅提供官方下载；需在 macOS 上手动安装。",
            OfficialAssetKind::Jar => "仅提供官方下载；需要宿主已安装 Java 运行时。",
            OfficialAssetKind::TarArchive => {
                "仅提供官方下载；当前导入器只支持 ZIP，请手动解压后再添加。"
            }
            OfficialAssetKind::Installer => "仅提供官方下载；这是安装程序，启动器不会静默执行。",
            OfficialAssetKind::SourceArchive
            | OfficialAssetKind::Checksum
            | OfficialAssetKind::Metadata => return None,
        };
        Some(note.into())
    }
}

pub struct OfficialGameReleaseParser;

impl OfficialGameReleaseParser {
    pub fn parse_release(
        source: &OfficialGameSource,
        payload: &Value,
    ) -> Result<OfficialGameRelease, OfficialGameCatalogError> {
        let Some(payload) = payload.as_object() else {
            return Err(OfficialGameCatalogError::new(
                "response_invalid",
                "GitHub 发布信息不是 JSON 对象。",
                None,
                false,
            ));
        };
        let Some(tag) = payload.get("tag_name").and_then(Value::as_str) else {
            return Err(OfficialGameCatalogError::new(
                "response_invalid",
                format!("{} 的发布信息缺少 tag_name。", source.slug()),
                Some(&source.id),
                false,
            ));
        };
        if tag.is_empty() {
            return Err(OfficialGameCatalogError::new(
                "response_invalid",
                format!("{} 的发布信息缺少 tag_name。", source.slug()),
                Some(&source.id),
                false,
            ));
        }
        let mut assets = Vec::new();
        if let Some(items) = payload.get("assets").and_then(Value::as_array) {
            for raw in items {
                let Some(raw) = raw.as_object() else {
                    continue;
                };
                let Some(name) = raw.get("name").and_then(Value::as_str) else {
                    continue;
                };
                let Some(url) = raw.get("browser_download_url").and_then(Value::as_str) else {
                    continue;
                };
                if name.is_empty() || url.is_empty() {
                    continue;
                }
                let Ok(uri) = Url::parse(url) else {
                    continue;
                };
                let size = raw
                    .get("size")
                    .and_then(Value::as_u64)
                    .or_else(|| {
                        raw.get("size")
                            .and_then(Value::as_f64)
                            .filter(|value| *value >= 0.0)
                            .map(|value| value as u64)
                    })
                    .unwrap_or(0);
                assets.push(OfficialGameAssetClassifier::classify(name, uri, size));
            }
        }
        assets.sort_by(|left, right| {
            left.platform
                .order()
                .cmp(&right.platform.order())
                .then_with(|| {
                    left.name
                        .to_ascii_lowercase()
                        .cmp(&right.name.to_ascii_lowercase())
                })
        });
        let release_uri = payload
            .get("html_url")
            .and_then(Value::as_str)
            .and_then(|raw| Url::parse(raw).ok())
            .map(|uri| uri.to_string())
            .unwrap_or_else(|| source.releases_page_uri());
        Ok(OfficialGameRelease {
            source_id: source.id.clone(),
            tag: tag.to_owned(),
            name: payload
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_owned),
            published_at: payload
                .get("published_at")
                .and_then(Value::as_str)
                .map(str::to_owned),
            release_uri,
            prerelease: payload.get("prerelease").and_then(Value::as_bool) == Some(true),
            notes_summary: summarize_notes(payload.get("body").and_then(Value::as_str)),
            assets,
        })
    }

    pub fn parse_repository_info(payload: &Value) -> OfficialGameSourceInfo {
        let Some(payload) = payload.as_object() else {
            return OfficialGameSourceInfo::default();
        };
        let license_spdx_id = payload
            .get("license")
            .and_then(Value::as_object)
            .and_then(|license| license.get("spdx_id"))
            .and_then(Value::as_str)
            .filter(|value| *value != "NOASSERTION")
            .map(str::to_owned);
        OfficialGameSourceInfo {
            license_spdx_id,
            description: payload
                .get("description")
                .and_then(Value::as_str)
                .map(str::to_owned),
            homepage: payload
                .get("homepage")
                .and_then(Value::as_str)
                .map(str::to_owned),
            stars: payload
                .get("stargazers_count")
                .and_then(Value::as_i64)
                .or_else(|| {
                    payload
                        .get("stargazers_count")
                        .and_then(Value::as_f64)
                        .map(|value| value as i64)
                })
                .unwrap_or(0),
            default_branch: payload
                .get("default_branch")
                .and_then(Value::as_str)
                .map(str::to_owned),
            archived: payload.get("archived").and_then(Value::as_bool) == Some(true),
        }
    }
}

fn summarize_notes(body: Option<&str>) -> String {
    let Some(body) = body else {
        return String::new();
    };
    let collapsed = body
        .replace("\r\n", "\n")
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    if collapsed.chars().count() <= 600 {
        return collapsed;
    }
    let mut shortened: String = collapsed.chars().take(600).collect();
    shortened.push('…');
    shortened
}

pub trait OfficialGameReleaseTransport: Send + Sync {
    fn fetch_repository_info(
        &self,
        source: &OfficialGameSource,
    ) -> Result<OfficialGameSourceInfo, OfficialGameCatalogError>;

    fn fetch_latest_release(
        &self,
        source: &OfficialGameSource,
    ) -> Result<Option<OfficialGameRelease>, OfficialGameCatalogError>;
}

pub struct GitHubOfficialGameReleaseTransport {
    agent: ureq::Agent,
    user_agent: String,
    maximum_response_bytes: usize,
}

impl GitHubOfficialGameReleaseTransport {
    pub fn new() -> Self {
        Self {
            agent: ureq::AgentBuilder::new().timeout(REQUEST_TIMEOUT).build(),
            user_agent: "GameLauncher-OfficialGames/1.0".into(),
            maximum_response_bytes: MAXIMUM_RESPONSE_BYTES,
        }
    }

    fn get_json(
        &self,
        raw_uri: &str,
        source: &OfficialGameSource,
        not_found_code: &str,
        not_found_message: String,
    ) -> Result<Value, OfficialGameCatalogError> {
        let uri = Url::parse(raw_uri).map_err(|_| {
            OfficialGameCatalogError::new(
                "source_unknown",
                format!("官方接口必须是 HTTPS：{raw_uri}"),
                Some(&source.id),
                false,
            )
        })?;
        if uri.scheme() != "https" {
            return Err(OfficialGameCatalogError::new(
                "source_unknown",
                format!("官方接口必须是 HTTPS：{uri}"),
                Some(&source.id),
                false,
            ));
        }
        let response = match self
            .agent
            .get(uri.as_str())
            .set("Accept", "application/vnd.github+json")
            .set("User-Agent", &self.user_agent)
            .set("X-GitHub-Api-Version", "2022-11-28")
            .call()
        {
            Ok(response) => response,
            Err(ureq::Error::Status(_, response)) => response,
            Err(ureq::Error::Transport(error)) => {
                return Err(OfficialGameCatalogError::new(
                    "github_unavailable",
                    format!("无法连接 {}：{error}", uri.host_str().unwrap_or("GitHub")),
                    Some(&source.id),
                    true,
                ));
            }
        };
        let status = response.status();
        let remaining = response.header("x-ratelimit-remaining").map(str::to_owned);
        let mut bytes = Vec::new();
        response
            .into_reader()
            .take((self.maximum_response_bytes + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|error| {
                OfficialGameCatalogError::new(
                    "github_unavailable",
                    format!("请求 {} 失败：{error}", uri.host_str().unwrap_or("GitHub")),
                    Some(&source.id),
                    true,
                )
            })?;
        if bytes.len() > self.maximum_response_bytes {
            return Err(OfficialGameCatalogError::new(
                "response_invalid",
                "GitHub 响应超过允许的大小上限。",
                Some(&source.id),
                false,
            ));
        }
        if status == 404 {
            return Err(OfficialGameCatalogError::new(
                not_found_code,
                not_found_message,
                Some(&source.id),
                false,
            ));
        }
        if status == 403 || status == 429 {
            let limited = remaining.as_deref() == Some("0") || status == 429;
            return Err(OfficialGameCatalogError::new(
                if limited {
                    "github_rate_limited"
                } else {
                    "github_unavailable"
                },
                if limited {
                    "GitHub 未认证接口的速率限制已用尽，请稍后重试。"
                } else {
                    return Err(OfficialGameCatalogError::new(
                        "github_unavailable",
                        format!("GitHub 拒绝了请求（HTTP {status}）。"),
                        Some(&source.id),
                        true,
                    ));
                },
                Some(&source.id),
                true,
            ));
        }
        if status != 200 {
            return Err(OfficialGameCatalogError::new(
                "github_unavailable",
                format!("GitHub 返回 HTTP {status}。"),
                Some(&source.id),
                true,
            ));
        }
        let value: Value = serde_json::from_slice(&bytes).map_err(|error| {
            OfficialGameCatalogError::new(
                "response_invalid",
                format!("{} 的官方响应无法解析：{error}", source.slug()),
                Some(&source.id),
                false,
            )
        })?;
        if !value.is_object() {
            return Err(OfficialGameCatalogError::new(
                "response_invalid",
                format!(
                    "{} 的官方响应无法解析：root is not a JSON object",
                    source.slug()
                ),
                Some(&source.id),
                false,
            ));
        }
        Ok(value)
    }
}

impl Default for GitHubOfficialGameReleaseTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl OfficialGameReleaseTransport for GitHubOfficialGameReleaseTransport {
    fn fetch_repository_info(
        &self,
        source: &OfficialGameSource,
    ) -> Result<OfficialGameSourceInfo, OfficialGameCatalogError> {
        let payload = self.get_json(
            &source.repository_api_url(),
            source,
            "source_unknown",
            format!("官方仓库 {} 不存在或不可访问。", source.slug()),
        )?;
        Ok(OfficialGameReleaseParser::parse_repository_info(&payload))
    }

    fn fetch_latest_release(
        &self,
        source: &OfficialGameSource,
    ) -> Result<Option<OfficialGameRelease>, OfficialGameCatalogError> {
        match self.get_json(
            &source.releases_api_url(),
            source,
            "release_not_found",
            format!("{} 尚未发布正式 Release。", source.slug()),
        ) {
            Ok(payload) => OfficialGameReleaseParser::parse_release(source, &payload).map(Some),
            Err(error) if error.code == "release_not_found" => Ok(None),
            Err(error) => Err(error),
        }
    }
}

#[derive(Default)]
struct CatalogCache {
    releases: HashMap<String, CachedRelease>,
    repositories: HashMap<String, Option<OfficialGameSourceInfo>>,
}

struct CachedRelease {
    cached_at: Instant,
    release: Option<OfficialGameRelease>,
    error: Option<String>,
}

pub struct OfficialGameCatalogService {
    transport: Arc<dyn OfficialGameReleaseTransport>,
    cache: Mutex<CatalogCache>,
    cache_ttl: Duration,
    maximum_concurrent_resolutions: usize,
    sources: Vec<OfficialGameSource>,
}

impl OfficialGameCatalogService {
    pub fn new() -> Self {
        Self {
            transport: Arc::new(GitHubOfficialGameReleaseTransport::new()),
            cache: Mutex::new(CatalogCache::default()),
            cache_ttl: CACHE_TTL,
            maximum_concurrent_resolutions: MAXIMUM_CONCURRENT_RESOLUTIONS,
            sources: Self::default_sources(),
        }
    }

    pub fn with_transport(
        transport: Arc<dyn OfficialGameReleaseTransport>,
        sources: Vec<OfficialGameSource>,
    ) -> Self {
        Self {
            transport,
            cache: Mutex::new(CatalogCache::default()),
            cache_ttl: CACHE_TTL,
            maximum_concurrent_resolutions: MAXIMUM_CONCURRENT_RESOLUTIONS,
            sources,
        }
    }

    pub fn with_maximum_concurrent_resolutions(mut self, maximum: usize) -> Self {
        self.maximum_concurrent_resolutions = maximum.max(1);
        self
    }

    pub fn default_sources() -> Vec<OfficialGameSource> {
        vec![
            OfficialGameSource::new(
                "supertux",
                "SuperTux",
                "SuperTux",
                "supertux",
                "开源平台跳跃游戏，官方发布 Windows/Linux/macOS/Android 构建。",
                "https://supertux.org",
                OfficialGameCategory::Platformer,
                vec![],
            ),
            OfficialGameSource::new(
                "shattered-pixel-dungeon",
                "Shattered Pixel Dungeon",
                "00-Evan",
                "shattered-pixel-dungeon",
                "开源 Roguelike，官方发布 Android APK 与桌面 ZIP。",
                "https://shatteredpixel.com/shatteredpd/",
                OfficialGameCategory::Roguelike,
                vec![],
            ),
            OfficialGameSource::new(
                "endless-sky",
                "Endless Sky",
                "endless-sky",
                "endless-sky",
                "开源太空探索与贸易游戏，官方发布 Windows/Linux/macOS 构建。",
                "https://endless-sky.github.io/",
                OfficialGameCategory::Simulation,
                vec![],
            ),
            OfficialGameSource::new(
                "warzone-2100",
                "Warzone 2100",
                "Warzone2100",
                "warzone2100",
                "开源即时战略游戏，官方发布 Windows、Linux 和 macOS 构建。",
                "https://wz2100.net/",
                OfficialGameCategory::Strategy,
                vec![],
            ),
            OfficialGameSource::new(
                "luanti",
                "Luanti",
                "luanti-org",
                "luanti",
                "开源体素沙盒引擎，官方发布 Windows/macOS/Android 构建。",
                "https://www.luanti.org/",
                OfficialGameCategory::Sandbox,
                vec![OfficialHostRequirement {
                    platform: OfficialAssetPlatform::Any,
                    detail: "引擎本体不含游戏内容；首次启动后需从 ContentDB 安装一个游戏包才能开始游玩。".into(),
                }],
            ),
            OfficialGameSource::new(
                "openrct2",
                "OpenRCT2",
                "OpenRCT2",
                "OpenRCT2",
                "《RollerCoaster Tycoon 2》的开源重制引擎，官方发布多平台构建。",
                "https://openrct2.io",
                OfficialGameCategory::Strategy,
                vec![OfficialHostRequirement {
                    platform: OfficialAssetPlatform::Any,
                    detail: "需要用户自备原版《RollerCoaster Tycoon 2》游戏文件；本仓库只提供引擎本体。".into(),
                }],
            ),
            OfficialGameSource::new(
                "cataclysm-dda",
                "Cataclysm: Dark Days Ahead",
                "CleverRaven",
                "Cataclysm-DDA",
                "开源末日生存 Roguelike，官方发布 Windows/Linux/macOS/Android 构建。",
                "http://cataclysmdda.org",
                OfficialGameCategory::Survival,
                vec![],
            ),
        ]
    }

    pub fn sources(&self) -> &[OfficialGameSource] {
        &self.sources
    }

    pub fn source_by_id(&self, id: &str) -> Option<&OfficialGameSource> {
        self.sources.iter().find(|source| source.id == id)
    }

    pub fn search(
        &self,
        query: &str,
        refresh: bool,
        limit: usize,
    ) -> Result<Vec<OfficialGameEntry>, OfficialGameCatalogError> {
        let normalized = query.trim().to_ascii_lowercase();
        let matched: Vec<_> = self
            .sources
            .iter()
            .filter(|source| Self::matches(source, &normalized))
            .take(limit)
            .cloned()
            .collect();
        if matched.is_empty() {
            return Ok(Vec::new());
        }
        let mut entries = Vec::with_capacity(matched.len());
        for chunk in matched.chunks(self.maximum_concurrent_resolutions.max(1)) {
            let resolved: Vec<OfficialGameEntry> = thread::scope(|scope| {
                let handles: Vec<_> = chunk
                    .iter()
                    .cloned()
                    .map(|source| scope.spawn(move || self.resolve_entry(&source, refresh)))
                    .collect();
                handles
                    .into_iter()
                    .map(|handle| handle.join().expect("catalogue worker must not panic"))
                    .collect()
            });
            entries.extend(resolved);
        }
        Ok(entries)
    }

    pub fn detail(
        &self,
        source_id: &str,
        refresh: bool,
    ) -> Result<OfficialGameDetail, OfficialGameCatalogError> {
        let source = self.source_by_id(source_id).cloned().ok_or_else(|| {
            OfficialGameCatalogError::new(
                "source_unknown",
                format!("目录中没有官方来源 {source_id}。"),
                Some(source_id),
                false,
            )
        })?;
        let entry = self.resolve_entry(&source, refresh);
        Ok(OfficialGameDetail {
            source,
            generated_at: time::OffsetDateTime::now_utc(),
            release: entry.release,
            release_error: entry.release_error,
            repository_info: entry.repository_info,
        })
    }

    fn resolve_entry(&self, source: &OfficialGameSource, refresh: bool) -> OfficialGameEntry {
        let mut release = None;
        let mut error = None;
        match self.resolve_release(source, refresh) {
            Ok(value) => release = value,
            Err(failure) => {
                error = Some(failure.code.clone());
                let mut cache = self.cache.lock().expect("catalogue cache lock");
                cache.releases.insert(
                    source.id.clone(),
                    CachedRelease {
                        cached_at: Instant::now(),
                        release: None,
                        error: Some(failure.code),
                    },
                );
            }
        }
        let repository_info = self.resolve_repository_info(source, refresh);
        OfficialGameEntry {
            source: source.clone(),
            release,
            release_error: error,
            repository_info,
        }
    }

    fn resolve_release(
        &self,
        source: &OfficialGameSource,
        refresh: bool,
    ) -> Result<Option<OfficialGameRelease>, OfficialGameCatalogError> {
        if !refresh {
            let cache = self.cache.lock().expect("catalogue cache lock");
            if let Some(entry) = cache.releases.get(&source.id)
                && entry.error.is_none()
                && entry.cached_at.elapsed() < self.cache_ttl
            {
                return Ok(entry.release.clone());
            }
        }
        let release = self.transport.fetch_latest_release(source)?;
        let mut cache = self.cache.lock().expect("catalogue cache lock");
        cache.releases.insert(
            source.id.clone(),
            CachedRelease {
                cached_at: Instant::now(),
                release: release.clone(),
                error: None,
            },
        );
        Ok(release)
    }

    fn resolve_repository_info(
        &self,
        source: &OfficialGameSource,
        refresh: bool,
    ) -> Option<OfficialGameSourceInfo> {
        if !refresh {
            let cache = self.cache.lock().expect("catalogue cache lock");
            if let Some(info) = cache.repositories.get(&source.id) {
                return info.clone();
            }
        }
        let info = self.transport.fetch_repository_info(source).ok();
        let mut cache = self.cache.lock().expect("catalogue cache lock");
        cache.repositories.insert(source.id.clone(), info.clone());
        info
    }

    fn matches(source: &OfficialGameSource, query: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        let haystack = [
            source.id.as_str(),
            source.title.as_str(),
            source.owner.as_str(),
            source.repository.as_str(),
            source.summary.as_str(),
            source.category.id(),
            source.category.label(),
        ]
        .join(" ")
        .to_ascii_lowercase();
        query
            .split_whitespace()
            .filter(|token| !token.is_empty())
            .all(|token| haystack.contains(token))
    }
}

impl Default for OfficialGameCatalogService {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn source(id: &str) -> OfficialGameSource {
        OfficialGameSource::new(
            id,
            "示例游戏",
            "owner",
            "repo",
            "来源搜索摘要",
            "https://example.com",
            OfficialGameCategory::Sandbox,
            vec![],
        )
    }

    #[test]
    fn default_catalogue_matches_flutter_sources() {
        let sources = OfficialGameCatalogService::default_sources();
        let ids: Vec<_> = sources.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "supertux",
                "shattered-pixel-dungeon",
                "endless-sky",
                "warzone-2100",
                "luanti",
                "openrct2",
                "cataclysm-dda",
            ]
        );
        assert!(sources[4].host_requirements[0].detail.contains("ContentDB"));
        assert!(
            sources[5].host_requirements[0]
                .detail
                .contains("RollerCoaster")
        );
    }

    #[test]
    fn parser_keeps_only_complete_api_assets_and_classifies_portable_zip() {
        let src = source("demo");
        let release = OfficialGameReleaseParser::parse_release(
            &src,
            &json!({
                "tag_name": "v1.2",
                "name": "Demo Release",
                "body": "  first\r\n\r\n second  ",
                "published_at": "2026-01-02T03:04:05Z",
                "prerelease": false,
                "html_url": "https://github.com/owner/repo/releases/tag/v1.2",
                "assets": [
                    {"name": "demo-Windows-x64.zip", "browser_download_url": "https://github.com/owner/repo/releases/download/v1.2/demo-Windows-x64.zip", "size": 1024},
                    {"name": "demo-Android.apk", "browser_download_url": "https://github.com/owner/repo/releases/download/v1.2/demo-Android.apk", "size": 2048},
                    {"name": "hashes.sha256", "browser_download_url": "https://github.com/owner/repo/releases/download/v1.2/hashes.sha256", "size": 12},
                    {"name": "ignored.zip"},
                    {"name": "bad-url.zip", "browser_download_url": "not a url"}
                ]
            }),
        )
        .expect("valid release");
        assert_eq!(release.tag, "v1.2");
        assert_eq!(release.display_version(), "v1.2 · Demo Release");
        assert_eq!(release.notes_summary, "first\nsecond");
        assert_eq!(release.assets.len(), 3);
        let zip = &release.assets[0];
        assert_eq!(zip.name, "demo-Windows-x64.zip");
        assert_eq!(zip.platform, OfficialAssetPlatform::Windows);
        assert_eq!(zip.architecture, OfficialAssetArchitecture::X64);
        assert_eq!(zip.kind, OfficialAssetKind::PortableArchive);
        assert!(zip.usable && zip.installable_by_launcher());
        assert_eq!(zip.size_label(), "1.0 KB");
        let apk = &release.assets[1];
        assert_eq!(apk.kind, OfficialAssetKind::Apk);
        assert!(apk.usable && !apk.installable_by_launcher());
        assert!(
            apk.install_strategy_note
                .as_deref()
                .unwrap()
                .contains("系统包安装器")
        );
        let checksum = &release.assets[2];
        assert_eq!(checksum.kind, OfficialAssetKind::Checksum);
        assert!(!checksum.usable);
        assert!(
            checksum
                .unusable_reason
                .as_deref()
                .unwrap()
                .contains("不是游戏载荷")
        );
    }

    #[test]
    fn classifier_rejects_unmarked_archives_http_sources_and_ios() {
        let unmarked = OfficialGameAssetClassifier::classify(
            "Game.zip",
            Url::parse("https://example.com/Game.zip").unwrap(),
            0,
        );
        assert!(!unmarked.usable);
        assert!(
            unmarked
                .unusable_reason
                .as_deref()
                .unwrap()
                .contains("没有标注目标平台")
        );
        let source_archive = OfficialGameAssetClassifier::classify(
            "game-source.zip",
            Url::parse("https://example.com/game-source.zip").unwrap(),
            1,
        );
        assert_eq!(source_archive.kind, OfficialAssetKind::SourceArchive);
        assert!(!source_archive.usable);
        let insecure = OfficialGameAssetClassifier::classify(
            "Game-Windows.zip",
            Url::parse("http://example.com/Game-Windows.zip").unwrap(),
            1,
        );
        assert!(!insecure.usable);
        let ios = OfficialGameAssetClassifier::classify(
            "Game-iOS.zip",
            Url::parse("https://example.com/Game-iOS.zip").unwrap(),
            1,
        );
        assert_eq!(ios.platform, OfficialAssetPlatform::Ios);
        assert!(!ios.usable);
    }

    #[test]
    fn repository_parser_reads_presentational_metadata() {
        let info = OfficialGameReleaseParser::parse_repository_info(&json!({
            "license": {"spdx_id": "GPL-3.0"},
            "description": "repo description",
            "homepage": "https://example.com",
            "stargazers_count": 42,
            "default_branch": "main",
            "archived": true
        }));
        assert_eq!(info.license_spdx_id.as_deref(), Some("GPL-3.0"));
        assert_eq!(info.stars, 42);
        assert!(info.archived);
        let no_license = OfficialGameReleaseParser::parse_repository_info(
            &json!({"license": {"spdx_id": "NOASSERTION"}}),
        );
        assert_eq!(no_license.license_spdx_id, None);
    }

    struct FakeTransport {
        release_calls: AtomicUsize,
        repository_calls: AtomicUsize,
        missing: bool,
        invalid: bool,
    }

    impl OfficialGameReleaseTransport for FakeTransport {
        fn fetch_repository_info(
            &self,
            _source: &OfficialGameSource,
        ) -> Result<OfficialGameSourceInfo, OfficialGameCatalogError> {
            self.repository_calls.fetch_add(1, Ordering::SeqCst);
            Ok(OfficialGameSourceInfo {
                stars: 7,
                ..OfficialGameSourceInfo::default()
            })
        }

        fn fetch_latest_release(
            &self,
            source: &OfficialGameSource,
        ) -> Result<Option<OfficialGameRelease>, OfficialGameCatalogError> {
            self.release_calls.fetch_add(1, Ordering::SeqCst);
            if self.invalid {
                return Err(OfficialGameCatalogError::new(
                    "github_unavailable",
                    "mock error",
                    Some(&source.id),
                    true,
                ));
            }
            if self.missing {
                return Ok(None);
            }
            Ok(Some(OfficialGameRelease {
                source_id: source.id.clone(),
                tag: "v1".into(),
                name: None,
                published_at: None,
                release_uri: source.releases_page_uri(),
                prerelease: false,
                notes_summary: String::new(),
                assets: vec![],
            }))
        }
    }

    #[test]
    fn catalogue_searches_caches_and_surfaces_per_source_errors() {
        let transport = Arc::new(FakeTransport {
            release_calls: AtomicUsize::new(0),
            repository_calls: AtomicUsize::new(0),
            missing: false,
            invalid: false,
        });
        let service = OfficialGameCatalogService::with_transport(
            transport.clone(),
            vec![source("alpha"), source("beta")],
        );
        let first = service.search("", false, 32).unwrap();
        assert_eq!(first.len(), 2);
        assert!(first.iter().all(|entry| entry.release.is_some()));
        assert_eq!(first[0].repository_info.as_ref().unwrap().stars, 7);
        let second = service.search("  ", false, 32).unwrap();
        assert_eq!(second.len(), 2);
        assert_eq!(transport.release_calls.load(Ordering::SeqCst), 2);
        assert_eq!(transport.repository_calls.load(Ordering::SeqCst), 2);
        assert!(
            service
                .search("不存在的来源词", false, 32)
                .unwrap()
                .is_empty()
        );
        assert_eq!(service.detail("beta", false).unwrap().source.id, "beta");
        assert_eq!(
            service.detail("nope", false).unwrap_err().code,
            "source_unknown"
        );
    }

    #[test]
    fn failed_source_remains_visible_and_is_retried_on_next_search() {
        let transport = Arc::new(FakeTransport {
            release_calls: AtomicUsize::new(0),
            repository_calls: AtomicUsize::new(0),
            missing: false,
            invalid: true,
        });
        let service =
            OfficialGameCatalogService::with_transport(transport.clone(), vec![source("alpha")]);
        let first = service.search("", false, 10).unwrap();
        assert_eq!(
            first[0].release_error.as_deref(),
            Some("github_unavailable")
        );
        assert!(first[0].release.is_none());
        let second = service.search("", false, 10).unwrap();
        assert_eq!(
            second[0].release_error.as_deref(),
            Some("github_unavailable")
        );
        assert_eq!(transport.release_calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn no_release_is_cached_as_an_explicit_empty_state() {
        let transport = Arc::new(FakeTransport {
            release_calls: AtomicUsize::new(0),
            repository_calls: AtomicUsize::new(0),
            missing: true,
            invalid: false,
        });
        let service =
            OfficialGameCatalogService::with_transport(transport.clone(), vec![source("alpha")]);
        let first = service.search("", false, 10).unwrap();
        assert!(first[0].release.is_none() && first[0].release_error.is_none());
        let _ = service.search("", false, 10).unwrap();
        assert_eq!(transport.release_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    #[ignore = "uses the live unauthenticated GitHub API"]
    fn live_github_catalog_returns_a_real_release_and_repository_info() {
        let service = OfficialGameCatalogService::new();
        let entries = service
            .search("SuperTux", false, 1)
            .expect("catalogue request");
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry.source.id, "supertux");
        let release = entry
            .release
            .as_ref()
            .expect("SuperTux has a published Release");
        assert!(!release.tag.is_empty());
        assert!(!release.assets.is_empty());
        assert!(
            release
                .assets
                .iter()
                .any(|asset| asset.download_url.scheme() == "https")
        );
        let info = entry
            .repository_info
            .as_ref()
            .expect("GitHub repository metadata is available");
        assert!(info.license_spdx_id.is_some());
    }
}
