//! Compatibility Lab backend: schema-v2 run storage, evidence validation,
//! manual-observation gates, outcome evaluation and audit export.
//!
//! This module is UI-free. Production runtime operations (component
//! installation and the host's real launch path) are injected by the caller.

use std::{
    collections::{HashMap, HashSet},
    fmt,
    fs::{self, File},
    io::{BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

use image::ImageReader;
use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value, json};
use time::{
    Duration as TimeDuration, OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339,
};

pub const COMPATIBILITY_LAB_SCHEMA_VERSION: u32 = 2;
pub const COMPATIBILITY_LAB_MAXIMUM_RUNS: usize = 40;
pub const COMPATIBILITY_LAB_RUNS_FILE_NAME: &str = "compatibility-lab-runs.json";
pub const COMPATIBILITY_LAB_EVIDENCE_DIRECTORY: &str = "compatibility-lab";
pub const COMPATIBILITY_LAB_EVIDENCE_KIND: &str = "gamelauncher-compatibility-lab-evidence";

pub const MINIMUM_CAPTURE_WIDTH: u32 = 320;
pub const MINIMUM_CAPTURE_HEIGHT: u32 = 240;
pub const MINIMUM_IMAGE_BYTES: u64 = 256;
pub const MINIMUM_AUDIO_BYTES: u64 = 4096;
pub const MINIMUM_VIDEO_MEDIA_BYTES: u64 = 8192;
pub const MINIMUM_ARTIFACT_BYTES: u64 = 64;
pub const EVIDENCE_TIMESTAMP_TOLERANCE_SECONDS: i64 = 2;

const MAXIMUM_HEADER_READ: usize = 2_097_152;
const MAXIMUM_EMBEDDED_READ: usize = 262_144;
const MAXIMUM_DIAGNOSTIC_LENGTH: usize = 512;

mod rfc3339_utc {
    use super::*;

    pub fn serialize<S>(value: &OffsetDateTime, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let text = value
            .to_offset(UtcOffset::UTC)
            .format(&Rfc3339)
            .map_err(serde::ser::Error::custom)?;
        serializer.serialize_str(&text)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<OffsetDateTime, D::Error>
    where
        D: Deserializer<'de>,
    {
        let text = String::deserialize(deserializer)?;
        OffsetDateTime::parse(&text, &Rfc3339)
            .map(|value| value.to_offset(UtcOffset::UTC))
            .map_err(de::Error::custom)
    }
}

mod optional_rfc3339_utc {
    use super::*;

    pub fn serialize<S>(value: &Option<OffsetDateTime>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match value {
            Some(timestamp) => rfc3339_utc::serialize(timestamp, serializer),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Option<OffsetDateTime>, D::Error>
    where
        D: Deserializer<'de>,
    {
        Option::<String>::deserialize(deserializer)?
            .map(|text| {
                OffsetDateTime::parse(&text, &Rfc3339)
                    .map(|value| value.to_offset(UtcOffset::UTC))
                    .map_err(de::Error::custom)
            })
            .transpose()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CompatibilityLabStageId {
    GameSelection,
    EngineSelection,
    StartFileSelection,
    RuntimeCheck,
    RuntimeInstall,
    RuntimeUpdate,
    Dispatch,
    FirstFrame,
    Input,
    Audio,
    NormalExit,
    SecondLaunch,
    EvidenceExport,
}

impl CompatibilityLabStageId {
    pub const ALL: [Self; 13] = [
        Self::GameSelection,
        Self::EngineSelection,
        Self::StartFileSelection,
        Self::RuntimeCheck,
        Self::RuntimeInstall,
        Self::RuntimeUpdate,
        Self::Dispatch,
        Self::FirstFrame,
        Self::Input,
        Self::Audio,
        Self::NormalExit,
        Self::SecondLaunch,
        Self::EvidenceExport,
    ];
    pub const MANUAL_OBSERVATION_STAGES: [Self; 5] = [
        Self::FirstFrame,
        Self::Input,
        Self::Audio,
        Self::NormalExit,
        Self::SecondLaunch,
    ];

    pub const fn requires_manual_observation(self) -> bool {
        matches!(
            self,
            Self::FirstFrame | Self::Input | Self::Audio | Self::NormalExit | Self::SecondLaunch
        )
    }

    pub const fn allows_not_required(self) -> bool {
        matches!(
            self,
            Self::RuntimeCheck | Self::RuntimeInstall | Self::RuntimeUpdate
        )
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GameSelection => "gameSelection",
            Self::EngineSelection => "engineSelection",
            Self::StartFileSelection => "startFileSelection",
            Self::RuntimeCheck => "runtimeCheck",
            Self::RuntimeInstall => "runtimeInstall",
            Self::RuntimeUpdate => "runtimeUpdate",
            Self::Dispatch => "dispatch",
            Self::FirstFrame => "firstFrame",
            Self::Input => "input",
            Self::Audio => "audio",
            Self::NormalExit => "normalExit",
            Self::SecondLaunch => "secondLaunch",
            Self::EvidenceExport => "evidenceExport",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::GameSelection => "选择游戏",
            Self::EngineSelection => "选择引擎",
            Self::StartFileSelection => "确认启动文件",
            Self::RuntimeCheck => "检查运行组件",
            Self::RuntimeInstall => "安装/激活运行组件",
            Self::RuntimeUpdate => "更新运行组件",
            Self::Dispatch => "生产路径派发启动",
            Self::FirstFrame => "首个有效游戏画面",
            Self::Input => "真实输入响应",
            Self::Audio => "音频输出",
            Self::NormalExit => "正常退出",
            Self::SecondLaunch => "第二次启动复用运行时",
            Self::EvidenceExport => "导出审计证据",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CompatibilityLabStageStatus {
    Pending,
    Running,
    Satisfied,
    Failed,
    NotRequired,
}

impl CompatibilityLabStageStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Satisfied => "satisfied",
            Self::Failed => "failed",
            Self::NotRequired => "notRequired",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Pending => "未完成",
            Self::Running => "进行中",
            Self::Satisfied => "通过",
            Self::Failed => "失败",
            Self::NotRequired => "无需执行",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CompatibilityLabOutcome {
    Incomplete,
    Failed,
    Passed,
}

impl CompatibilityLabOutcome {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Incomplete => "incomplete",
            Self::Failed => "failed",
            Self::Passed => "passed",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Incomplete => "未完成",
            Self::Failed => "失败",
            Self::Passed => "通过",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CompatibilityLabObservationKind {
    Automated,
    Manual,
}

impl CompatibilityLabObservationKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Automated => "automated",
            Self::Manual => "manual",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CompatibilityLabEvidenceKind {
    Image,
    Video,
    Audio,
}

impl CompatibilityLabEvidenceKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Video => "video",
            Self::Audio => "audio",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CompatibilityLabAutomatedSignal {
    RuntimeChecked,
    RuntimeInstalled,
    RuntimeUpdated,
    LaunchDispatched,
    RuntimeFirstFrameVerified,
}

impl CompatibilityLabAutomatedSignal {
    pub const fn satisfies_stage(self) -> bool {
        !matches!(self, Self::RuntimeFirstFrameVerified)
    }

    pub const fn stage(self) -> Option<CompatibilityLabStageId> {
        match self {
            Self::RuntimeChecked => Some(CompatibilityLabStageId::RuntimeCheck),
            Self::RuntimeInstalled => Some(CompatibilityLabStageId::RuntimeInstall),
            Self::RuntimeUpdated => Some(CompatibilityLabStageId::RuntimeUpdate),
            Self::LaunchDispatched => Some(CompatibilityLabStageId::Dispatch),
            Self::RuntimeFirstFrameVerified => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RuntimeChecked => "runtimeChecked",
            Self::RuntimeInstalled => "runtimeInstalled",
            Self::RuntimeUpdated => "runtimeUpdated",
            Self::LaunchDispatched => "launchDispatched",
            Self::RuntimeFirstFrameVerified => "runtimeFirstFrameVerified",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompatibilityLabStage {
    pub id: CompatibilityLabStageId,
    pub status: CompatibilityLabStageStatus,
    pub detail: String,
    #[serde(with = "optional_rfc3339_utc")]
    pub updated_at: Option<OffsetDateTime>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompatibilityLabObservation {
    pub run_id: String,
    pub session_id: String,
    pub stage_id: Option<CompatibilityLabStageId>,
    pub kind: CompatibilityLabObservationKind,
    pub status: CompatibilityLabStageStatus,
    pub signal: Option<CompatibilityLabAutomatedSignal>,
    pub detail: String,
    pub evidence_path: Option<String>,
    pub evidence_bytes: Option<u64>,
    #[serde(with = "rfc3339_utc")]
    pub recorded_at: OffsetDateTime,
    pub platform: String,
    pub abi: String,
    pub runtime_version: String,
    pub audio_heard: bool,
}

impl CompatibilityLabObservation {
    pub fn is_manual(&self) -> bool {
        self.kind == CompatibilityLabObservationKind::Manual
    }

    pub fn has_evidence_recorded(&self) -> bool {
        self.evidence_path
            .as_deref()
            .is_some_and(|path| !path.trim().is_empty())
            && self.evidence_bytes.is_some_and(|bytes| bytes > 0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompatibilityLabRun {
    pub id: String,
    pub session_id: String,
    #[serde(with = "rfc3339_utc")]
    pub started_at: OffsetDateTime,
    #[serde(with = "rfc3339_utc")]
    pub updated_at: OffsetDateTime,
    pub game_path: String,
    pub game_title: String,
    pub engine_id: String,
    pub engine_label: String,
    pub start_file: String,
    pub engine_manual: bool,
    pub start_file_manual: bool,
    pub platform: String,
    pub abi: String,
    pub runtime_version: String,
    pub remote_runtime_version: Option<String>,
    pub runtime_component_id: Option<String>,
    pub stages: Vec<CompatibilityLabStage>,
    pub observations: Vec<CompatibilityLabObservation>,
    pub dispatch_count: u32,
    pub evidence_path: Option<String>,
}

impl CompatibilityLabRun {
    pub fn outcome(&self) -> CompatibilityLabOutcome {
        evaluate_outcome(self)
    }

    pub fn stage(&self, id: CompatibilityLabStageId) -> Option<&CompatibilityLabStage> {
        self.stages.iter().find(|stage| stage.id == id)
    }

    pub fn manual_observations(&self) -> Vec<&CompatibilityLabObservation> {
        self.observations
            .iter()
            .filter(|observation| observation.is_manual())
            .collect()
    }

    pub fn automated_observations(&self) -> Vec<&CompatibilityLabObservation> {
        self.observations
            .iter()
            .filter(|observation| !observation.is_manual())
            .collect()
    }

    pub fn manual_observation_for(
        &self,
        id: CompatibilityLabStageId,
    ) -> Option<&CompatibilityLabObservation> {
        self.observations
            .iter()
            .rev()
            .find(|observation| observation.is_manual() && observation.stage_id == Some(id))
    }

    pub fn automated_observations_for(
        &self,
        signal: CompatibilityLabAutomatedSignal,
    ) -> Vec<&CompatibilityLabObservation> {
        self.observations
            .iter()
            .filter(|observation| observation.signal == Some(signal))
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompatibilityLabEvidenceReport {
    pub is_valid: bool,
    pub reason: String,
    pub kind: Option<CompatibilityLabEvidenceKind>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub bytes: u64,
}

impl CompatibilityLabEvidenceReport {
    pub fn validated(
        kind: CompatibilityLabEvidenceKind,
        width: Option<u32>,
        height: Option<u32>,
        bytes: u64,
    ) -> Self {
        Self {
            is_valid: true,
            reason: String::new(),
            kind: Some(kind),
            width,
            height,
            bytes,
        }
    }

    pub fn rejected(reason: impl Into<String>) -> Self {
        Self {
            is_valid: false,
            reason: reason.into(),
            kind: None,
            width: None,
            height: None,
            bytes: 0,
        }
    }

    pub fn summary(&self) -> String {
        if !self.is_valid {
            return self.reason.clone();
        }
        let size = self
            .width
            .zip(self.height)
            .map(|(width, height)| format!(" {width}×{height}"))
            .unwrap_or_default();
        let kind = self
            .kind
            .map(CompatibilityLabEvidenceKind::as_str)
            .unwrap_or("unknown");
        format!("已校验的 {kind} 证据{size}（{} 字节）", self.bytes)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompatibilityLabEvidenceAudit {
    pub stage_id: CompatibilityLabStageId,
    pub observation: CompatibilityLabObservation,
    pub report: CompatibilityLabEvidenceReport,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompatibilityLabRuntimeStatus {
    pub component_id: String,
    pub display_name: String,
    pub supported_on_host: bool,
    pub repository_version: Option<String>,
    pub installed_version: Option<String>,
    pub manifest_uri: Option<String>,
    pub detail: String,
}

impl CompatibilityLabRuntimeStatus {
    pub fn installed(&self) -> bool {
        self.installed_version.is_some()
    }

    pub fn update_available(&self) -> bool {
        self.installed()
            && self
                .repository_version
                .as_deref()
                .is_some_and(|remote| self.installed_version.as_deref() != Some(remote))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LaunchOutcome {
    pub first_frame_verified_by_runtime: Option<bool>,
    pub detail: Option<String>,
}

impl LaunchOutcome {
    pub fn unknown(detail: impl Into<String>) -> Self {
        Self {
            first_frame_verified_by_runtime: None,
            detail: Some(detail.into()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompatibilityLabEngine {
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

impl CompatibilityLabEngine {
    pub const fn id(self) -> &'static str {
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

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "kr2" => Some(Self::Kr2),
            "artemis" => Some(Self::Artemis),
            "tyrano" => Some(Self::Tyrano),
            "rpg" => Some(Self::Rpg),
            "rpgRgss" => Some(Self::RpgRgss),
            "rmmz" => Some(Self::Rmmz),
            "vn" => Some(Self::Vn),
            "webOther" => Some(Self::WebOther),
            "ons" => Some(Self::Ons),
            "renpy" => Some(Self::Renpy),
            "godot" => Some(Self::Godot),
            "siglus" => Some(Self::Siglus),
            "windows" => Some(Self::Windows),
            _ => None,
        }
    }

    pub const fn runtime_component_id(self) -> Option<&'static str> {
        match self {
            Self::Kr2 => Some("krkr"),
            Self::Rpg => Some("easyrpg"),
            Self::Ons => Some("ons"),
            Self::RpgRgss | Self::Renpy | Self::Godot | Self::Siglus | Self::Windows => {
                Some("wine")
            }
            Self::Artemis | Self::Tyrano | Self::Rmmz | Self::Vn | Self::WebOther => None,
        }
    }
}

pub const fn runtime_component_supported_on_host(component_id: &str, platform: &str) -> bool {
    let android = platform.eq_ignore_ascii_case("android");
    let windows = platform.eq_ignore_ascii_case("windows");
    if component_id.eq_ignore_ascii_case("wine") {
        android
    } else if component_id.eq_ignore_ascii_case("krkr") || component_id.eq_ignore_ascii_case("ons")
    {
        android || windows
    } else if component_id.eq_ignore_ascii_case("easyrpg") {
        windows
    } else {
        false
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompatibilityLabError {
    Persistence(String),
    Evidence(String),
    Launch(String),
    InvalidInput(String),
}

impl CompatibilityLabError {
    fn persistence(message: impl Into<String>) -> Self {
        Self::Persistence(message.into())
    }
}

impl fmt::Display for CompatibilityLabError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Persistence(message)
            | Self::Evidence(message)
            | Self::Launch(message)
            | Self::InvalidInput(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for CompatibilityLabError {}

pub type CompatibilityLabResult<T> = Result<T, CompatibilityLabError>;

#[derive(Clone, Debug, Default)]
pub struct StartRunRequest {
    pub game_path: String,
    pub game_title: String,
    pub engine: Option<CompatibilityLabEngine>,
    pub start_file: String,
    pub engine_manual: bool,
    pub start_file_manual: bool,
    pub platform: String,
    pub abi: String,
    pub runtime_version: Option<String>,
}

impl StartRunRequest {
    pub fn new(
        game_path: impl Into<String>,
        game_title: impl Into<String>,
        engine: CompatibilityLabEngine,
        start_file: impl Into<String>,
        platform: impl Into<String>,
        abi: impl Into<String>,
    ) -> Self {
        Self {
            game_path: game_path.into(),
            game_title: game_title.into(),
            engine: Some(engine),
            start_file: start_file.into(),
            engine_manual: false,
            start_file_manual: false,
            platform: platform.into(),
            abi: abi.into(),
            runtime_version: None,
        }
    }
}

struct StrictJsonValue(Value);

impl<'de> Deserialize<'de> for StrictJsonValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct StrictJsonVisitor;

        impl<'de> Visitor<'de> for StrictJsonVisitor {
            type Value = StrictJsonValue;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("JSON without duplicate object fields")
            }

            fn visit_bool<E>(self, value: bool) -> Result<Self::Value, E> {
                Ok(StrictJsonValue(Value::Bool(value)))
            }

            fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E> {
                Ok(StrictJsonValue(Value::Number(value.into())))
            }

            fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
                Ok(StrictJsonValue(Value::Number(value.into())))
            }

            fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                let number = serde_json::Number::from_f64(value)
                    .ok_or_else(|| E::custom("non-finite JSON number"))?;
                Ok(StrictJsonValue(Value::Number(number)))
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
                Ok(StrictJsonValue(Value::String(value.to_owned())))
            }

            fn visit_string<E>(self, value: String) -> Result<Self::Value, E> {
                Ok(StrictJsonValue(Value::String(value)))
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(StrictJsonValue(Value::Null))
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(StrictJsonValue(Value::Null))
            }

            fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut values = Vec::new();
                while let Some(value) = sequence.next_element::<StrictJsonValue>()? {
                    values.push(value.0);
                }
                Ok(StrictJsonValue(Value::Array(values)))
            }

            fn visit_map<A>(self, mut access: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut object = Map::new();
                while let Some(key) = access.next_key::<String>()? {
                    if object.contains_key(&key) {
                        return Err(de::Error::custom(format!("重复字段：{key}")));
                    }
                    let value = access.next_value::<StrictJsonValue>()?;
                    object.insert(key, value.0);
                }
                Ok(StrictJsonValue(Value::Object(object)))
            }
        }

        deserializer.deserialize_any(StrictJsonVisitor)
    }
}

fn exact_object<'a>(
    value: &'a Value,
    expected: &[&str],
    label: &str,
) -> CompatibilityLabResult<&'a Map<String, Value>> {
    let object = value
        .as_object()
        .ok_or_else(|| CompatibilityLabError::persistence(format!("{label} 必须是对象")))?;
    let mut missing = expected
        .iter()
        .filter(|key| !object.contains_key(**key))
        .copied()
        .collect::<Vec<_>>();
    let mut unexpected = object
        .keys()
        .filter(|key| !expected.contains(&key.as_str()))
        .cloned()
        .collect::<Vec<_>>();
    missing.sort_unstable();
    unexpected.sort_unstable();
    if !missing.is_empty() {
        return Err(CompatibilityLabError::persistence(format!(
            "{label} 缺少字段：{}",
            missing.join(", ")
        )));
    }
    if !unexpected.is_empty() {
        return Err(CompatibilityLabError::persistence(format!(
            "{label} 包含未知字段：{}",
            unexpected.join(", ")
        )));
    }
    Ok(object)
}

fn deserialize_strict<T>(value: &Value, label: &str) -> CompatibilityLabResult<T>
where
    T: for<'de> Deserialize<'de>,
{
    serde_json::from_value(value.clone())
        .map_err(|error| CompatibilityLabError::persistence(format!("{label} 无效：{error}")))
}

fn is_safe_identifier(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && value != ".."
        && value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        })
}

fn validate_observation_semantics(
    run: &CompatibilityLabRun,
    observation: &CompatibilityLabObservation,
    index: usize,
) -> CompatibilityLabResult<()> {
    let label = format!("run.observations[{index}]");
    if observation.run_id != run.id || observation.session_id != run.session_id {
        return Err(CompatibilityLabError::persistence(format!(
            "{label} 不属于本次运行会话"
        )));
    }
    match observation.kind {
        CompatibilityLabObservationKind::Manual => {
            let Some(stage_id) = observation.stage_id else {
                return Err(CompatibilityLabError::persistence(format!(
                    "{label} 的人工观察缺少阶段"
                )));
            };
            if !stage_id.requires_manual_observation() {
                return Err(CompatibilityLabError::persistence(format!(
                    "{label} 把人工观察绑定到非人工阶段"
                )));
            }
            if observation.signal.is_some() {
                return Err(CompatibilityLabError::persistence(format!(
                    "{label} 的人工观察不能携带自动信号"
                )));
            }
            if !matches!(
                observation.status,
                CompatibilityLabStageStatus::Satisfied | CompatibilityLabStageStatus::Failed
            ) {
                return Err(CompatibilityLabError::persistence(format!(
                    "{label} 的人工观察状态只能是 satisfied 或 failed"
                )));
            }
            match observation.status {
                CompatibilityLabStageStatus::Satisfied => {
                    if !observation.has_evidence_recorded() {
                        return Err(CompatibilityLabError::persistence(format!(
                            "{label} 的通过观察缺少证据字段"
                        )));
                    }
                    if stage_id == CompatibilityLabStageId::Audio && !observation.audio_heard {
                        return Err(CompatibilityLabError::persistence(format!(
                            "{label} 的音频通过观察缺少人工听觉声明"
                        )));
                    }
                }
                CompatibilityLabStageStatus::Failed => {
                    if observation.evidence_path.is_some() || observation.evidence_bytes.is_some() {
                        return Err(CompatibilityLabError::persistence(format!(
                            "{label} 的失败观察不应携带通过证据"
                        )));
                    }
                }
                _ => {}
            }
        }
        CompatibilityLabObservationKind::Automated => {
            if observation.evidence_path.is_some()
                || observation.evidence_bytes.is_some()
                || observation.audio_heard
            {
                return Err(CompatibilityLabError::persistence(format!(
                    "{label} 的自动信号不能携带人工证据或听觉声明"
                )));
            }
            let Some(signal) = observation.signal else {
                return Err(CompatibilityLabError::persistence(format!(
                    "{label} 的自动观察缺少信号"
                )));
            };
            if observation.stage_id != signal.stage() {
                return Err(CompatibilityLabError::persistence(format!(
                    "{label} 的自动信号与阶段不匹配"
                )));
            }
            if !matches!(
                observation.status,
                CompatibilityLabStageStatus::Satisfied
                    | CompatibilityLabStageStatus::Failed
                    | CompatibilityLabStageStatus::NotRequired
            ) {
                return Err(CompatibilityLabError::persistence(format!(
                    "{label} 的自动信号状态无效"
                )));
            }
            if observation.status == CompatibilityLabStageStatus::NotRequired
                && !observation
                    .stage_id
                    .is_some_and(CompatibilityLabStageId::allows_not_required)
            {
                return Err(CompatibilityLabError::persistence(format!(
                    "{label} 不能把该自动阶段记为 notRequired"
                )));
            }
        }
    }
    Ok(())
}

fn validate_run_for_storage(run: &CompatibilityLabRun) -> CompatibilityLabResult<()> {
    if !is_safe_identifier(&run.id) || !is_safe_identifier(&run.session_id) {
        return Err(CompatibilityLabError::persistence(
            "run.id 与 run.sessionId 必须是安全标识符",
        ));
    }
    let mut seen = HashSet::new();
    for (index, stage) in run.stages.iter().enumerate() {
        if !seen.insert(stage.id) {
            return Err(CompatibilityLabError::persistence(format!(
                "run.stages[{index}] 包含重复阶段：{}",
                stage.id.as_str()
            )));
        }
        if stage.status == CompatibilityLabStageStatus::NotRequired
            && !stage.id.allows_not_required()
        {
            return Err(CompatibilityLabError::persistence(format!(
                "{} 不能标记为 notRequired",
                stage.id.as_str()
            )));
        }
    }
    if seen.len() != CompatibilityLabStageId::ALL.len()
        || CompatibilityLabStageId::ALL
            .iter()
            .any(|stage_id| !seen.contains(stage_id))
    {
        return Err(CompatibilityLabError::persistence(
            "run.stages 必须完整包含 13 个唯一阶段",
        ));
    }
    let mut dispatched = 0_u32;
    for (index, observation) in run.observations.iter().enumerate() {
        validate_observation_semantics(run, observation, index)?;
        if observation.kind == CompatibilityLabObservationKind::Automated
            && observation.signal == Some(CompatibilityLabAutomatedSignal::LaunchDispatched)
            && observation.status == CompatibilityLabStageStatus::Satisfied
        {
            dispatched = dispatched
                .checked_add(1)
                .ok_or_else(|| CompatibilityLabError::persistence("派发次数溢出"))?;
        }
    }
    if dispatched != run.dispatch_count {
        return Err(CompatibilityLabError::persistence(format!(
            "run.dispatchCount（{}）与成功派发记录数（{dispatched}）不一致",
            run.dispatch_count
        )));
    }
    Ok(())
}

fn parse_runs_document(bytes: &[u8]) -> CompatibilityLabResult<Vec<CompatibilityLabRun>> {
    let strict: StrictJsonValue = serde_json::from_slice(bytes).map_err(|error| {
        CompatibilityLabError::persistence(format!("兼容性测试记录不是有效 JSON：{error}"))
    })?;
    let root = strict
        .0
        .as_object()
        .ok_or_else(|| CompatibilityLabError::persistence("runs 必须是对象"))?;
    let Some(version_value) = root.get("schemaVersion") else {
        return Err(CompatibilityLabError::persistence(
            "runs 缺少字段：schemaVersion",
        ));
    };
    let Some(version) = version_value.as_u64() else {
        return Err(CompatibilityLabError::persistence(
            "runs.schemaVersion 必须是非负整数",
        ));
    };
    if version != u64::from(COMPATIBILITY_LAB_SCHEMA_VERSION) {
        return Err(CompatibilityLabError::persistence(format!(
            "兼容性测试记录版本不受支持：{version}，仅接受 {COMPATIBILITY_LAB_SCHEMA_VERSION}"
        )));
    }
    let root = exact_object(&strict.0, &["schemaVersion", "runs"], "runs")?;
    let raw_runs = root
        .get("runs")
        .and_then(Value::as_array)
        .ok_or_else(|| CompatibilityLabError::persistence("runs.runs 必须是数组"))?;
    if raw_runs.len() > COMPATIBILITY_LAB_MAXIMUM_RUNS {
        return Err(CompatibilityLabError::persistence(format!(
            "兼容性测试记录超过最大条数 {}：{}",
            COMPATIBILITY_LAB_MAXIMUM_RUNS,
            raw_runs.len()
        )));
    }
    let mut runs = Vec::with_capacity(raw_runs.len());
    let mut seen_ids = HashSet::new();
    for (run_index, raw_run) in raw_runs.iter().enumerate() {
        let label = format!("run[{run_index}]");
        let object = exact_object(
            raw_run,
            &[
                "id",
                "sessionId",
                "startedAt",
                "updatedAt",
                "gamePath",
                "gameTitle",
                "engineId",
                "engineLabel",
                "startFile",
                "engineManual",
                "startFileManual",
                "platform",
                "abi",
                "runtimeVersion",
                "remoteRuntimeVersion",
                "runtimeComponentId",
                "stages",
                "observations",
                "dispatchCount",
                "evidencePath",
            ],
            &label,
        )?;
        let raw_stages = object
            .get("stages")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                CompatibilityLabError::persistence(format!("{label}.stages 必须是数组"))
            })?;
        for (stage_index, raw_stage) in raw_stages.iter().enumerate() {
            exact_object(
                raw_stage,
                &["id", "status", "detail", "updatedAt"],
                &format!("{label}.stages[{stage_index}]"),
            )?;
        }
        let raw_observations = object
            .get("observations")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                CompatibilityLabError::persistence(format!("{label}.observations 必须是数组"))
            })?;
        for (observation_index, raw_observation) in raw_observations.iter().enumerate() {
            exact_object(
                raw_observation,
                &[
                    "runId",
                    "sessionId",
                    "stageId",
                    "kind",
                    "status",
                    "signal",
                    "detail",
                    "evidencePath",
                    "evidenceBytes",
                    "recordedAt",
                    "platform",
                    "abi",
                    "runtimeVersion",
                    "audioHeard",
                ],
                &format!("{label}.observations[{observation_index}]"),
            )?;
        }
        let run: CompatibilityLabRun = deserialize_strict(raw_run, &label)?;
        validate_run_for_storage(&run)?;
        if !seen_ids.insert(run.id.clone()) {
            return Err(CompatibilityLabError::persistence(format!(
                "runs 包含重复运行 id：{}",
                run.id
            )));
        }
        runs.push(run);
    }
    runs.sort_by(|left, right| right.started_at.cmp(&left.started_at));
    Ok(runs)
}

#[derive(Clone, Debug)]
pub struct CompatibilityLabStore {
    path: PathBuf,
}

impl Default for CompatibilityLabStore {
    fn default() -> Self {
        Self::new()
    }
}

impl CompatibilityLabStore {
    pub fn new() -> Self {
        Self::at(crate::state::app_data_dir().join(COMPATIBILITY_LAB_RUNS_FILE_NAME))
    }

    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn restore_runs(&self) -> CompatibilityLabResult<Vec<CompatibilityLabRun>> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }
        let bytes = fs::read(&self.path).map_err(|error| {
            CompatibilityLabError::persistence(format!(
                "无法读取兼容性测试记录存储 {}：{error}",
                self.path.display()
            ))
        })?;
        parse_runs_document(&bytes)
    }

    pub fn save_runs(
        &self,
        runs: &[CompatibilityLabRun],
    ) -> CompatibilityLabResult<Vec<CompatibilityLabRun>> {
        let mut bounded = runs.to_vec();
        bounded.sort_by(|left, right| right.started_at.cmp(&left.started_at));
        bounded.truncate(COMPATIBILITY_LAB_MAXIMUM_RUNS);
        let mut seen_ids = HashSet::new();
        for run in &bounded {
            validate_run_for_storage(run)?;
            if !seen_ids.insert(run.id.clone()) {
                return Err(CompatibilityLabError::persistence(format!(
                    "不能保存重复运行 id：{}",
                    run.id
                )));
            }
        }
        if let Some(parent) = self
            .path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent).map_err(|error| {
                CompatibilityLabError::persistence(format!(
                    "无法创建兼容性测试记录目录 {}：{error}",
                    parent.display()
                ))
            })?;
        }
        let document = json!({
            "schemaVersion": COMPATIBILITY_LAB_SCHEMA_VERSION,
            "runs": bounded,
        });
        let mut bytes = serde_json::to_vec_pretty(&document).map_err(|error| {
            CompatibilityLabError::persistence(format!("无法序列化兼容性测试记录：{error}"))
        })?;
        bytes.push(b'\n');
        fs::write(&self.path, bytes).map_err(|error| {
            CompatibilityLabError::persistence(format!(
                "无法写入兼容性测试记录存储 {}：{error}",
                self.path.display()
            ))
        })?;
        Ok(bounded)
    }

    pub fn save_run(&self, run: &CompatibilityLabRun) -> CompatibilityLabResult<()> {
        let existing = self.restore_runs()?;
        let mut runs = Vec::with_capacity(existing.len() + 1);
        runs.push(run.clone());
        runs.extend(existing.into_iter().filter(|entry| entry.id != run.id));
        self.save_runs(&runs)?;
        Ok(())
    }
}

type CompatibilityLabClock = Box<dyn Fn() -> OffsetDateTime + Send + Sync>;

pub struct CompatibilityLabService {
    store: CompatibilityLabStore,
    clock: CompatibilityLabClock,
    session_id: String,
    run_sequence: AtomicU64,
}

impl Default for CompatibilityLabService {
    fn default() -> Self {
        Self::new()
    }
}

impl CompatibilityLabService {
    pub fn new() -> Self {
        Self::with_store(CompatibilityLabStore::new())
    }

    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self::with_store(CompatibilityLabStore::at(path))
    }

    pub fn with_store(store: CompatibilityLabStore) -> Self {
        Self::with_clock(store, OffsetDateTime::now_utc)
    }

    pub fn with_clock<F>(store: CompatibilityLabStore, clock: F) -> Self
    where
        F: Fn() -> OffsetDateTime + Send + Sync + 'static,
    {
        let origin = clock().to_offset(UtcOffset::UTC);
        let session_id = format!("session-{}", origin.unix_timestamp_nanos());
        Self {
            store,
            clock: Box::new(move || clock().to_offset(UtcOffset::UTC)),
            session_id,
            run_sequence: AtomicU64::new(0),
        }
    }

    pub fn store(&self) -> &CompatibilityLabStore {
        &self.store
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    fn now(&self) -> OffsetDateTime {
        (self.clock)().to_offset(UtcOffset::UTC)
    }

    pub fn restore_runs(&self) -> CompatibilityLabResult<Vec<CompatibilityLabRun>> {
        self.store.restore_runs()
    }

    pub fn start_run(
        &self,
        request: &StartRunRequest,
    ) -> CompatibilityLabResult<CompatibilityLabRun> {
        let engine = request
            .engine
            .ok_or_else(|| CompatibilityLabError::InvalidInput("必须选择引擎".into()))?;
        if request.platform.trim().is_empty() || request.abi.trim().is_empty() {
            return Err(CompatibilityLabError::InvalidInput(
                "运行平台与 ABI 不能为空".into(),
            ));
        }
        let now = self.now();
        let sequence = self.run_sequence.fetch_add(1, Ordering::Relaxed);
        let runtime_version = request
            .runtime_version
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("unknown")
            .to_owned();
        let mut run = CompatibilityLabRun {
            id: format!("lab-{}-{sequence}", now.unix_timestamp_nanos()),
            session_id: self.session_id.clone(),
            started_at: now,
            updated_at: now,
            game_path: request.game_path.trim().to_owned(),
            game_title: request.game_title.trim().to_owned(),
            engine_id: engine.id().to_owned(),
            engine_label: engine.label().to_owned(),
            start_file: request.start_file.trim().to_owned(),
            engine_manual: request.engine_manual,
            start_file_manual: request.start_file_manual,
            platform: request.platform.trim().to_owned(),
            abi: request.abi.trim().to_owned(),
            runtime_version,
            remote_runtime_version: None,
            runtime_component_id: engine.runtime_component_id().map(str::to_owned),
            stages: CompatibilityLabStageId::ALL
                .into_iter()
                .map(|id| CompatibilityLabStage {
                    id,
                    status: CompatibilityLabStageStatus::Pending,
                    detail: "尚未执行".into(),
                    updated_at: None,
                })
                .collect(),
            observations: Vec::new(),
            dispatch_count: 0,
            evidence_path: None,
        };
        let game_title = run.game_title.clone();
        set_stage(
            &mut run,
            CompatibilityLabStageId::GameSelection,
            CompatibilityLabStageStatus::Satisfied,
            format!("游戏：{game_title}"),
            now,
        )?;
        set_stage(
            &mut run,
            CompatibilityLabStageId::EngineSelection,
            CompatibilityLabStageStatus::Satisfied,
            if request.engine_manual {
                format!("用户手动指定 {}", engine.label())
            } else {
                format!("自动识别 {}", engine.label())
            },
            now,
        )?;
        let start_file_value = run.start_file.clone();
        let start_selected = !start_file_value.is_empty();
        let start_detail = if !start_selected {
            "需要选择启动文件".to_owned()
        } else if request.start_file_manual {
            format!("用户手动指定启动入口：{start_file_value}")
        } else {
            format!("启动入口：{start_file_value}")
        };
        set_stage(
            &mut run,
            CompatibilityLabStageId::StartFileSelection,
            if start_selected {
                CompatibilityLabStageStatus::Satisfied
            } else {
                CompatibilityLabStageStatus::Pending
            },
            start_detail,
            now,
        )?;
        run.updated_at = now;
        self.store.save_run(&run)?;
        Ok(run)
    }

    pub fn select_engine_and_start_file(
        &self,
        run: &CompatibilityLabRun,
        engine: CompatibilityLabEngine,
        start_file: &str,
        engine_manual: bool,
        start_file_manual: bool,
    ) -> CompatibilityLabResult<CompatibilityLabRun> {
        if run.dispatch_count > 0 {
            return Err(CompatibilityLabError::Evidence(
                "本次运行已经派发过生产启动，请开始新的运行再修改引擎或启动文件".into(),
            ));
        }
        let now = self.now();
        let mut updated = run.clone();
        updated.engine_id = engine.id().to_owned();
        updated.engine_label = engine.label().to_owned();
        updated.start_file = start_file.trim().to_owned();
        updated.engine_manual = engine_manual;
        updated.start_file_manual = start_file_manual;
        updated.runtime_component_id = engine.runtime_component_id().map(str::to_owned);
        updated.updated_at = now;
        set_stage(
            &mut updated,
            CompatibilityLabStageId::EngineSelection,
            CompatibilityLabStageStatus::Satisfied,
            if engine_manual {
                format!("用户手动指定 {}", engine.label())
            } else {
                format!("自动识别 {}", engine.label())
            },
            now,
        )?;
        let start_file_value = updated.start_file.clone();
        let start_selected = !start_file_value.is_empty();
        let start_detail = if !start_selected {
            "需要选择启动文件".to_owned()
        } else if start_file_manual {
            format!("用户手动指定启动入口：{start_file_value}")
        } else {
            format!("启动入口：{start_file_value}")
        };
        set_stage(
            &mut updated,
            CompatibilityLabStageId::StartFileSelection,
            if start_selected {
                CompatibilityLabStageStatus::Satisfied
            } else {
                CompatibilityLabStageStatus::Pending
            },
            start_detail,
            now,
        )?;
        updated.updated_at = now;
        self.store.save_run(&updated)?;
        Ok(updated)
    }

    pub fn mark_runtime_not_required(
        &self,
        run: &CompatibilityLabRun,
        reason: &str,
    ) -> CompatibilityLabResult<CompatibilityLabRun> {
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(CompatibilityLabError::InvalidInput(
                "无需运行组件时必须记录理由".into(),
            ));
        }
        let now = self.now();
        let mut updated = run.clone();
        for stage_id in [
            CompatibilityLabStageId::RuntimeCheck,
            CompatibilityLabStageId::RuntimeInstall,
            CompatibilityLabStageId::RuntimeUpdate,
        ] {
            set_stage(
                &mut updated,
                stage_id,
                CompatibilityLabStageStatus::NotRequired,
                reason.to_owned(),
                now,
            )?;
        }
        append_automated_observation(
            &mut updated,
            CompatibilityLabAutomatedSignal::RuntimeChecked,
            CompatibilityLabStageStatus::NotRequired,
            reason,
            now,
        )?;
        updated.updated_at = now;
        self.store.save_run(&updated)?;
        Ok(updated)
    }

    /// Records the real result of a runtime component check/install/update.
    ///
    /// Only the three runtime signals are accepted here. Launch dispatch is
    /// recorded exclusively by [`Self::dispatch_launch`], and a runtime
    /// first-frame audit signal is emitted only from the launch outcome.
    pub fn record_runtime_signal(
        &self,
        run: &CompatibilityLabRun,
        signal: CompatibilityLabAutomatedSignal,
        status: CompatibilityLabStageStatus,
        detail: &str,
    ) -> CompatibilityLabResult<CompatibilityLabRun> {
        if matches!(
            signal,
            CompatibilityLabAutomatedSignal::LaunchDispatched
                | CompatibilityLabAutomatedSignal::RuntimeFirstFrameVerified
        ) {
            return Err(CompatibilityLabError::InvalidInput(format!(
                "{} 信号只能由真实启动派发流程记录",
                signal.as_str()
            )));
        }
        if !matches!(
            status,
            CompatibilityLabStageStatus::Satisfied
                | CompatibilityLabStageStatus::Failed
                | CompatibilityLabStageStatus::NotRequired
        ) {
            return Err(CompatibilityLabError::InvalidInput(
                "运行组件信号只能记录为 satisfied、failed 或 notRequired".into(),
            ));
        }
        let detail = detail.trim();
        if detail.is_empty() {
            return Err(CompatibilityLabError::InvalidInput(
                "运行组件信号必须填写真实来源或失败说明".into(),
            ));
        }
        let now = self.now();
        let mut updated = run.clone();
        append_automated_observation(&mut updated, signal, status, detail, now)?;
        updated.updated_at = now;
        self.store.save_run(&updated)?;
        Ok(updated)
    }

    /// Executes the injected production launch callback and records exactly
    /// what it returned. A returned callback satisfies dispatch only; it never
    /// satisfies first-frame, input, audio, normal-exit or second-launch.
    pub fn dispatch_launch<F>(
        &self,
        run: &CompatibilityLabRun,
        launch: F,
    ) -> CompatibilityLabResult<CompatibilityLabRun>
    where
        F: FnOnce() -> Result<LaunchOutcome, String>,
    {
        let started = Instant::now();
        match launch() {
            Ok(outcome) => {
                let elapsed_ms = started.elapsed().as_millis();
                let now = self.now();
                let mut updated = run.clone();
                set_stage(
                    &mut updated,
                    CompatibilityLabStageId::Dispatch,
                    CompatibilityLabStageStatus::Satisfied,
                    format!("生产启动调用已返回（{elapsed_ms} ms）"),
                    now,
                )?;
                append_automated_observation(
                    &mut updated,
                    CompatibilityLabAutomatedSignal::LaunchDispatched,
                    CompatibilityLabStageStatus::Satisfied,
                    &format!(
                        "生产路径已派发并返回（{elapsed_ms} ms）；派发成功或进程创建不是首帧证据，也不构成通过。"
                    ),
                    now,
                )?;
                match outcome.first_frame_verified_by_runtime {
                    Some(true) => {
                        let detail = format!(
                            "生产运行时返回真实首帧证据{}；仍需人工首帧观察记录才能通过。",
                            outcome
                                .detail
                                .as_deref()
                                .map(|detail| format!("（{detail}）"))
                                .unwrap_or_default()
                        );
                        append_automated_observation(
                            &mut updated,
                            CompatibilityLabAutomatedSignal::RuntimeFirstFrameVerified,
                            CompatibilityLabStageStatus::Satisfied,
                            &detail,
                            now,
                        )?;
                    }
                    Some(false) => {
                        let detail = "生产运行时明确未取得真实首帧证据";
                        append_automated_observation(
                            &mut updated,
                            CompatibilityLabAutomatedSignal::RuntimeFirstFrameVerified,
                            CompatibilityLabStageStatus::Failed,
                            detail,
                            now,
                        )?;
                        set_stage(
                            &mut updated,
                            CompatibilityLabStageId::FirstFrame,
                            CompatibilityLabStageStatus::Failed,
                            detail,
                            now,
                        )?;
                    }
                    None => {}
                }
                updated.dispatch_count = updated
                    .dispatch_count
                    .checked_add(1)
                    .ok_or_else(|| CompatibilityLabError::InvalidInput("派发次数溢出".into()))?;
                updated.updated_at = now;
                self.store.save_run(&updated)?;
                Ok(updated)
            }
            Err(error) => {
                let elapsed_ms = started.elapsed().as_millis();
                let detail = format!("生产启动调用失败：{}", diagnostic(error, elapsed_ms));
                let now = self.now();
                let mut updated = run.clone();
                set_stage(
                    &mut updated,
                    CompatibilityLabStageId::Dispatch,
                    CompatibilityLabStageStatus::Failed,
                    &detail,
                    now,
                )?;
                append_automated_observation(
                    &mut updated,
                    CompatibilityLabAutomatedSignal::LaunchDispatched,
                    CompatibilityLabStageStatus::Failed,
                    &detail,
                    now,
                )?;
                updated.updated_at = now;
                self.store.save_run(&updated)?;
                Err(CompatibilityLabError::Launch(detail))
            }
        }
    }

    pub fn record_manual_observation(
        &self,
        run: &CompatibilityLabRun,
        stage_id: CompatibilityLabStageId,
        status: CompatibilityLabStageStatus,
        detail: &str,
        evidence_path: Option<&str>,
        audio_heard: bool,
    ) -> CompatibilityLabResult<CompatibilityLabRun> {
        if !stage_id.requires_manual_observation() {
            return Err(CompatibilityLabError::Evidence(format!(
                "{} 不是人工观察阶段，自动化信号不能作为人工观察记录",
                stage_id.label()
            )));
        }
        if !matches!(
            status,
            CompatibilityLabStageStatus::Satisfied | CompatibilityLabStageStatus::Failed
        ) {
            return Err(CompatibilityLabError::Evidence(
                "人工观察只能记录为通过或失败".into(),
            ));
        }
        let detail = detail.trim();
        if detail.is_empty() {
            return Err(CompatibilityLabError::Evidence(
                "人工观察必须填写观察说明".into(),
            ));
        }
        let mut normalized_evidence_path = None;
        let mut evidence_bytes = None;
        let mut evidence_report = None;
        if status == CompatibilityLabStageStatus::Satisfied {
            let raw_path = evidence_path.unwrap_or_default().trim();
            if raw_path.is_empty() {
                return Err(CompatibilityLabError::Evidence(
                    "通过的人工观察必须提供真实证据文件路径".into(),
                ));
            }
            let report = probe_evidence_artifact(raw_path);
            if !report.is_valid {
                return Err(CompatibilityLabError::Evidence(report.reason));
            }
            let absolute = normalize_absolute(Path::new(raw_path)).ok_or_else(|| {
                CompatibilityLabError::Evidence("无法解析证据文件的绝对路径".into())
            })?;
            normalized_evidence_path = Some(absolute.to_string_lossy().into_owned());
            evidence_bytes = Some(report.bytes);
            evidence_report = Some(report);
        }
        let minimum_dispatches = if stage_id == CompatibilityLabStageId::SecondLaunch {
            2
        } else {
            1
        };
        if status == CompatibilityLabStageStatus::Satisfied
            && run.dispatch_count < minimum_dispatches
        {
            return Err(CompatibilityLabError::Evidence(format!(
                "{} 需要先完成 {minimum_dispatches} 次生产路径派发，当前 {} 次",
                stage_id.label(),
                run.dispatch_count
            )));
        }
        let now = self.now();
        let observation = CompatibilityLabObservation {
            run_id: run.id.clone(),
            session_id: run.session_id.clone(),
            stage_id: Some(stage_id),
            kind: CompatibilityLabObservationKind::Manual,
            status,
            signal: None,
            detail: detail.to_owned(),
            evidence_path: normalized_evidence_path.clone(),
            evidence_bytes,
            recorded_at: now,
            platform: run.platform.clone(),
            abi: run.abi.clone(),
            runtime_version: run.runtime_version.clone(),
            audio_heard,
        };
        let mut updated = run.clone();
        updated.observations.push(observation);
        updated.updated_at = now;
        let stage_detail = if status == CompatibilityLabStageStatus::Satisfied {
            let report = evidence_report
                .as_ref()
                .expect("validated evidence report exists for satisfied observation");
            let basename = Path::new(normalized_evidence_path.as_deref().unwrap_or_default())
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            format!("{detail} · 证据 {basename}（{}）", report.summary())
        } else {
            detail.to_owned()
        };
        set_stage(&mut updated, stage_id, status, stage_detail, now)?;
        updated.updated_at = now;
        if status == CompatibilityLabStageStatus::Satisfied {
            let audit = evidence_audit(&updated)
                .into_iter()
                .find(|entry| entry.stage_id == stage_id)
                .ok_or_else(|| CompatibilityLabError::Evidence("无法复核刚记录的证据".into()))?;
            if !audit.report.is_valid {
                return Err(CompatibilityLabError::Evidence(audit.report.reason));
            }
        }
        self.store.save_run(&updated)?;
        Ok(updated)
    }

    pub fn export_run(
        &self,
        run: &CompatibilityLabRun,
    ) -> CompatibilityLabResult<CompatibilityLabRun> {
        let problems = evidence_problems(run);
        let now = self.now();
        if !problems.is_empty() {
            let detail = format!("证据导出被拒绝：{}", problems.join("；"));
            let mut failed = run.clone();
            set_stage(
                &mut failed,
                CompatibilityLabStageId::EvidenceExport,
                CompatibilityLabStageStatus::Failed,
                &detail,
                now,
            )?;
            failed.updated_at = now;
            self.store.save_run(&failed)?;
            return Err(CompatibilityLabError::Evidence(detail));
        }
        if !is_safe_identifier(&run.id) {
            return Err(CompatibilityLabError::InvalidInput(
                "run.id 不是可安全导出的标识符".into(),
            ));
        }
        let base = self
            .store
            .path()
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let export_path = normalize_absolute(
            &base
                .join(COMPATIBILITY_LAB_EVIDENCE_DIRECTORY)
                .join(&run.id)
                .join("run.json"),
        )
        .ok_or_else(|| CompatibilityLabError::Persistence("无法解析证据导出目录".into()))?;
        let export_path_text = export_path.to_string_lossy().into_owned();
        let mut exported = run.clone();
        set_stage(
            &mut exported,
            CompatibilityLabStageId::EvidenceExport,
            CompatibilityLabStageStatus::Satisfied,
            format!("证据已导出：{export_path_text}"),
            now,
        )?;
        exported.evidence_path = Some(export_path_text);
        exported.updated_at = now;
        let document = build_evidence_export_document(&exported, now)?;
        if let Some(parent) = export_path.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                CompatibilityLabError::Persistence(format!(
                    "无法创建证据导出目录 {}：{error}",
                    parent.display()
                ))
            })?;
        }
        let mut bytes = serde_json::to_vec_pretty(&document).map_err(|error| {
            CompatibilityLabError::Persistence(format!("无法序列化证据导出文档：{error}"))
        })?;
        bytes.push(b'\n');
        fs::write(&export_path, bytes).map_err(|error| {
            CompatibilityLabError::Persistence(format!(
                "无法写入证据导出文件 {}：{error}",
                export_path.display()
            ))
        })?;
        self.store.save_run(&exported)?;
        Ok(exported)
    }
}

fn diagnostic(error: String, elapsed_ms: u128) -> String {
    let normalized = error.trim();
    let base = if normalized.is_empty() {
        "未知错误".to_owned()
    } else {
        normalized.to_owned()
    };
    let combined = format!("{base}（耗时 {elapsed_ms} ms）");
    combined.chars().take(MAXIMUM_DIAGNOSTIC_LENGTH).collect()
}

fn set_stage(
    run: &mut CompatibilityLabRun,
    id: CompatibilityLabStageId,
    status: CompatibilityLabStageStatus,
    detail: impl Into<String>,
    now: OffsetDateTime,
) -> CompatibilityLabResult<()> {
    if status == CompatibilityLabStageStatus::NotRequired && !id.allows_not_required() {
        return Err(CompatibilityLabError::Evidence(format!(
            "{} 不能标记为无需执行；只有能力驱动的运行组件阶段可以",
            id.label()
        )));
    }
    let stage = run
        .stages
        .iter_mut()
        .find(|stage| stage.id == id)
        .ok_or_else(|| {
            CompatibilityLabError::InvalidInput(format!("运行缺少阶段：{}", id.as_str()))
        })?;
    stage.status = status;
    stage.detail = detail.into();
    stage.updated_at = Some(now);
    run.updated_at = now;
    Ok(())
}

fn append_automated_observation(
    run: &mut CompatibilityLabRun,
    signal: CompatibilityLabAutomatedSignal,
    status: CompatibilityLabStageStatus,
    detail: &str,
    now: OffsetDateTime,
) -> CompatibilityLabResult<()> {
    let stage_id = signal.stage();
    let observation = CompatibilityLabObservation {
        run_id: run.id.clone(),
        session_id: run.session_id.clone(),
        stage_id,
        kind: CompatibilityLabObservationKind::Automated,
        status,
        signal: Some(signal),
        detail: detail.to_owned(),
        evidence_path: None,
        evidence_bytes: None,
        recorded_at: now,
        platform: run.platform.clone(),
        abi: run.abi.clone(),
        runtime_version: run.runtime_version.clone(),
        audio_heard: false,
    };
    run.observations.push(observation);
    run.updated_at = now;
    if let Some(stage_id) = stage_id {
        set_stage(run, stage_id, status, detail, now)?;
    }
    Ok(())
}

pub fn normalize_absolute(path: &Path) -> Option<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(path)
    };
    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        use std::path::Component;
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    normalized.push(component.as_os_str());
                }
            }
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => {
                normalized.push(component.as_os_str());
            }
        }
    }
    Some(normalized)
}

fn normalized_path_key(path: &Path) -> Option<String> {
    let normalized = normalize_absolute(path)?;
    let text = normalized.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        Some(text.to_lowercase())
    } else {
        Some(text)
    }
}

pub fn is_lab_owned_evidence_path(path: &str, run: &CompatibilityLabRun) -> bool {
    let Some(exported) = run.evidence_path.as_deref() else {
        return false;
    };
    let Some(path_key) = normalized_path_key(Path::new(path.trim())) else {
        return false;
    };
    let Some(exported_key) = normalized_path_key(Path::new(exported.trim())) else {
        return false;
    };
    path_key == exported_key
}

mod evidence;
use evidence::build_evidence_export_document;
pub use evidence::{
    accepted_evidence_kinds, evaluate_outcome, evidence_audit, evidence_problems,
    evidence_requirement_label, probe_evidence_artifact, validate_manual_evidence,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::Cell,
        fs::OpenOptions,
        sync::atomic::{AtomicU64, Ordering as TestOrdering},
        time::SystemTime,
    };

    static TEST_SEQUENCE: AtomicU64 = AtomicU64::new(0);

    struct Workspace {
        root: PathBuf,
    }

    impl Workspace {
        fn new(label: &str) -> Self {
            let sequence = TEST_SEQUENCE.fetch_add(1, TestOrdering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "must-you-compatibility-{label}-{}-{sequence}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).expect("create test workspace");
            Self { root }
        }

        fn store_path(&self) -> PathBuf {
            self.root
                .join("app-data")
                .join(COMPATIBILITY_LAB_RUNS_FILE_NAME)
        }

        fn path(&self, name: &str) -> PathBuf {
            self.root.join(name)
        }
    }

    impl Drop for Workspace {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn fixed_past_time() -> OffsetDateTime {
        (OffsetDateTime::now_utc() - TimeDuration::hours(1)).to_offset(UtcOffset::UTC)
    }

    fn service_at(workspace: &Workspace, now: OffsetDateTime) -> CompatibilityLabService {
        CompatibilityLabService::with_clock(
            CompatibilityLabStore::at(workspace.store_path()),
            move || now,
        )
    }

    fn request(engine: CompatibilityLabEngine) -> StartRunRequest {
        StartRunRequest::new(
            "C:/games/demo",
            "Demo Game",
            engine,
            "game.exe",
            "windows",
            "x64",
        )
    }

    fn write_png(path: &Path, width: u32, height: u32) {
        let image = image::RgbImage::from_pixel(width, height, image::Rgb([24, 48, 72]));
        image.save(path).expect("save png");
    }

    fn write_wav(path: &Path, total_bytes: usize) {
        let data_bytes = total_bytes.saturating_sub(44);
        let mut bytes = Vec::with_capacity(total_bytes);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&((36 + data_bytes) as u32).to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16_u32.to_le_bytes());
        bytes.extend_from_slice(&1_u16.to_le_bytes());
        bytes.extend_from_slice(&1_u16.to_le_bytes());
        bytes.extend_from_slice(&44_100_u32.to_le_bytes());
        bytes.extend_from_slice(&88_200_u32.to_le_bytes());
        bytes.extend_from_slice(&2_u16.to_le_bytes());
        bytes.extend_from_slice(&16_u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&(data_bytes as u32).to_le_bytes());
        bytes.extend(std::iter::repeat_n(0x2A, data_bytes));
        fs::write(path, bytes).expect("write wav");
    }

    fn mp4_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut output = Vec::with_capacity(payload.len() + 8);
        output.extend_from_slice(&((payload.len() + 8) as u32).to_be_bytes());
        output.extend_from_slice(kind);
        output.extend_from_slice(payload);
        output
    }

    fn write_mp4(path: &Path, width: u32, height: u32, media_bytes: usize) {
        let ftyp = mp4_box(b"ftyp", b"isom\0\0\0\0isom");
        let mut tkhd_payload = vec![0_u8; 84];
        let tail = tkhd_payload.len() - 8;
        tkhd_payload[tail..tail + 4].copy_from_slice(&(width << 16).to_be_bytes());
        tkhd_payload[tail + 4..tail + 8].copy_from_slice(&(height << 16).to_be_bytes());
        let trak = mp4_box(b"trak", &mp4_box(b"tkhd", &tkhd_payload));
        let moov = mp4_box(b"moov", &trak);
        let mdat = mp4_box(b"mdat", &vec![0x5A; media_bytes]);
        let mut output = Vec::new();
        output.extend_from_slice(&ftyp);
        output.extend_from_slice(&moov);
        output.extend_from_slice(&mdat);
        fs::write(path, output).expect("write mp4");
    }

    fn mark_old(path: &Path) {
        let file = OpenOptions::new()
            .write(true)
            .open(path)
            .expect("open evidence");
        file.set_modified(SystemTime::now() - std::time::Duration::from_secs(10_800))
            .expect("set old modified time");
    }

    fn assert_persistence(result: CompatibilityLabResult<impl fmt::Debug>, expected: &str) {
        let error = result.expect_err("operation must fail");
        assert!(
            matches!(error, CompatibilityLabError::Persistence(_)),
            "unexpected error: {error}"
        );
        assert!(
            error.to_string().contains(expected),
            "unexpected error text: {error}"
        );
    }

    #[test]
    fn start_run_initializes_thirteen_stages_and_selection_is_mutable_until_dispatch() {
        let workspace = Workspace::new("init");
        let now = fixed_past_time();
        let service = service_at(&workspace, now);
        let mut spec = request(CompatibilityLabEngine::Kr2);
        spec.start_file.clear();
        let run = service.start_run(&spec).expect("start run");
        assert_eq!(run.stages.len(), 13);
        assert_eq!(run.runtime_component_id.as_deref(), Some("krkr"));
        assert_eq!(
            run.stage(CompatibilityLabStageId::GameSelection)
                .unwrap()
                .status,
            CompatibilityLabStageStatus::Satisfied
        );
        assert_eq!(
            run.stage(CompatibilityLabStageId::EngineSelection)
                .unwrap()
                .status,
            CompatibilityLabStageStatus::Satisfied
        );
        assert_eq!(
            run.stage(CompatibilityLabStageId::StartFileSelection)
                .unwrap()
                .status,
            CompatibilityLabStageStatus::Pending
        );
        assert_eq!(run.outcome(), CompatibilityLabOutcome::Incomplete);

        let selected = service
            .select_engine_and_start_file(
                &run,
                CompatibilityLabEngine::Windows,
                "launch.exe",
                true,
                true,
            )
            .expect("select engine and entry");
        assert_eq!(selected.engine_id, "windows");
        assert_eq!(selected.engine_label, "Wine");
        assert_eq!(selected.runtime_component_id.as_deref(), Some("wine"));
        assert_eq!(selected.start_file, "launch.exe");
        assert_eq!(
            selected
                .stage(CompatibilityLabStageId::StartFileSelection)
                .unwrap()
                .status,
            CompatibilityLabStageStatus::Satisfied
        );
        assert_eq!(service.restore_runs().expect("restore").len(), 1);

        let raw: Value =
            serde_json::from_slice(&fs::read(workspace.store_path()).unwrap()).unwrap();
        assert_eq!(raw["schemaVersion"], 2);
        assert_eq!(
            raw["runs"][0]["startedAt"].as_str().unwrap().ends_with('Z'),
            true
        );
        assert!(raw["runs"][0].get("dispatchCount").is_some());
        assert_eq!(
            runtime_component_supported_on_host("wine", "windows"),
            false
        );
        assert_eq!(runtime_component_supported_on_host("wine", "android"), true);
        assert_eq!(
            runtime_component_supported_on_host("easyrpg", "windows"),
            true
        );
        assert_eq!(
            runtime_component_supported_on_host("easyrpg", "android"),
            false
        );
    }

    #[test]
    fn strict_storage_rejects_corruption_old_schema_unknown_fields_and_duplicate_keys() {
        let workspace = Workspace::new("schema");
        let store = CompatibilityLabStore::at(workspace.store_path());
        fs::create_dir_all(workspace.store_path().parent().unwrap()).unwrap();

        fs::write(workspace.store_path(), b"{").unwrap();
        assert_persistence(store.restore_runs(), "不是有效 JSON");

        fs::write(workspace.store_path(), br#"{"schemaVersion":1,"runs":[]}"#).unwrap();
        assert_persistence(store.restore_runs(), "版本不受支持：1");

        fs::write(
            workspace.store_path(),
            br#"{"schemaVersion":2,"runs":[],"extra":true}"#,
        )
        .unwrap();
        assert_persistence(store.restore_runs(), "未知字段：extra");

        fs::write(
            workspace.store_path(),
            br#"{"schemaVersion":2,"runs":[],"runs":[]}"#,
        )
        .unwrap();
        assert_persistence(store.restore_runs(), "重复字段：runs");
        fs::remove_file(workspace.store_path()).unwrap();

        let now = fixed_past_time();
        let service = service_at(&workspace, now);
        let run = service
            .start_run(&request(CompatibilityLabEngine::Kr2))
            .unwrap();
        let mut raw: Value =
            serde_json::from_slice(&fs::read(workspace.store_path()).unwrap()).unwrap();
        raw["runs"][0]["unexpected"] = json!(1);
        fs::write(workspace.store_path(), serde_json::to_vec(&raw).unwrap()).unwrap();
        assert_persistence(store.restore_runs(), "未知字段：unexpected");

        let mut raw: Value = serde_json::to_value(run).unwrap();
        raw.as_object_mut().unwrap().remove("dispatchCount");
        fs::write(
            workspace.store_path(),
            serde_json::to_vec(&json!({"schemaVersion":2,"runs":[raw]})).unwrap(),
        )
        .unwrap();
        assert_persistence(store.restore_runs(), "缺少字段：dispatchCount");
    }

    #[test]
    fn store_bounds_forty_runs_and_sorts_newest_first() {
        let workspace = Workspace::new("bounded");
        let now = fixed_past_time();
        let service = service_at(&workspace, now);
        let base = service
            .start_run(&request(CompatibilityLabEngine::Kr2))
            .unwrap();
        let mut runs = Vec::new();
        for index in 0..45 {
            let mut run = base.clone();
            run.id = format!("lab-sort-{index}");
            run.started_at = base.started_at - TimeDuration::seconds(index);
            run.updated_at = run.started_at;
            runs.push(run);
        }
        let saved = service.store().save_runs(&runs).expect("save bounded runs");
        assert_eq!(saved.len(), 40);
        let restored = service.restore_runs().expect("restore bounded runs");
        assert_eq!(restored.len(), 40);
        assert!(
            restored
                .windows(2)
                .all(|pair| pair[0].started_at >= pair[1].started_at)
        );
        assert_eq!(restored.first().unwrap().id, "lab-sort-0");
        assert_eq!(restored.last().unwrap().id, "lab-sort-39");
    }

    #[test]
    fn dispatch_records_exact_counts_failures_and_seals_engine_selection() {
        let workspace = Workspace::new("dispatch");
        let service = service_at(&workspace, fixed_past_time());
        let run = service
            .start_run(&request(CompatibilityLabEngine::Kr2))
            .unwrap();
        let calls = Cell::new(0_u32);
        let dispatched = service
            .dispatch_launch(&run, || {
                calls.set(calls.get() + 1);
                Ok(LaunchOutcome::default())
            })
            .expect("dispatch");
        assert_eq!(calls.get(), 1);
        assert_eq!(dispatched.dispatch_count, 1);
        assert_eq!(
            dispatched
                .stage(CompatibilityLabStageId::Dispatch)
                .unwrap()
                .status,
            CompatibilityLabStageStatus::Satisfied
        );
        assert_eq!(
            dispatched
                .stage(CompatibilityLabStageId::FirstFrame)
                .unwrap()
                .status,
            CompatibilityLabStageStatus::Pending
        );
        assert_eq!(
            dispatched
                .automated_observations_for(CompatibilityLabAutomatedSignal::LaunchDispatched)
                .len(),
            1
        );
        assert!(
            dispatched
                .automated_observations_for(
                    CompatibilityLabAutomatedSignal::RuntimeFirstFrameVerified
                )
                .is_empty()
        );

        let error = service
            .dispatch_launch(&dispatched, || Err("cannot spawn".into()))
            .expect_err("failed dispatch must error");
        assert!(matches!(error, CompatibilityLabError::Launch(_)));
        let persisted = service.restore_runs().unwrap().remove(0);
        assert_eq!(persisted.dispatch_count, 1);
        assert_eq!(
            persisted
                .stage(CompatibilityLabStageId::Dispatch)
                .unwrap()
                .status,
            CompatibilityLabStageStatus::Failed
        );
        assert_eq!(
            persisted
                .automated_observations_for(CompatibilityLabAutomatedSignal::LaunchDispatched)
                .len(),
            2
        );

        let sealed = service
            .select_engine_and_start_file(
                &persisted,
                CompatibilityLabEngine::Ons,
                "other.exe",
                true,
                true,
            )
            .expect_err("dispatched run is sealed");
        assert!(matches!(sealed, CompatibilityLabError::Evidence(_)));

        let forbidden = service
            .record_runtime_signal(
                &run,
                CompatibilityLabAutomatedSignal::LaunchDispatched,
                CompatibilityLabStageStatus::Satisfied,
                "forged",
            )
            .expect_err("dispatch signal is reserved for dispatch_launch");
        assert!(matches!(forbidden, CompatibilityLabError::InvalidInput(_)));
    }

    #[test]
    fn automated_first_frame_signal_is_audit_only_and_never_replaces_manual_observation() {
        let workspace = Workspace::new("audit-signal");
        let service = service_at(&workspace, fixed_past_time());
        let run = service
            .start_run(&request(CompatibilityLabEngine::Kr2))
            .unwrap();
        let runtime_true = service
            .dispatch_launch(&run, || {
                Ok(LaunchOutcome {
                    first_frame_verified_by_runtime: Some(true),
                    detail: Some("test runtime".into()),
                })
            })
            .unwrap();
        let audit = runtime_true
            .automated_observations_for(CompatibilityLabAutomatedSignal::RuntimeFirstFrameVerified);
        assert_eq!(audit.len(), 1);
        assert_eq!(audit[0].stage_id, None);
        assert_eq!(audit[0].status, CompatibilityLabStageStatus::Satisfied);
        assert_eq!(
            runtime_true
                .stage(CompatibilityLabStageId::FirstFrame)
                .unwrap()
                .status,
            CompatibilityLabStageStatus::Pending
        );
        assert!(
            runtime_true
                .manual_observation_for(CompatibilityLabStageId::FirstFrame)
                .is_none()
        );
        assert_eq!(runtime_true.outcome(), CompatibilityLabOutcome::Incomplete);

        let runtime_false = service
            .dispatch_launch(&runtime_true, || {
                Ok(LaunchOutcome {
                    first_frame_verified_by_runtime: Some(false),
                    detail: None,
                })
            })
            .unwrap();
        assert_eq!(
            runtime_false
                .stage(CompatibilityLabStageId::FirstFrame)
                .unwrap()
                .status,
            CompatibilityLabStageStatus::Failed
        );
        assert_eq!(runtime_false.outcome(), CompatibilityLabOutcome::Failed);
    }

    #[test]
    fn evidence_probe_uses_content_and_enforces_dimensions_bytes_and_media_payload() {
        let workspace = Workspace::new("probe");
        let png = workspace.path("capture.png");
        let fake_png = workspace.path("fake.png");
        let tiny_png = workspace.path("tiny.png");
        let renamed_png = workspace.path("capture.txt");
        let wav = workspace.path("audio.wav");
        let small_wav = workspace.path("small.wav");
        let mp4 = workspace.path("input.mp4");
        let small_mp4 = workspace.path("small.mp4");
        write_png(&png, 320, 240);
        write_png(&tiny_png, 120, 80);
        fs::write(&fake_png, vec![b'x'; 1024]).unwrap();
        fs::copy(&png, &renamed_png).unwrap();
        write_wav(&wav, 4096);
        write_wav(&small_wav, 1024);
        write_mp4(&mp4, 320, 240, 8200);
        write_mp4(&small_mp4, 320, 240, 1024);

        let image_report = probe_evidence_artifact(png.to_str().unwrap());
        assert!(image_report.is_valid, "{image_report:?}");
        assert_eq!(image_report.kind, Some(CompatibilityLabEvidenceKind::Image));
        assert_eq!(
            (image_report.width, image_report.height),
            (Some(320), Some(240))
        );
        assert!(
            probe_evidence_artifact(fake_png.to_str().unwrap())
                .reason
                .contains("不是可校验")
        );
        assert!(
            probe_evidence_artifact(tiny_png.to_str().unwrap())
                .reason
                .contains("画面尺寸不足")
        );
        assert!(
            probe_evidence_artifact(renamed_png.to_str().unwrap())
                .reason
                .contains("扩展名")
        );
        assert!(probe_evidence_artifact(wav.to_str().unwrap()).is_valid);
        assert!(
            probe_evidence_artifact(small_wav.to_str().unwrap())
                .reason
                .contains("音频证据文件过小")
        );
        let video_report = probe_evidence_artifact(mp4.to_str().unwrap());
        assert!(video_report.is_valid, "{video_report:?}");
        assert_eq!(video_report.kind, Some(CompatibilityLabEvidenceKind::Video));
        assert!(
            probe_evidence_artifact(small_mp4.to_str().unwrap())
                .reason
                .contains("媒体数据")
        );
    }

    #[test]
    fn manual_observation_gates_details_dispatch_audio_reuse_and_stale_evidence() {
        let workspace = Workspace::new("manual-gates");
        let png1 = workspace.path("first.png");
        let png2 = workspace.path("exit.png");
        let png3 = workspace.path("second.png");
        let stale_png = workspace.path("stale.png");
        let wav = workspace.path("sound.wav");
        let mp4 = workspace.path("input.mp4");
        write_png(&png1, 320, 240);
        write_png(&png2, 320, 240);
        write_png(&png3, 320, 240);
        write_png(&stale_png, 320, 240);
        mark_old(&stale_png);
        write_wav(&wav, 4096);
        write_mp4(&mp4, 320, 240, 8200);

        let service = service_at(&workspace, fixed_past_time());
        let mut run = service
            .start_run(&request(CompatibilityLabEngine::Kr2))
            .unwrap();
        run = service
            .mark_runtime_not_required(&run, "测试运行链无需下载运行组件")
            .unwrap();

        let too_early = service
            .record_manual_observation(
                &run,
                CompatibilityLabStageId::FirstFrame,
                CompatibilityLabStageStatus::Satisfied,
                "看到画面",
                Some(png1.to_str().unwrap()),
                false,
            )
            .expect_err("dispatch is required first");
        assert!(too_early.to_string().contains("需要先完成 1 次"));

        run = service
            .dispatch_launch(&run, || Ok(LaunchOutcome::default()))
            .unwrap();
        let empty_detail = service
            .record_manual_observation(
                &run,
                CompatibilityLabStageId::FirstFrame,
                CompatibilityLabStageStatus::Satisfied,
                " ",
                Some(png1.to_str().unwrap()),
                false,
            )
            .expect_err("detail is required");
        assert!(empty_detail.to_string().contains("观察说明"));

        run = service
            .record_manual_observation(
                &run,
                CompatibilityLabStageId::FirstFrame,
                CompatibilityLabStageStatus::Satisfied,
                "看到首个有效画面",
                Some(png1.to_str().unwrap()),
                false,
            )
            .unwrap();

        let wrong_kind = service
            .record_manual_observation(
                &run,
                CompatibilityLabStageId::Input,
                CompatibilityLabStageStatus::Satisfied,
                "按钮响应",
                Some(png2.to_str().unwrap()),
                false,
            )
            .expect_err("input requires video");
        assert!(wrong_kind.to_string().contains("需要 video"));

        let missing_hearing = service
            .record_manual_observation(
                &run,
                CompatibilityLabStageId::Audio,
                CompatibilityLabStageStatus::Satisfied,
                "听到声音",
                Some(wav.to_str().unwrap()),
                false,
            )
            .expect_err("audio requires explicit declaration");
        assert!(missing_hearing.to_string().contains("确实听到声音"));

        run = service
            .record_manual_observation(
                &run,
                CompatibilityLabStageId::Audio,
                CompatibilityLabStageStatus::Satisfied,
                "听到声音",
                Some(wav.to_str().unwrap()),
                true,
            )
            .unwrap();
        run = service
            .record_manual_observation(
                &run,
                CompatibilityLabStageId::Input,
                CompatibilityLabStageStatus::Satisfied,
                "按键有响应",
                Some(mp4.to_str().unwrap()),
                false,
            )
            .unwrap();

        let stale = service
            .record_manual_observation(
                &run,
                CompatibilityLabStageId::NormalExit,
                CompatibilityLabStageStatus::Satisfied,
                "退出",
                Some(stale_png.to_str().unwrap()),
                false,
            )
            .expect_err("old evidence must fail");
        assert!(stale.to_string().contains("旧证据"));

        let reused = service
            .record_manual_observation(
                &run,
                CompatibilityLabStageId::NormalExit,
                CompatibilityLabStageStatus::Satisfied,
                "退出",
                Some(png1.to_str().unwrap()),
                false,
            )
            .expect_err("static evidence cannot be reused");
        assert!(reused.to_string().contains("复用于多个阶段"));

        run = service
            .record_manual_observation(
                &run,
                CompatibilityLabStageId::NormalExit,
                CompatibilityLabStageStatus::Satisfied,
                "正常退出",
                Some(png2.to_str().unwrap()),
                false,
            )
            .unwrap();
        let needs_second_dispatch = service
            .record_manual_observation(
                &run,
                CompatibilityLabStageId::SecondLaunch,
                CompatibilityLabStageStatus::Satisfied,
                "第二次启动",
                Some(png3.to_str().unwrap()),
                false,
            )
            .expect_err("second launch needs two dispatches");
        assert!(
            needs_second_dispatch
                .to_string()
                .contains("需要先完成 2 次")
        );

        run = service
            .dispatch_launch(&run, || Ok(LaunchOutcome::default()))
            .unwrap();
        run = service
            .record_manual_observation(
                &run,
                CompatibilityLabStageId::SecondLaunch,
                CompatibilityLabStageStatus::Satisfied,
                "第二次启动仍可复用",
                Some(png3.to_str().unwrap()),
                false,
            )
            .unwrap();
        assert_eq!(run.dispatch_count, 2);
        assert_eq!(run.manual_observations().len(), 5);
        assert_eq!(run.outcome(), CompatibilityLabOutcome::Incomplete);
    }

    #[test]
    fn export_recomputes_evidence_and_failed_validation_marks_export_failed() {
        let workspace = Workspace::new("export-reject");
        let png = workspace.path("first.png");
        write_png(&png, 320, 240);
        let service = service_at(&workspace, fixed_past_time());
        let run = service
            .start_run(&request(CompatibilityLabEngine::Kr2))
            .unwrap();
        let run = service
            .mark_runtime_not_required(&run, "测试内置运行链")
            .unwrap();
        let run = service
            .dispatch_launch(&run, || Ok(LaunchOutcome::default()))
            .unwrap();
        let run = service
            .record_manual_observation(
                &run,
                CompatibilityLabStageId::FirstFrame,
                CompatibilityLabStageStatus::Satisfied,
                "首帧",
                Some(png.to_str().unwrap()),
                false,
            )
            .unwrap();
        let mut bytes = fs::read(&png).unwrap();
        bytes.push(0);
        fs::write(&png, bytes).unwrap();
        assert!(run.outcome() == CompatibilityLabOutcome::Incomplete);
        assert!(!evidence_problems(&run).is_empty());

        let error = service
            .export_run(&run)
            .expect_err("tampered evidence blocks export");
        assert!(matches!(error, CompatibilityLabError::Evidence(_)));
        assert!(error.to_string().contains("证据导出被拒绝"));
        let persisted = service.restore_runs().unwrap().remove(0);
        assert_eq!(
            persisted
                .stage(CompatibilityLabStageId::EvidenceExport)
                .unwrap()
                .status,
            CompatibilityLabStageStatus::Failed
        );
        assert!(persisted.evidence_path.is_none());
        let export_path = workspace
            .root
            .join("app-data")
            .join(COMPATIBILITY_LAB_EVIDENCE_DIRECTORY)
            .join(&run.id)
            .join("run.json");
        assert!(!export_path.exists());
    }

    #[test]
    fn complete_run_exports_recomputable_bilingual_audit_document_and_backfills_run() {
        let workspace = Workspace::new("export-pass");
        let png1 = workspace.path("first.png");
        let png2 = workspace.path("exit.png");
        let png3 = workspace.path("second.png");
        let wav = workspace.path("audio.wav");
        let mp4 = workspace.path("input.mp4");
        write_png(&png1, 320, 240);
        write_png(&png2, 640, 480);
        write_png(&png3, 320, 240);
        write_wav(&wav, 8192);
        write_mp4(&mp4, 640, 360, 9000);

        let service = service_at(&workspace, fixed_past_time());
        let mut run = service
            .start_run(&request(CompatibilityLabEngine::Kr2))
            .unwrap();
        run = service
            .record_runtime_signal(
                &run,
                CompatibilityLabAutomatedSignal::RuntimeChecked,
                CompatibilityLabStageStatus::Satisfied,
                "真实组件检查成功",
            )
            .unwrap();
        run = service
            .record_runtime_signal(
                &run,
                CompatibilityLabAutomatedSignal::RuntimeInstalled,
                CompatibilityLabStageStatus::Satisfied,
                "真实组件安装成功",
            )
            .unwrap();
        run = service
            .record_runtime_signal(
                &run,
                CompatibilityLabAutomatedSignal::RuntimeUpdated,
                CompatibilityLabStageStatus::NotRequired,
                "本地与远端版本一致",
            )
            .unwrap();
        run = service
            .dispatch_launch(&run, || Ok(LaunchOutcome::unknown("desktop dispatch")))
            .unwrap();
        run = service
            .dispatch_launch(&run, || Ok(LaunchOutcome::default()))
            .unwrap();
        run = service
            .record_manual_observation(
                &run,
                CompatibilityLabStageId::FirstFrame,
                CompatibilityLabStageStatus::Satisfied,
                "首帧可见",
                Some(png1.to_str().unwrap()),
                false,
            )
            .unwrap();
        run = service
            .record_manual_observation(
                &run,
                CompatibilityLabStageId::Input,
                CompatibilityLabStageStatus::Satisfied,
                "输入有响应",
                Some(mp4.to_str().unwrap()),
                false,
            )
            .unwrap();
        run = service
            .record_manual_observation(
                &run,
                CompatibilityLabStageId::Audio,
                CompatibilityLabStageStatus::Satisfied,
                "听到 BGM",
                Some(wav.to_str().unwrap()),
                true,
            )
            .unwrap();
        run = service
            .record_manual_observation(
                &run,
                CompatibilityLabStageId::NormalExit,
                CompatibilityLabStageStatus::Satisfied,
                "正常退出",
                Some(png2.to_str().unwrap()),
                false,
            )
            .unwrap();
        run = service
            .record_manual_observation(
                &run,
                CompatibilityLabStageId::SecondLaunch,
                CompatibilityLabStageStatus::Satisfied,
                "二次启动成功",
                Some(png3.to_str().unwrap()),
                false,
            )
            .unwrap();
        assert_eq!(run.outcome(), CompatibilityLabOutcome::Incomplete);
        assert!(evidence_problems(&run).is_empty());

        let exported = service.export_run(&run).expect("export complete run");
        assert_eq!(
            exported
                .stage(CompatibilityLabStageId::EvidenceExport)
                .unwrap()
                .status,
            CompatibilityLabStageStatus::Satisfied
        );
        assert_eq!(exported.outcome(), CompatibilityLabOutcome::Passed);
        let export_path = PathBuf::from(exported.evidence_path.as_deref().unwrap());
        let normalized = export_path.to_string_lossy().replace('\\', "/");
        assert!(normalized.ends_with(&format!("compatibility-lab/{}/run.json", exported.id)));
        assert!(export_path.is_file());

        let document: Value = serde_json::from_slice(&fs::read(&export_path).unwrap()).unwrap();
        assert_eq!(document["schemaVersion"], 2);
        assert_eq!(document["kind"], COMPATIBILITY_LAB_EVIDENCE_KIND);
        assert_eq!(document["runId"], exported.id);
        assert_eq!(document["sessionId"], exported.session_id);
        assert_eq!(document["outcome"], "passed");
        assert_eq!(document["dispatchCount"], 2);
        assert_eq!(document["stages"].as_array().unwrap().len(), 13);
        let automated = document["automatedSignals"].as_array().unwrap();
        assert!(automated.len() >= 4);
        assert!(
            automated
                .iter()
                .all(|entry| entry["observationSource"] == "automatedSignal")
        );
        let manual = document["manualObservations"].as_array().unwrap();
        assert_eq!(manual.len(), 5);
        assert!(
            manual
                .iter()
                .all(|entry| entry["observationSource"] == "manualObserved")
        );
        assert!(
            manual
                .iter()
                .all(|entry| entry["evidenceValidation"]["validated"] == true)
        );
        let first = manual
            .iter()
            .find(|entry| entry["stageId"] == "firstFrame")
            .unwrap();
        assert_eq!(first["evidenceValidation"]["kind"], "image");
        assert_eq!(first["evidenceValidation"]["width"], 320);
        assert_eq!(first["evidenceValidation"]["height"], 240);

        let restored = service.restore_runs().unwrap().remove(0);
        assert_eq!(restored.evidence_path, exported.evidence_path);
        assert_eq!(
            restored
                .stage(CompatibilityLabStageId::EvidenceExport)
                .unwrap()
                .status,
            CompatibilityLabStageStatus::Satisfied
        );
        assert_eq!(restored.outcome(), CompatibilityLabOutcome::Passed);

        let mut forged = restored
            .manual_observation_for(CompatibilityLabStageId::FirstFrame)
            .unwrap()
            .clone();
        forged.evidence_path = Some(export_path.to_string_lossy().into_owned());
        forged.evidence_bytes = Some(fs::metadata(&export_path).unwrap().len());
        let audit =
            validate_manual_evidence(CompatibilityLabStageId::FirstFrame, &forged, &restored);
        assert!(!audit.is_valid);
        assert!(audit.reason.contains("审计文件"));
    }
}
