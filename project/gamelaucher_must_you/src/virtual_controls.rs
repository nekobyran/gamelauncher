//! Virtual control profile models, validation and JSON-backed persistence.

use std::{
    collections::HashSet,
    fmt, fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub const PROFILE_CODEC: &str = "gamelaucher.virtual-control-profile.v2";
pub const PROFILE_LIST_CODEC: &str = "gamelaucher.virtual-control-profiles.v2";
pub const SCHEMA_VERSION: i32 = 2;
const STORE_FILE_NAME: &str = "virtual-controls.json";
const MAX_TIMING_MS: i32 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VirtualControlElementType {
    Button,
    Joystick,
    Touchpad,
    Dpad,
    Group,
}

impl VirtualControlElementType {
    pub const ALL: [Self; 5] = [
        Self::Button,
        Self::Joystick,
        Self::Touchpad,
        Self::Dpad,
        Self::Group,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Button => "button",
            Self::Joystick => "joystick",
            Self::Touchpad => "touchpad",
            Self::Dpad => "dpad",
            Self::Group => "group",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Button => "按钮",
            Self::Joystick => "摇杆",
            Self::Touchpad => "触摸板",
            Self::Dpad => "十字键",
            Self::Group => "组合键",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }

    fn from_storage_name(name: Option<&str>) -> Self {
        name.and_then(Self::from_name).unwrap_or(Self::Button)
    }

    pub fn default_corner_radius_ratio(self) -> f64 {
        match self {
            Self::Button | Self::Joystick => 1.0,
            Self::Touchpad => 0.18,
            Self::Dpad => 0.28,
            Self::Group => 0.32,
        }
    }
}

impl Default for VirtualControlElementType {
    fn default() -> Self {
        Self::Button
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VirtualControlMacroStepType {
    KeyDown,
    KeyUp,
    KeyTap,
    Wait,
    Swipe,
    MultiPointTap,
    MultiPointSwipe,
}

impl VirtualControlMacroStepType {
    pub const ALL: [Self; 7] = [
        Self::KeyDown,
        Self::KeyUp,
        Self::KeyTap,
        Self::Wait,
        Self::Swipe,
        Self::MultiPointTap,
        Self::MultiPointSwipe,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::KeyDown => "keyDown",
            Self::KeyUp => "keyUp",
            Self::KeyTap => "keyTap",
            Self::Wait => "wait",
            Self::Swipe => "swipe",
            Self::MultiPointTap => "multiPointTap",
            Self::MultiPointSwipe => "multiPointSwipe",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::KeyDown => "按下按键",
            Self::KeyUp => "释放按键",
            Self::KeyTap => "点击按键",
            Self::Wait => "等待",
            Self::Swipe => "滑动",
            Self::MultiPointTap => "多点点击",
            Self::MultiPointSwipe => "多点滑动",
        }
    }

    pub fn uses_keys(self) -> bool {
        matches!(self, Self::KeyDown | Self::KeyUp | Self::KeyTap)
    }

    pub fn uses_paths(self) -> bool {
        matches!(
            self,
            Self::Swipe | Self::MultiPointTap | Self::MultiPointSwipe
        )
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }

    fn from_storage_name(name: Option<&str>) -> Self {
        name.and_then(Self::from_name).unwrap_or(Self::Wait)
    }
}

impl Default for VirtualControlMacroStepType {
    fn default() -> Self {
        Self::Wait
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VirtualControlMacroPoint {
    #[serde(default = "default_point_coordinate")]
    pub x: f64,
    #[serde(default = "default_point_coordinate")]
    pub y: f64,
}

impl Default for VirtualControlMacroPoint {
    fn default() -> Self {
        Self { x: 0.5, y: 0.5 }
    }
}

impl VirtualControlMacroPoint {
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn normalized(&self) -> Self {
        Self {
            x: clamp_f64(self.x, 0.0, 1.0),
            y: clamp_f64(self.y, 0.0, 1.0),
        }
    }

    pub fn normalize(&mut self) {
        *self = self.normalized();
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VirtualControlMacroPath {
    #[serde(default)]
    pub points: Vec<VirtualControlMacroPoint>,
}

impl VirtualControlMacroPath {
    pub fn new(points: Vec<VirtualControlMacroPoint>) -> Self {
        Self { points }
    }

    pub fn normalized(&self) -> Self {
        Self {
            points: self
                .points
                .iter()
                .take(64)
                .map(VirtualControlMacroPoint::normalized)
                .collect(),
        }
    }

    pub fn normalize(&mut self) {
        *self = self.normalized();
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VirtualControlMacroStep {
    #[serde(default = "default_step_id")]
    pub id: String,
    #[serde(rename = "type", default)]
    pub r#type: VirtualControlMacroStepType,
    #[serde(default)]
    pub keys: Vec<String>,
    #[serde(default)]
    pub paths: Vec<VirtualControlMacroPath>,
    #[serde(default, deserialize_with = "deserialize_integral_i32")]
    pub interval_ms: i32,
    #[serde(
        default = "default_step_duration",
        deserialize_with = "deserialize_integral_i32"
    )]
    pub duration_ms: i32,
}

impl Default for VirtualControlMacroStep {
    fn default() -> Self {
        Self {
            id: default_step_id(),
            r#type: VirtualControlMacroStepType::Wait,
            keys: Vec::new(),
            paths: Vec::new(),
            interval_ms: 0,
            duration_ms: default_step_duration(),
        }
    }
}

impl VirtualControlMacroStep {
    pub const MAX_TIMING_MS: i32 = MAX_TIMING_MS;

    pub fn defaults(r#type: VirtualControlMacroStepType, id: &str) -> Self {
        let center = VirtualControlMacroPoint::new(0.5, 0.5);
        let start = VirtualControlMacroPoint::new(0.25, 0.5);
        let end = VirtualControlMacroPoint::new(0.75, 0.5);
        let mut step = Self {
            id: id.to_owned(),
            r#type,
            keys: Vec::new(),
            paths: Vec::new(),
            interval_ms: 0,
            duration_ms: 80,
        };
        match r#type {
            VirtualControlMacroStepType::KeyDown | VirtualControlMacroStepType::KeyUp => {
                step.keys.push("space".into());
                step.duration_ms = 0;
            }
            VirtualControlMacroStepType::KeyTap => {
                step.keys.push("space".into());
            }
            VirtualControlMacroStepType::Wait => {
                step.duration_ms = 120;
            }
            VirtualControlMacroStepType::Swipe => {
                step.duration_ms = 300;
                step.paths.push(VirtualControlMacroPath::new(vec![
                    start.clone(),
                    end.clone(),
                ]));
            }
            VirtualControlMacroStepType::MultiPointTap => {
                step.paths
                    .push(VirtualControlMacroPath::new(vec![start.clone()]));
                step.paths
                    .push(VirtualControlMacroPath::new(vec![end.clone()]));
            }
            VirtualControlMacroStepType::MultiPointSwipe => {
                step.duration_ms = 300;
                step.paths.push(VirtualControlMacroPath::new(vec![
                    start.clone(),
                    center.clone(),
                ]));
                step.paths
                    .push(VirtualControlMacroPath::new(vec![end.clone(), center]));
            }
        }
        step
    }

    pub fn normalized(&self) -> Self {
        let trimmed_id = self.id.trim();
        let id = if trimmed_id.is_empty() {
            "step".to_owned()
        } else {
            trimmed_id.to_owned()
        };
        let mut keys = Vec::new();
        let mut seen_keys = HashSet::new();
        for key in &self.keys {
            let value = key.trim().to_lowercase();
            if !value.is_empty() && seen_keys.insert(value.clone()) {
                keys.push(value);
                if keys.len() == 16 {
                    break;
                }
            }
        }
        Self {
            id,
            r#type: self.r#type,
            keys,
            paths: self
                .paths
                .iter()
                .take(10)
                .map(VirtualControlMacroPath::normalized)
                .collect(),
            interval_ms: self.interval_ms.clamp(0, MAX_TIMING_MS),
            duration_ms: self.duration_ms.clamp(0, MAX_TIMING_MS),
        }
    }

    pub fn normalize(&mut self) {
        *self = self.normalized();
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VirtualControlMacro {
    #[serde(default)]
    pub steps: Vec<VirtualControlMacroStep>,
    #[serde(
        default = "default_loop_count",
        deserialize_with = "deserialize_integral_i32"
    )]
    pub loop_count: i32,
    #[serde(default)]
    pub infinite_loop: bool,
}

impl Default for VirtualControlMacro {
    fn default() -> Self {
        Self {
            steps: Vec::new(),
            loop_count: default_loop_count(),
            infinite_loop: false,
        }
    }
}

impl VirtualControlMacro {
    pub fn quick_tap(key: &str) -> Self {
        Self {
            steps: vec![VirtualControlMacroStep {
                id: "step_1".into(),
                r#type: VirtualControlMacroStepType::KeyTap,
                keys: vec![key.to_owned()],
                paths: Vec::new(),
                interval_ms: 0,
                duration_ms: 80,
            }],
            loop_count: 1,
            infinite_loop: false,
        }
    }

    pub fn execution_count(&self) -> Option<i32> {
        (!self.infinite_loop).then_some(self.loop_count)
    }

    pub fn normalized(&self) -> Self {
        let mut ids = HashSet::new();
        let mut steps = Vec::new();
        for step in self.steps.iter().take(256) {
            let mut normalized = step.normalized();
            let base_id = normalized.id.clone();
            if !ids.insert(base_id.clone()) {
                let mut suffix = 2_u64;
                let next_id = loop {
                    let candidate = format!("{base_id}_{suffix}");
                    if ids.insert(candidate.clone()) {
                        break candidate;
                    }
                    suffix += 1;
                };
                normalized.id = next_id;
            }
            steps.push(normalized);
        }
        Self {
            steps,
            loop_count: self.loop_count.clamp(1, 9999),
            infinite_loop: self.infinite_loop,
        }
    }

    pub fn normalize(&mut self) {
        *self = self.normalized();
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VirtualControlElement {
    pub id: String,
    #[serde(rename = "type")]
    pub r#type: VirtualControlElementType,
    pub label: String,
    pub action: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub layer: i32,
    pub opacity: f64,
    pub corner_radius_ratio: f64,
    pub icon_id: Option<String>,
    #[serde(rename = "macro")]
    pub r#macro: Option<VirtualControlMacro>,
}

impl<'de> Deserialize<'de> for VirtualControlElement {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = Value::deserialize(deserializer)?;
        Self::from_storage_value(&value)
            .ok_or_else(|| serde::de::Error::custom("虚拟控制元素必须是 JSON 对象"))
    }
}

impl Default for VirtualControlElement {
    fn default() -> Self {
        Self {
            id: "control".into(),
            r#type: VirtualControlElementType::Button,
            label: "按钮".into(),
            action: "enter".into(),
            x: 0.1,
            y: 0.1,
            width: 0.12,
            height: 0.12,
            layer: 0,
            opacity: default_opacity(),
            corner_radius_ratio: 1.0,
            icon_id: None,
            r#macro: None,
        }
    }
}

impl VirtualControlElement {
    pub fn has_macro(&self) -> bool {
        self.r#macro.is_some()
    }

    pub fn normalized(&self) -> Self {
        let next_width = if self.width > 0.0 {
            clamp_f64(self.width, 0.0, 0.8)
        } else {
            0.06
        };
        let next_height = if self.height > 0.0 {
            clamp_f64(self.height, 0.0, 0.8)
        } else {
            0.06
        };
        let icon_id = self
            .icon_id
            .as_ref()
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        Self {
            id: self.id.clone(),
            r#type: self.r#type,
            label: self.label.clone(),
            action: self.action.clone(),
            x: clamp_f64(self.x, 0.0, 1.0 - next_width),
            y: clamp_f64(self.y, 0.0, 1.0 - next_height),
            width: next_width,
            height: next_height,
            layer: self.layer.clamp(0, 99),
            opacity: clamp_f64(self.opacity, 0.15, 1.0),
            corner_radius_ratio: clamp_f64(self.corner_radius_ratio, 0.0, 1.0),
            icon_id,
            r#macro: self.r#macro.as_ref().map(VirtualControlMacro::normalized),
        }
    }

    pub fn normalize(&mut self) {
        *self = self.normalized();
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct VirtualControlProfile {
    pub id: String,
    pub name: String,
    pub elements: Vec<VirtualControlElement>,
    pub is_applied: bool,
    pub version: i32,
    pub modified_at_iso: String,
    pub alternate_profiles: Vec<VirtualControlProfile>,
    pub reserved_bottom_fraction: f64,
}

impl Default for VirtualControlProfile {
    fn default() -> Self {
        Self::default_profile()
    }
}

impl VirtualControlProfile {
    pub const SCHEMA_VERSION: i32 = SCHEMA_VERSION;
    pub const CODEC: &'static str = PROFILE_CODEC;

    pub fn default_profile() -> Self {
        Self {
            id: "default".into(),
            name: "通用布局".into(),
            elements: vec![
                VirtualControlElement {
                    id: "move".into(),
                    r#type: VirtualControlElementType::Dpad,
                    label: "方向".into(),
                    action: "wasd".into(),
                    x: 0.05,
                    y: 0.62,
                    width: 0.22,
                    height: 0.30,
                    layer: 0,
                    opacity: 0.82,
                    corner_radius_ratio: 0.28,
                    icon_id: None,
                    r#macro: None,
                },
                VirtualControlElement {
                    id: "confirm".into(),
                    r#type: VirtualControlElementType::Button,
                    label: "A".into(),
                    action: "enter".into(),
                    x: 0.84,
                    y: 0.66,
                    width: 0.12,
                    height: 0.12,
                    layer: 1,
                    opacity: 0.82,
                    corner_radius_ratio: 1.0,
                    icon_id: None,
                    r#macro: None,
                },
                VirtualControlElement {
                    id: "cancel".into(),
                    r#type: VirtualControlElementType::Button,
                    label: "B".into(),
                    action: "escape".into(),
                    x: 0.73,
                    y: 0.76,
                    width: 0.12,
                    height: 0.12,
                    layer: 1,
                    opacity: 0.82,
                    corner_radius_ratio: 1.0,
                    icon_id: None,
                    r#macro: None,
                },
                VirtualControlElement {
                    id: "mouse".into(),
                    r#type: VirtualControlElementType::Touchpad,
                    label: "触摸板".into(),
                    action: "mouse_relative".into(),
                    x: 0.32,
                    y: 0.18,
                    width: 0.36,
                    height: 0.32,
                    layer: 0,
                    opacity: 0.82,
                    corner_radius_ratio: 0.18,
                    icon_id: None,
                    r#macro: None,
                },
            ],
            is_applied: true,
            version: SCHEMA_VERSION,
            modified_at_iso: now_iso8601(),
            alternate_profiles: Vec::new(),
            reserved_bottom_fraction: 0.0,
        }
    }

    pub fn normalized(&self) -> Self {
        let mut ids = HashSet::new();
        let mut elements = Vec::new();
        for element in &self.elements {
            if element.id.trim().is_empty() || !ids.insert(element.id.clone()) {
                continue;
            }
            elements.push(element.normalized());
        }
        elements.sort_by_key(|element| element.layer);
        let trimmed_name = self.name.trim();
        Self {
            id: self.id.clone(),
            name: if trimmed_name.is_empty() {
                "未命名布局".into()
            } else {
                trimmed_name.to_owned()
            },
            elements,
            is_applied: self.is_applied,
            version: self.version,
            modified_at_iso: self.modified_at_iso.clone(),
            alternate_profiles: self
                .alternate_profiles
                .iter()
                .map(Self::normalized)
                .collect(),
            reserved_bottom_fraction: clamp_f64(self.reserved_bottom_fraction, 0.0, 0.8),
        }
    }

    pub fn normalize(&mut self) {
        *self = self.normalized();
    }

    pub fn touch(&mut self) {
        self.modified_at_iso = now_iso8601();
    }

    pub fn touched(&self) -> Self {
        let mut profile = self.clone();
        profile.touch();
        profile
    }

    pub fn encode(&self) -> String {
        serde_json::to_string(self).expect("virtual control profile serialization cannot fail")
    }

    pub fn to_json_value(&self) -> Value {
        serde_json::to_value(self).expect("virtual control profile serialization cannot fail")
    }

    pub fn decode(source: &str) -> Result<Self, VirtualControlError> {
        let value: Value = serde_json::from_str(source)
            .map_err(|error| invalid(format!("虚拟控制方案不是有效 JSON：{error}")))?;
        Self::from_json_value(&value)
    }

    pub fn from_json_value(value: &Value) -> Result<Self, VirtualControlError> {
        let map = value
            .as_object()
            .ok_or_else(|| invalid("虚拟控制方案不是 JSON 对象"))?;
        validate_profile_map(map, false, &mut HashSet::new())?;
        let wire: WireProfile = serde_json::from_value(value.clone())
            .map_err(|error| invalid(format!("虚拟控制方案解析失败：{error}")))?;
        Ok(wire.into_profile())
    }

    pub fn validate_actions(&self) -> Result<(), VirtualControlError> {
        validate_profile_actions(self)
    }

    fn from_storage_value(value: &Value) -> Option<Self> {
        let map = value.as_object()?;
        let elements = map
            .get("elements")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(VirtualControlElement::from_storage_value)
                    .collect()
            })
            .unwrap_or_default();
        let alternate_profiles = map
            .get("alternateProfiles")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Self::from_storage_value).collect())
            .unwrap_or_default();
        Some(
            Self {
                id: string_value(map.get("id")).unwrap_or_else(|| "imported".into()),
                name: string_value(map.get("name")).unwrap_or_else(|| "导入布局".into()),
                elements,
                is_applied: map
                    .get("isApplied")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                version: integer_value(map.get("version")).unwrap_or(SCHEMA_VERSION),
                modified_at_iso: string_value(map.get("modifiedAtIso")).unwrap_or_default(),
                alternate_profiles,
                reserved_bottom_fraction: number_value(map.get("reservedBottomFraction"))
                    .unwrap_or(0.0),
            }
            .normalized(),
        )
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProfileJsonRef<'a> {
    codec: &'static str,
    version: i32,
    id: &'a str,
    name: &'a str,
    is_applied: bool,
    modified_at_iso: &'a str,
    reserved_bottom_fraction: f64,
    alternate_profiles: &'a [VirtualControlProfile],
    elements: &'a [VirtualControlElement],
}

impl Serialize for VirtualControlProfile {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        ProfileJsonRef {
            codec: PROFILE_CODEC,
            version: self.version,
            id: &self.id,
            name: &self.name,
            is_applied: self.is_applied,
            modified_at_iso: &self.modified_at_iso,
            reserved_bottom_fraction: self.reserved_bottom_fraction,
            alternate_profiles: &self.alternate_profiles,
            elements: &self.elements,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for VirtualControlProfile {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = Value::deserialize(deserializer)?;
        Self::from_json_value(&value).map_err(serde::de::Error::custom)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireProfile {
    codec: String,
    #[serde(deserialize_with = "deserialize_integral_i32")]
    version: i32,
    id: String,
    name: String,
    #[serde(default)]
    is_applied: bool,
    #[serde(default)]
    modified_at_iso: String,
    #[serde(default)]
    reserved_bottom_fraction: f64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    alternate_profiles: Vec<WireProfile>,
    elements: Vec<WireElement>,
}

impl WireProfile {
    fn into_profile(self) -> VirtualControlProfile {
        debug_assert_eq!(self.codec, PROFILE_CODEC);
        debug_assert_eq!(self.version, SCHEMA_VERSION);
        VirtualControlProfile {
            id: self.id,
            name: self.name,
            elements: self
                .elements
                .into_iter()
                .map(WireElement::into_element)
                .collect(),
            is_applied: self.is_applied,
            version: self.version,
            modified_at_iso: self.modified_at_iso,
            alternate_profiles: self
                .alternate_profiles
                .into_iter()
                .map(WireProfile::into_profile)
                .collect(),
            reserved_bottom_fraction: self.reserved_bottom_fraction,
        }
        .normalized()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireElement {
    id: String,
    #[serde(rename = "type")]
    r#type: VirtualControlElementType,
    label: String,
    action: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    #[serde(deserialize_with = "deserialize_integral_i32")]
    layer: i32,
    opacity: f64,
    #[serde(default)]
    corner_radius_ratio: Option<f64>,
    #[serde(default)]
    icon_id: Option<String>,
    #[serde(rename = "macro", default)]
    r#macro: Option<VirtualControlMacro>,
}

impl WireElement {
    fn into_element(self) -> VirtualControlElement {
        VirtualControlElement {
            id: self.id,
            r#type: self.r#type,
            label: self.label,
            action: self.action,
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
            layer: self.layer,
            opacity: self.opacity,
            corner_radius_ratio: self
                .corner_radius_ratio
                .unwrap_or_else(|| self.r#type.default_corner_radius_ratio()),
            icon_id: self.icon_id,
            r#macro: self.r#macro,
        }
    }
}

impl VirtualControlElement {
    fn from_storage_value(value: &Value) -> Option<Self> {
        let map = value.as_object()?;
        let r#type =
            VirtualControlElementType::from_storage_name(string_value(map.get("type")).as_deref());
        Some(
            Self {
                id: string_value(map.get("id")).unwrap_or_else(|| "control".into()),
                r#type,
                label: string_value(map.get("label")).unwrap_or_else(|| "按钮".into()),
                action: string_value(map.get("action")).unwrap_or_else(|| "enter".into()),
                x: number_value(map.get("x")).unwrap_or(0.1),
                y: number_value(map.get("y")).unwrap_or(0.1),
                width: number_value(map.get("width")).unwrap_or(0.12),
                height: number_value(map.get("height")).unwrap_or(0.12),
                layer: integer_value(map.get("layer")).unwrap_or(0),
                opacity: number_value(map.get("opacity")).unwrap_or(0.82),
                corner_radius_ratio: number_value(map.get("cornerRadiusRatio"))
                    .unwrap_or_else(|| r#type.default_corner_radius_ratio()),
                icon_id: map.get("iconId").and_then(Value::as_str).map(str::to_owned),
                r#macro: map
                    .get("macro")
                    .and_then(Value::as_object)
                    .map(VirtualControlMacro::from_storage_map),
            }
            .normalized(),
        )
    }
}

impl VirtualControlMacro {
    fn from_storage_map(map: &Map<String, Value>) -> Self {
        let steps = map
            .get("steps")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(VirtualControlMacroStep::from_storage_value)
                    .collect()
            })
            .unwrap_or_default();
        Self {
            steps,
            loop_count: integer_value(map.get("loopCount")).unwrap_or(1),
            infinite_loop: map
                .get("infiniteLoop")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        }
        .normalized()
    }
}

impl VirtualControlMacroStep {
    fn from_storage_value(value: &Value) -> Option<Self> {
        let map = value.as_object()?;
        let keys = map
            .get("keys")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let paths = map
            .get("paths")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(VirtualControlMacroPath::from_storage_value)
                    .collect()
            })
            .unwrap_or_default();
        Some(
            Self {
                id: string_value(map.get("id")).unwrap_or_else(|| "step".into()),
                r#type: VirtualControlMacroStepType::from_storage_name(
                    string_value(map.get("type")).as_deref(),
                ),
                keys,
                paths,
                interval_ms: integer_value(map.get("intervalMs")).unwrap_or(0),
                duration_ms: integer_value(map.get("durationMs")).unwrap_or(80),
            }
            .normalized(),
        )
    }
}

impl VirtualControlMacroPath {
    fn from_storage_value(value: &Value) -> Option<Self> {
        let map = value.as_object()?;
        let points = map
            .get("points")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(VirtualControlMacroPoint::from_storage_value)
                    .collect()
            })
            .unwrap_or_default();
        Some(Self { points }.normalized())
    }
}

impl VirtualControlMacroPoint {
    fn from_storage_value(value: &Value) -> Option<Self> {
        let map = value.as_object()?;
        Some(
            Self {
                x: number_value(map.get("x")).unwrap_or(0.5),
                y: number_value(map.get("y")).unwrap_or(0.5),
            }
            .normalized(),
        )
    }
}

#[derive(Serialize)]
struct ProfileListJson<'a> {
    codec: &'static str,
    schema: i32,
    profiles: &'a [VirtualControlProfile],
}

#[derive(Debug)]
pub enum VirtualControlError {
    Io(io::Error),
    Json(serde_json::Error),
    Invalid(String),
}

impl fmt::Display for VirtualControlError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "虚拟控制方案文件读写失败：{error}"),
            Self::Json(error) => write!(formatter, "虚拟控制方案 JSON 处理失败：{error}"),
            Self::Invalid(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for VirtualControlError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Json(error) => Some(error),
            Self::Invalid(_) => None,
        }
    }
}

impl From<io::Error> for VirtualControlError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for VirtualControlError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

impl From<&VirtualControlProfile> for VirtualControlProfile {
    fn from(value: &VirtualControlProfile) -> Self {
        value.clone()
    }
}

#[derive(Clone, Debug)]
pub struct VirtualControlStore {
    path: PathBuf,
}

impl Default for VirtualControlStore {
    fn default() -> Self {
        Self::new()
    }
}

impl VirtualControlStore {
    pub fn new() -> Self {
        Self::at(crate::state::app_data_dir())
    }

    pub fn at(root: PathBuf) -> Self {
        Self {
            path: root.join(STORE_FILE_NAME),
        }
    }

    pub fn from_file(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Result<Vec<VirtualControlProfile>, VirtualControlError> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return self.restore_default();
            }
            Err(error) => return Err(error.into()),
        };
        let Ok(source) = String::from_utf8(bytes) else {
            return self.restore_default();
        };
        if source.trim().is_empty() {
            return self.restore_default();
        }
        let Ok(Value::Object(root)) = serde_json::from_str::<Value>(&source) else {
            return self.restore_default();
        };
        let Some(Value::Array(items)) = root.get("profiles") else {
            return self.restore_default();
        };
        let profiles: Vec<VirtualControlProfile> = items
            .iter()
            .filter_map(VirtualControlProfile::from_storage_value)
            .collect();
        Ok(repair_profiles(&profiles))
    }

    pub fn load_applied(&self) -> Result<VirtualControlProfile, VirtualControlError> {
        let profiles = self.load()?;
        profiles
            .iter()
            .find(|profile| profile.is_applied)
            .or_else(|| profiles.first())
            .cloned()
            .ok_or_else(|| invalid("虚拟控制方案列表为空"))
    }

    pub fn save_all(
        &self,
        profiles: &[VirtualControlProfile],
    ) -> Result<Vec<VirtualControlProfile>, VirtualControlError> {
        let repaired = repair_profiles(profiles);
        let payload = ProfileListJson {
            codec: PROFILE_LIST_CODEC,
            schema: SCHEMA_VERSION,
            profiles: &repaired,
        };
        self.write_payload(&payload)?;
        Ok(repaired)
    }

    pub fn create(&self, name: &str) -> Result<Vec<VirtualControlProfile>, VirtualControlError> {
        let mut profiles = self.load()?;
        let trimmed = name.trim();
        let created = VirtualControlProfile {
            id: new_profile_id(&profiles),
            name: if trimmed.is_empty() {
                "新布局".into()
            } else {
                trimmed.to_owned()
            },
            elements: Vec::new(),
            is_applied: false,
            version: SCHEMA_VERSION,
            modified_at_iso: now_iso8601(),
            alternate_profiles: Vec::new(),
            reserved_bottom_fraction: 0.0,
        };
        profiles.push(created);
        self.save_all(&profiles)
    }

    pub fn update<P>(&self, profile: P) -> Result<Vec<VirtualControlProfile>, VirtualControlError>
    where
        P: Into<VirtualControlProfile>,
    {
        let mut normalized = profile.into().normalized();
        normalized.touch();
        let id = normalized.id.clone();
        let mut profiles = self.load()?;
        if let Some(current) = profiles.iter_mut().find(|current| current.id == id) {
            *current = normalized;
        } else {
            profiles.push(normalized);
        }
        self.save_all(&profiles)
    }

    pub fn duplicate(&self, id: &str) -> Result<Vec<VirtualControlProfile>, VirtualControlError> {
        let mut profiles = self.load()?;
        let source = profiles
            .iter()
            .find(|profile| profile.id == id)
            .cloned()
            .unwrap_or_else(VirtualControlProfile::default_profile);
        let mut used_element_ids = HashSet::new();
        let elements = source
            .elements
            .iter()
            .map(|element| {
                let mut stamp = current_micros();
                let mut element_id = format!("{}_{}", element.id, stamp);
                while !used_element_ids.insert(element_id.clone()) {
                    stamp = stamp.wrapping_add(1);
                    element_id = format!("{}_{}", element.id, stamp);
                }
                let mut duplicated = element.clone();
                duplicated.id = element_id;
                duplicated
            })
            .collect();
        let duplicated = VirtualControlProfile {
            id: new_profile_id(&profiles),
            name: format!("{} 副本", source.name),
            elements,
            is_applied: false,
            version: source.version,
            modified_at_iso: now_iso8601(),
            alternate_profiles: source.alternate_profiles,
            reserved_bottom_fraction: source.reserved_bottom_fraction,
        };
        profiles.push(duplicated);
        self.save_all(&profiles)
    }

    pub fn delete(&self, id: &str) -> Result<Vec<VirtualControlProfile>, VirtualControlError> {
        let profiles = self.load()?;
        if profiles.len() <= 1 {
            return Ok(profiles);
        }
        let removed_was_applied = profiles
            .iter()
            .any(|profile| profile.id == id && profile.is_applied);
        let mut next: Vec<VirtualControlProfile> = profiles
            .into_iter()
            .filter(|profile| profile.id != id)
            .collect();
        if removed_was_applied && !next.is_empty() {
            for (index, profile) in next.iter_mut().enumerate() {
                profile.is_applied = index == 0;
            }
        }
        self.save_all(&next)
    }

    pub fn apply(&self, id: &str) -> Result<Vec<VirtualControlProfile>, VirtualControlError> {
        let mut profiles = self.load()?;
        if !profiles.iter().any(|profile| profile.id == id) {
            return Ok(profiles);
        }
        for profile in &mut profiles {
            profile.is_applied = profile.id == id;
        }
        self.save_all(&profiles)
    }

    pub fn import_profile(
        &self,
        source: &str,
    ) -> Result<Vec<VirtualControlProfile>, VirtualControlError> {
        let decoded = VirtualControlProfile::decode(source)?;
        validate_profile_actions(&decoded)?;
        let mut profiles = self.load()?;
        let imported = VirtualControlProfile {
            id: new_profile_id(&profiles),
            is_applied: false,
            modified_at_iso: now_iso8601(),
            ..decoded
        };
        profiles.push(imported);
        self.save_all(&profiles)
    }

    pub fn export_profile(&self, profile: &VirtualControlProfile) -> String {
        profile.encode()
    }

    fn restore_default(&self) -> Result<Vec<VirtualControlProfile>, VirtualControlError> {
        let initial = VirtualControlProfile::default_profile();
        self.save_all(std::slice::from_ref(&initial))?;
        Ok(vec![initial])
    }

    fn write_payload<T: Serialize>(&self, payload: &T) -> Result<(), VirtualControlError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut bytes = serde_json::to_vec_pretty(payload)?;
        bytes.push(b'\n');
        let temporary = self.path.with_extension("json.tmp");
        fs::write(&temporary, bytes)?;
        fs::rename(temporary, &self.path)?;
        Ok(())
    }
}

fn repair_profiles(profiles: &[VirtualControlProfile]) -> Vec<VirtualControlProfile> {
    if profiles.is_empty() {
        return vec![VirtualControlProfile::default_profile()];
    }
    let mut ids = HashSet::new();
    let mut clean = Vec::new();
    let mut applied_seen = false;
    for profile in profiles {
        if profile.id.trim().is_empty() || !ids.insert(profile.id.clone()) {
            continue;
        }
        let should_apply = profile.is_applied && !applied_seen;
        applied_seen = applied_seen || should_apply;
        let mut normalized = profile.normalized();
        normalized.is_applied = should_apply;
        normalized
            .elements
            .retain(|element| action_validation_error(element.r#type, &element.action).is_none());
        clean.push(normalized);
    }
    if clean.is_empty() {
        return vec![VirtualControlProfile::default_profile()];
    }
    if !applied_seen {
        clean[0].is_applied = true;
    }
    clean
}

pub fn action_validation_error(r#type: VirtualControlElementType, action: &str) -> Option<String> {
    let trimmed = action.trim();
    if trimmed.is_empty() {
        return Some("动作不能为空".into());
    }
    if utf16_len(trimmed) > 96 {
        return Some("动作过长（最多 96 个字符）".into());
    }
    let pointer = resolve_pointer_action(trimmed);
    match r#type {
        VirtualControlElementType::Touchpad => {
            if matches!(
                pointer,
                PointerAction::RelativeTapClick
                    | PointerAction::RelativeHover
                    | PointerAction::Scroll
            ) {
                return None;
            }
            return Some("触摸板只支持移动、轻触点击或滚动动作".into());
        }
        VirtualControlElementType::Dpad | VirtualControlElementType::Joystick => {
            let normalized = normalize_action_token(trimmed);
            return if normalized == "wasd" || normalized == "arrows" {
                None
            } else {
                Some("方向控件只支持 WASD 或方向键".into())
            };
        }
        VirtualControlElementType::Button => {
            if matches!(
                pointer,
                PointerAction::LeftClick | PointerAction::RightClick | PointerAction::MiddleClick
            ) {
                return None;
            }
            if pointer != PointerAction::None {
                return Some("按钮不支持触摸板移动或滚动动作".into());
            }
        }
        VirtualControlElementType::Group => {
            if pointer != PointerAction::None {
                return Some("组合键只支持键盘按键".into());
            }
        }
    }

    let tokens = action_tokens(trimmed);
    if tokens.is_empty() {
        return Some("动作没有可识别的按键".into());
    }
    if let Some(token) = tokens.iter().find(|token| !is_known_key_token(token)) {
        return Some(format!("未知按键：{token}"));
    }
    let unique: HashSet<&str> = tokens.iter().map(String::as_str).collect();
    if unique.len() != tokens.len() {
        return Some("组合键不能包含重复按键".into());
    }
    if tokens.len() > 4 {
        return Some("组合键最多包含 4 个按键".into());
    }
    if r#type == VirtualControlElementType::Group && tokens.len() < 2 {
        return Some("组合键至少需要 2 个按键".into());
    }
    None
}

pub fn is_action_valid(r#type: VirtualControlElementType, action: &str) -> bool {
    action_validation_error(r#type, action).is_none()
}

pub fn validate_profile_actions(
    profile: &VirtualControlProfile,
) -> Result<(), VirtualControlError> {
    for element in &profile.elements {
        if let Some(reason) = action_validation_error(element.r#type, &element.action) {
            return Err(invalid(format!(
                "控件“{}”动作无效：{reason}",
                element.label
            )));
        }
    }
    for alternate in &profile.alternate_profiles {
        validate_profile_actions(alternate)?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PointerAction {
    None,
    RelativeTapClick,
    RelativeHover,
    LeftClick,
    RightClick,
    MiddleClick,
    Scroll,
}

pub(crate) fn resolve_pointer_action(action: &str) -> PointerAction {
    match normalize_action_token(action).as_str() {
        "mouserelative" | "trackpad" => PointerAction::RelativeTapClick,
        "mousehover" | "mouserelativenoclick" | "mousemoveonly" => PointerAction::RelativeHover,
        "mouseleft" | "mouseleftbutton" => PointerAction::LeftClick,
        "mouseright" | "mouserightbutton" => PointerAction::RightClick,
        "mousemiddle" | "mousemiddlebutton" => PointerAction::MiddleClick,
        "mousescroll" | "scroll" => PointerAction::Scroll,
        _ => PointerAction::None,
    }
}

fn normalize_action_token(value: &str) -> String {
    let mut normalized = value.trim().to_lowercase();
    if let Some(rest) = normalized.strip_prefix("key") {
        normalized = rest
            .strip_prefix('_')
            .or_else(|| rest.strip_prefix('-'))
            .unwrap_or(rest)
            .to_owned();
    }
    normalized
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .collect()
}

fn action_tokens(value: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for character in value.chars() {
        if character == '+' || character == ',' || character.is_whitespace() {
            if !current.is_empty() {
                let token = normalize_action_token(&current);
                if !token.is_empty() {
                    tokens.push(token);
                }
                current.clear();
            }
        } else {
            current.push(character);
        }
    }
    if !current.is_empty() {
        let token = normalize_action_token(&current);
        if !token.is_empty() {
            tokens.push(token);
        }
    }
    tokens
}

fn is_known_key_token(token: &str) -> bool {
    if token.len() == 1 {
        return token
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric);
    }
    if let Some(number) = token
        .strip_prefix("numpad")
        .or_else(|| token.strip_prefix("kp"))
    {
        return matches!(number, "1" | "2" | "3" | "4" | "5" | "6" | "7");
    }
    if let Some(number) = token.strip_prefix('f') {
        return matches!(
            number,
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "10" | "11" | "12"
        );
    }
    matches!(
        token,
        "enter"
            | "return"
            | "confirm"
            | "escape"
            | "esc"
            | "cancel"
            | "space"
            | "tab"
            | "backspace"
            | "delete"
            | "insert"
            | "home"
            | "end"
            | "pageup"
            | "pagedown"
            | "up"
            | "arrowup"
            | "down"
            | "arrowdown"
            | "left"
            | "arrowleft"
            | "right"
            | "arrowright"
            | "ctrl"
            | "control"
            | "controlleft"
            | "shift"
            | "shiftleft"
            | "alt"
            | "altleft"
            | "meta"
            | "win"
            | "capslock"
            | "backquote"
            | "minus"
            | "equal"
            | "bracketleft"
            | "bracketright"
            | "backslash"
            | "semicolon"
            | "quote"
            | "comma"
            | "period"
            | "slash"
            | "printscreen"
            | "scrolllock"
            | "pause"
    )
}

const ROOT_KEYS: [&str; 9] = [
    "codec",
    "version",
    "id",
    "name",
    "isApplied",
    "modifiedAtIso",
    "elements",
    "reservedBottomFraction",
    "alternateProfiles",
];
const ELEMENT_KEYS: [&str; 13] = [
    "id",
    "type",
    "label",
    "action",
    "x",
    "y",
    "width",
    "height",
    "layer",
    "opacity",
    "cornerRadiusRatio",
    "iconId",
    "macro",
];
const MACRO_KEYS: [&str; 3] = ["steps", "loopCount", "infiniteLoop"];
const MACRO_STEP_KEYS: [&str; 6] = ["id", "type", "keys", "paths", "intervalMs", "durationMs"];

fn validate_profile_map(
    map: &Map<String, Value>,
    is_alternate: bool,
    profile_ids: &mut HashSet<String>,
) -> Result<(), VirtualControlError> {
    if let Some(key) = unknown_key(map, &ROOT_KEYS) {
        return Err(invalid(format!("虚拟控制方案包含未知字段：{key}")));
    }
    if map.get("codec").and_then(Value::as_str) != Some(PROFILE_CODEC) {
        return Err(invalid("虚拟控制方案 codec 不兼容"));
    }
    if map.get("version").and_then(Value::as_f64) != Some(SCHEMA_VERSION as f64) {
        return Err(invalid("虚拟控制方案版本不兼容"));
    }
    let id = map
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty() && utf16_len(id) <= 128)
        .ok_or_else(|| invalid("虚拟控制方案 id 无效"))?;
    if !profile_ids.insert(id.to_owned()) {
        return Err(invalid("虚拟控制方案 id 无效"));
    }
    let name = map
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty() && utf16_len(name) <= 128)
        .ok_or_else(|| invalid("虚拟控制方案名称无效"))?;
    let _ = name;
    if (!is_alternate || map.contains_key("isApplied"))
        && !map.get("isApplied").is_some_and(Value::is_boolean)
    {
        return Err(invalid("虚拟控制方案 isApplied 必须是布尔值"));
    }
    if (!is_alternate || map.contains_key("modifiedAtIso"))
        && !map.get("modifiedAtIso").is_some_and(Value::is_string)
    {
        return Err(invalid("虚拟控制方案 modifiedAtIso 必须是字符串"));
    }
    let raw_elements = map
        .get("elements")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("虚拟控制方案 elements 必须是数组"))?;
    if raw_elements.len() > 128 {
        return Err(invalid("虚拟控制方案最多包含 128 个控件"));
    }
    let mut element_ids = HashSet::new();
    for (index, raw) in raw_elements.iter().enumerate() {
        let element = raw
            .as_object()
            .ok_or_else(|| invalid(format!("第 {} 个控件不是 JSON 对象", index + 1)))?;
        validate_element_map(element, index, &mut element_ids)?;
    }
    if let Some(raw) = map.get("reservedBottomFraction") {
        let valid = raw
            .as_f64()
            .is_some_and(|value| value.is_finite() && (0.0..=0.8).contains(&value));
        if !valid {
            return Err(invalid("虚拟控制方案 reservedBottomFraction 超出范围"));
        }
    }
    if let Some(raw_alternates) = map.get("alternateProfiles")
        && !raw_alternates.is_null()
    {
        let alternates = raw_alternates
            .as_array()
            .ok_or_else(|| invalid("虚拟控制方案 alternateProfiles 必须是数组"))?;
        for (index, raw_alternate) in alternates.iter().enumerate() {
            let alternate = raw_alternate
                .as_object()
                .ok_or_else(|| invalid(format!("第 {} 个备用布局不是 JSON 对象", index + 1)))?;
            validate_profile_map(alternate, true, profile_ids)?;
        }
    }
    Ok(())
}

fn validate_element_map(
    map: &Map<String, Value>,
    index: usize,
    ids: &mut HashSet<String>,
) -> Result<(), VirtualControlError> {
    let position = index + 1;
    if let Some(key) = unknown_key(map, &ELEMENT_KEYS) {
        return Err(invalid(format!("第 {position} 个控件包含未知字段：{key}")));
    }
    let id = map
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty() && utf16_len(id) <= 128)
        .ok_or_else(|| invalid(format!("第 {position} 个控件 id 无效或重复")))?;
    if !ids.insert(id.to_owned()) {
        return Err(invalid(format!("第 {position} 个控件 id 无效或重复")));
    }
    let label = map
        .get("label")
        .and_then(Value::as_str)
        .filter(|label| !label.trim().is_empty() && utf16_len(label) <= 128)
        .ok_or_else(|| invalid(format!("第 {position} 个控件标签无效")))?;
    let _ = label;
    let action = map
        .get("action")
        .and_then(Value::as_str)
        .filter(|action| !action.trim().is_empty() && utf16_len(action) <= 96)
        .ok_or_else(|| invalid(format!("第 {position} 个控件动作无效")))?;
    let _ = action;
    let type_name = map
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid(format!("第 {position} 个控件类型无效")))?;
    if VirtualControlElementType::from_name(type_name).is_none() {
        return Err(invalid(format!("第 {position} 个控件类型无效")));
    }
    let finite_number = |key: &str| -> Result<f64, VirtualControlError> {
        map.get(key)
            .and_then(Value::as_f64)
            .filter(|value| value.is_finite())
            .ok_or_else(|| invalid(format!("第 {position} 个控件 {key} 必须是有限数值")))
    };
    let width = finite_number("width")?;
    let height = finite_number("height")?;
    let x = finite_number("x")?;
    let y = finite_number("y")?;
    let opacity = finite_number("opacity")?;
    let layer = finite_number("layer")?;
    let corner_radius_ratio = if map.contains_key("cornerRadiusRatio") {
        Some(finite_number("cornerRadiusRatio")?)
    } else {
        None
    };
    if width <= 0.0 || width > 0.8 || height <= 0.0 || height > 0.8 {
        return Err(invalid(format!("第 {position} 个控件尺寸超出范围")));
    }
    if x < 0.0 || x > 1.0 - width || y < 0.0 || y > 1.0 - height {
        return Err(invalid(format!("第 {position} 个控件位置超出范围")));
    }
    if !(0.15..=1.0).contains(&opacity) {
        return Err(invalid(format!("第 {position} 个控件透明度超出范围")));
    }
    if corner_radius_ratio.is_some_and(|value| !(0.0..=1.0).contains(&value)) {
        return Err(invalid(format!("第 {position} 个控件圆角比例超出范围")));
    }
    if !(0.0..=99.0).contains(&layer) || layer.fract() != 0.0 {
        return Err(invalid(format!("第 {position} 个控件层级无效")));
    }
    if let Some(icon_id) = map.get("iconId")
        && !icon_id.is_null()
    {
        let valid = icon_id
            .as_str()
            .is_some_and(|value| !value.trim().is_empty() && utf16_len(value) <= 64);
        if !valid {
            return Err(invalid(format!("第 {position} 个控件图标 id 无效")));
        }
    }
    if let Some(raw_macro) = map.get("macro")
        && !raw_macro.is_null()
    {
        let macro_map = raw_macro
            .as_object()
            .ok_or_else(|| invalid(format!("第 {position} 个控件宏必须是 JSON 对象")))?;
        validate_macro_map(macro_map, index)?;
    }
    Ok(())
}

fn validate_macro_map(
    map: &Map<String, Value>,
    element_index: usize,
) -> Result<(), VirtualControlError> {
    let element_position = element_index + 1;
    if let Some(key) = unknown_key(map, &MACRO_KEYS) {
        return Err(invalid(format!(
            "第 {element_position} 个控件宏包含未知字段：{key}"
        )));
    }
    let steps = map
        .get("steps")
        .and_then(Value::as_array)
        .filter(|steps| !steps.is_empty() && steps.len() <= 256)
        .ok_or_else(|| invalid(format!("第 {element_position} 个控件宏动作数量无效")))?;
    let loop_valid = map
        .get("loopCount")
        .and_then(Value::as_f64)
        .is_some_and(|value| {
            value.is_finite() && value.fract() == 0.0 && value >= 1.0 && value <= 9999.0
        });
    if !loop_valid {
        return Err(invalid(format!(
            "第 {element_position} 个控件宏循环次数无效"
        )));
    }
    if !map.get("infiniteLoop").is_some_and(Value::is_boolean) {
        return Err(invalid(format!(
            "第 {element_position} 个控件宏 infiniteLoop 无效"
        )));
    }
    let mut step_ids = HashSet::new();
    for (step_index, raw_step) in steps.iter().enumerate() {
        let step = raw_step.as_object().ok_or_else(|| {
            invalid(format!(
                "第 {element_position} 个控件宏第 {} 个动作无效",
                step_index + 1
            ))
        })?;
        validate_macro_step_map(step, element_index, step_index, &mut step_ids)?;
    }
    Ok(())
}

fn validate_macro_step_map(
    map: &Map<String, Value>,
    element_index: usize,
    step_index: usize,
    ids: &mut HashSet<String>,
) -> Result<(), VirtualControlError> {
    let element_position = element_index + 1;
    let step_position = step_index + 1;
    if let Some(key) = unknown_key(map, &MACRO_STEP_KEYS) {
        return Err(invalid(format!(
            "第 {element_position} 个控件宏第 {step_position} 个动作包含未知字段：{key}"
        )));
    }
    let id = map
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty() && utf16_len(id) <= 128)
        .ok_or_else(|| {
            invalid(format!(
                "第 {element_position} 个控件宏第 {step_position} 个动作 id 无效或重复"
            ))
        })?;
    if !ids.insert(id.to_owned()) {
        return Err(invalid(format!(
            "第 {element_position} 个控件宏第 {step_position} 个动作 id 无效或重复"
        )));
    }
    let type_name = map
        .get("type")
        .and_then(Value::as_str)
        .and_then(VirtualControlMacroStepType::from_name)
        .ok_or_else(|| {
            invalid(format!(
                "第 {element_position} 个控件宏第 {step_position} 个动作类型无效"
            ))
        })?;
    let timing = |key: &str| -> Result<(), VirtualControlError> {
        let valid = map.get(key).and_then(Value::as_f64).is_some_and(|value| {
            value.is_finite()
                && value.fract() == 0.0
                && (0.0..=MAX_TIMING_MS as f64).contains(&value)
        });
        if valid {
            Ok(())
        } else {
            Err(invalid(format!(
                "第 {element_position} 个控件宏第 {step_position} 个动作 {key} 无效"
            )))
        }
    };
    timing("intervalMs")?;
    timing("durationMs")?;
    let raw_keys = map
        .get("keys")
        .and_then(Value::as_array)
        .filter(|keys| keys.len() <= 16)
        .ok_or_else(|| {
            invalid(format!(
                "第 {element_position} 个控件宏第 {step_position} 个动作按键列表无效"
            ))
        })?;
    let raw_paths = map
        .get("paths")
        .and_then(Value::as_array)
        .filter(|paths| paths.len() <= 10)
        .ok_or_else(|| {
            invalid(format!(
                "第 {element_position} 个控件宏第 {step_position} 个动作路径列表无效"
            ))
        })?;
    for key in raw_keys {
        let valid = key
            .as_str()
            .is_some_and(|value| !value.trim().is_empty() && utf16_len(value) <= 64);
        if !valid {
            return Err(invalid(format!(
                "第 {element_position} 个控件宏第 {step_position} 个动作按键无效"
            )));
        }
    }
    if type_name.uses_keys() && raw_keys.is_empty() {
        return Err(invalid(format!(
            "第 {element_position} 个控件宏第 {step_position} 个动作缺少按键"
        )));
    }
    for raw_path in raw_paths {
        let path = raw_path.as_object().ok_or_else(|| {
            invalid(format!(
                "第 {element_position} 个控件宏第 {step_position} 个动作路径无效"
            ))
        })?;
        validate_macro_path_map(path, element_index, step_index)?;
    }
    if type_name.uses_paths() && raw_paths.is_empty() {
        return Err(invalid(format!(
            "第 {element_position} 个控件宏第 {step_position} 个动作缺少坐标路径"
        )));
    }
    Ok(())
}

fn validate_macro_path_map(
    map: &Map<String, Value>,
    element_index: usize,
    step_index: usize,
) -> Result<(), VirtualControlError> {
    let element_position = element_index + 1;
    let step_position = step_index + 1;
    if map.len() != 1 || !map.contains_key("points") {
        return Err(invalid(format!(
            "第 {element_position} 个控件宏第 {step_position} 个动作路径字段无效"
        )));
    }
    let points = map
        .get("points")
        .and_then(Value::as_array)
        .filter(|points| !points.is_empty() && points.len() <= 64)
        .ok_or_else(|| {
            invalid(format!(
                "第 {element_position} 个控件宏第 {step_position} 个动作路径点数量无效"
            ))
        })?;
    for raw_point in points {
        let point = raw_point.as_object().ok_or_else(|| {
            invalid(format!(
                "第 {element_position} 个控件宏第 {step_position} 个动作坐标无效"
            ))
        })?;
        if point.len() != 2 || !point.contains_key("x") || !point.contains_key("y") {
            return Err(invalid(format!(
                "第 {element_position} 个控件宏第 {step_position} 个动作坐标字段无效"
            )));
        }
        for key in ["x", "y"] {
            let valid = point
                .get(key)
                .and_then(Value::as_f64)
                .is_some_and(|value| value.is_finite() && (0.0..=1.0).contains(&value));
            if !valid {
                return Err(invalid(format!(
                    "第 {element_position} 个控件宏第 {step_position} 个动作坐标 {key} 超出范围"
                )));
            }
        }
    }
    Ok(())
}

fn unknown_key(map: &Map<String, Value>, allowed: &[&str]) -> Option<String> {
    map.keys()
        .find(|key| !allowed.contains(&key.as_str()))
        .cloned()
}

fn invalid(message: impl Into<String>) -> VirtualControlError {
    VirtualControlError::Invalid(message.into())
}

fn clamp_f64(value: f64, minimum: f64, maximum: f64) -> f64 {
    if value.is_nan() {
        minimum
    } else {
        value.clamp(minimum, maximum)
    }
}

fn utf16_len(value: &str) -> usize {
    value.encode_utf16().count()
}

fn string_value(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::to_owned)
}

fn number_value(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64)
}

fn integer_value(value: Option<&Value>) -> Option<i32> {
    value.and_then(number_to_i32)
}

fn number_to_i32(value: &Value) -> Option<i32> {
    value.as_f64().map(|number| number as i32)
}

fn deserialize_integral_i32<'de, D>(deserializer: D) -> Result<i32, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    number_to_i32(&value).ok_or_else(|| serde::de::Error::custom("expected an integer number"))
}

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Option::<T>::deserialize(deserializer).map(Option::unwrap_or_default)
}

fn default_step_id() -> String {
    "step".into()
}

fn default_step_duration() -> i32 {
    80
}

fn default_loop_count() -> i32 {
    1
}

fn default_opacity() -> f64 {
    0.82
}

fn default_point_coordinate() -> f64 {
    0.5
}

fn now_iso8601() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".into())
}

fn current_micros() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_micros() as u64)
}

fn new_profile_id(profiles: &[VirtualControlProfile]) -> String {
    let existing: HashSet<&str> = profiles.iter().map(|profile| profile.id.as_str()).collect();
    let mut micros = current_micros();
    loop {
        let candidate = format!("profile_{}", to_base36(micros));
        if !existing.contains(candidate.as_str()) {
            return candidate;
        }
        micros = micros.wrapping_add(1);
    }
}

fn to_base36(mut value: u64) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if value == 0 {
        return "0".into();
    }
    let mut buffer = Vec::new();
    while value > 0 {
        buffer.push(DIGITS[(value % 36) as usize] as char);
        value /= 36;
    }
    buffer.reverse();
    buffer.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempRoot {
        path: PathBuf,
    }

    impl TempRoot {
        fn new(label: &str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "gamelaucher-virtual-controls-{label}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).expect("create test root");
            Self { path }
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn sample_macro() -> VirtualControlMacro {
        let steps = VirtualControlMacroStepType::ALL
            .into_iter()
            .enumerate()
            .map(|(index, kind)| {
                let mut step = VirtualControlMacroStep::defaults(kind, &format!("step_{index}"));
                step.interval_ms = 10 + index as i32;
                step.duration_ms = 100 + index as i32;
                step
            })
            .collect();
        VirtualControlMacro {
            steps,
            loop_count: 7,
            infinite_loop: true,
        }
    }

    #[test]
    fn default_profile_matches_flutter_layout() {
        let profile = VirtualControlProfile::default_profile();
        assert_eq!(profile.id, "default");
        assert_eq!(profile.name, "通用布局");
        assert!(profile.is_applied);
        assert_eq!(profile.version, SCHEMA_VERSION);
        let ids: Vec<&str> = profile
            .elements
            .iter()
            .map(|element| element.id.as_str())
            .collect();
        assert_eq!(ids, ["move", "confirm", "cancel", "mouse"]);
        assert_eq!(profile.elements[0].action, "wasd");
        assert_eq!(profile.elements[0].corner_radius_ratio, 0.28);
        assert_eq!(profile.elements[3].corner_radius_ratio, 0.18);

        let json = profile.to_json_value();
        assert_eq!(json["codec"], PROFILE_CODEC);
        assert_eq!(json["version"], 2);
        assert_eq!(json["name"], "通用布局");
        assert_eq!(json["elements"].as_array().unwrap().len(), 4);
    }

    #[test]
    fn codec_roundtrips_every_element_and_macro_step_type() {
        let elements = vec![
            VirtualControlElement {
                id: "macro".into(),
                r#type: VirtualControlElementType::Button,
                label: "宏按钮".into(),
                action: "enter".into(),
                x: 0.2,
                y: 0.3,
                width: 0.12,
                height: 0.12,
                layer: 2,
                opacity: 0.82,
                corner_radius_ratio: 1.0,
                icon_id: Some(" fire ".into()),
                r#macro: Some(sample_macro()),
            },
            VirtualControlElement {
                id: "stick".into(),
                r#type: VirtualControlElementType::Joystick,
                label: "摇杆".into(),
                action: "arrows".into(),
                x: 0.1,
                y: 0.5,
                width: 0.15,
                height: 0.15,
                layer: 0,
                ..VirtualControlElement::default()
            },
            VirtualControlElement {
                id: "pad".into(),
                r#type: VirtualControlElementType::Touchpad,
                label: "触摸板".into(),
                action: "mouse_scroll".into(),
                x: 0.4,
                y: 0.2,
                width: 0.3,
                height: 0.2,
                layer: 1,
                corner_radius_ratio: 0.18,
                ..VirtualControlElement::default()
            },
            VirtualControlElement {
                id: "dpad".into(),
                r#type: VirtualControlElementType::Dpad,
                label: "方向".into(),
                action: "wasd".into(),
                x: 0.05,
                y: 0.7,
                width: 0.2,
                height: 0.2,
                layer: 0,
                corner_radius_ratio: 0.28,
                ..VirtualControlElement::default()
            },
            VirtualControlElement {
                id: "combo".into(),
                r#type: VirtualControlElementType::Group,
                label: "组合".into(),
                action: "ctrl+c".into(),
                x: 0.7,
                y: 0.7,
                width: 0.12,
                height: 0.12,
                layer: 3,
                corner_radius_ratio: 0.32,
                ..VirtualControlElement::default()
            },
        ];
        let profile = VirtualControlProfile {
            id: "all".into(),
            name: " 所有控件 ".into(),
            elements,
            is_applied: true,
            version: SCHEMA_VERSION,
            modified_at_iso: "2026-11-22T00:00:00Z".into(),
            alternate_profiles: vec![VirtualControlProfile {
                id: "alt".into(),
                name: "备用".into(),
                elements: vec![VirtualControlElement {
                    id: "alt_button".into(),
                    r#type: VirtualControlElementType::Button,
                    label: "B".into(),
                    action: "space".into(),
                    ..VirtualControlElement::default()
                }],
                ..VirtualControlProfile::default_profile()
            }],
            reserved_bottom_fraction: 0.2,
        }
        .normalized();
        validate_profile_actions(&profile).unwrap();

        let encoded = profile.encode();
        let raw: Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(raw["codec"], PROFILE_CODEC);
        let macro_json = &raw["elements"][3]["macro"];
        assert_eq!(macro_json["loopCount"], 7);
        assert_eq!(macro_json["infiniteLoop"], true);
        let step_types: Vec<&str> = macro_json["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|step| step["type"].as_str().unwrap())
            .collect();
        assert_eq!(
            step_types,
            [
                "keyDown",
                "keyUp",
                "keyTap",
                "wait",
                "swipe",
                "multiPointTap",
                "multiPointSwipe"
            ]
        );
        assert!(macro_json["steps"][0].get("intervalMs").is_some());
        assert!(macro_json["steps"][0].get("durationMs").is_some());
        assert!(macro_json["steps"][4]["paths"][0].get("points").is_some());

        let decoded = VirtualControlProfile::decode(&encoded).unwrap();
        assert_eq!(decoded, profile);
        assert_eq!(decoded.alternate_profiles[0].id, "alt");
        assert_eq!(decoded.elements[3].icon_id.as_deref(), Some("fire"));
    }

    #[test]
    fn legacy_element_json_defaults_corner_radius_by_type() {
        let old_touchpad: VirtualControlElement = serde_json::from_value(serde_json::json!({
            "id": "pad",
            "type": "touchpad",
            "label": "触摸板",
            "action": "mouse_relative",
            "x": 0.2,
            "y": 0.2,
            "width": 0.2,
            "height": 0.2,
            "layer": 0,
            "opacity": 0.82
        }))
        .unwrap();
        assert_eq!(old_touchpad.corner_radius_ratio, 0.18);

        let old_button: VirtualControlElement = serde_json::from_value(serde_json::json!({
            "id": "button",
            "type": "button",
            "label": "按钮",
            "action": "enter",
            "x": 0.2,
            "y": 0.2,
            "width": 0.1,
            "height": 0.1,
            "layer": 0,
            "opacity": 0.82
        }))
        .unwrap();
        assert_eq!(old_button.corner_radius_ratio, 1.0);
    }

    #[test]
    fn normalization_matches_bounds_dedup_and_macro_rules() {
        let mut first = VirtualControlElement {
            id: "a".into(),
            r#type: VirtualControlElementType::Button,
            label: "A".into(),
            action: "enter".into(),
            x: -5.0,
            y: 5.0,
            width: 1.5,
            height: 0.0,
            layer: 120,
            opacity: 0.01,
            corner_radius_ratio: 3.0,
            icon_id: Some("   ".into()),
            r#macro: None,
        };
        first.normalize();
        assert_eq!(first.width, 0.8);
        assert_eq!(first.height, 0.06);
        assert_eq!(first.x, 0.0);
        assert!((first.y - 0.94).abs() < 1e-9);
        assert_eq!(first.layer, 99);
        assert_eq!(first.opacity, 0.15);
        assert_eq!(first.corner_radius_ratio, 1.0);
        assert_eq!(first.icon_id, None);

        let mut macro_value = VirtualControlMacro {
            steps: vec![
                VirtualControlMacroStep {
                    id: " release ".into(),
                    r#type: VirtualControlMacroStepType::KeyUp,
                    keys: vec![" CTRL ".into(), "shift".into(), "CTRL".into()],
                    paths: Vec::new(),
                    interval_ms: -8,
                    duration_ms: 90_000,
                },
                VirtualControlMacroStep {
                    id: "release".into(),
                    r#type: VirtualControlMacroStepType::MultiPointTap,
                    keys: Vec::new(),
                    paths: vec![VirtualControlMacroPath::new(vec![
                        VirtualControlMacroPoint::new(-1.0, 2.0),
                    ])],
                    interval_ms: 0,
                    duration_ms: 80,
                },
            ],
            loop_count: 20_000,
            infinite_loop: false,
        };
        macro_value.normalize();
        assert_eq!(macro_value.loop_count, 9999);
        assert_eq!(macro_value.steps[0].id, "release");
        assert_eq!(macro_value.steps[0].keys, ["ctrl", "shift"]);
        assert_eq!(macro_value.steps[0].interval_ms, 0);
        assert_eq!(macro_value.steps[0].duration_ms, 60_000);
        assert_eq!(macro_value.steps[1].id, "release_2");
        assert_eq!(macro_value.steps[1].paths[0].points[0].x, 0.0);
        assert_eq!(macro_value.steps[1].paths[0].points[0].y, 1.0);
    }

    #[test]
    fn store_crud_persists_profiles_and_wrapper_codec() {
        let root = TempRoot::new("crud");
        let store = VirtualControlStore::at(root.path.clone());
        let initial = store.load().unwrap();
        assert_eq!(initial.len(), 1);
        assert!(initial[0].is_applied);
        assert_eq!(initial[0].name, "通用布局");
        let saved: Value = serde_json::from_slice(&fs::read(store.path()).unwrap()).unwrap();
        assert_eq!(saved["codec"], PROFILE_LIST_CODEC);
        assert_eq!(saved["schema"], 2);
        assert_eq!(saved["profiles"].as_array().unwrap().len(), 1);

        let created_list = store.create("  动作游戏  ").unwrap();
        assert_eq!(created_list.len(), 2);
        let created = created_list.last().unwrap().clone();
        assert_eq!(created.name, "动作游戏");
        assert!(created.elements.is_empty());
        assert!(!created.is_applied);
        assert!(created.id.starts_with("profile_"));

        let mut edited = created.clone();
        edited.elements.push(VirtualControlElement {
            id: "jump".into(),
            r#type: VirtualControlElementType::Button,
            label: "跳跃".into(),
            action: "space".into(),
            x: 0.8,
            y: 0.7,
            width: 0.1,
            height: 0.1,
            ..VirtualControlElement::default()
        });
        edited.elements[0].r#macro = Some(VirtualControlMacro::quick_tap("space"));
        let updated = store.update(&edited).unwrap();
        let updated_created = updated.iter().find(|item| item.id == edited.id).unwrap();
        assert_eq!(updated_created.elements[0].action, "space");
        assert!(updated_created.elements[0].has_macro());

        let applied = store.apply(&edited.id).unwrap();
        assert_eq!(
            applied
                .iter()
                .filter(|item| item.is_applied)
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            [edited.id.as_str()]
        );

        let duplicated_list = store.duplicate(&edited.id).unwrap();
        assert_eq!(duplicated_list.len(), 3);
        let duplicated = duplicated_list.last().unwrap();
        assert!(duplicated.name.contains("副本"));
        assert!(!duplicated.is_applied);
        assert_ne!(duplicated.id, edited.id);
        assert_ne!(duplicated.elements[0].id, edited.elements[0].id);

        let exported = store.export_profile(&edited);
        let imported_list = store.import_profile(&exported).unwrap();
        assert_eq!(imported_list.len(), 4);
        let imported = imported_list.last().unwrap();
        assert_ne!(imported.id, edited.id);
        assert!(!imported.is_applied);
        assert_eq!(imported.elements[0].action, "space");

        let deleted = store.delete(&edited.id).unwrap();
        assert_eq!(deleted.len(), 3);
        assert!(deleted.iter().all(|item| item.id != edited.id));
        assert_eq!(deleted.iter().filter(|item| item.is_applied).count(), 1);

        let reloaded = VirtualControlStore::at(root.path.clone()).load().unwrap();
        assert_eq!(reloaded.len(), 3);
        assert_eq!(
            reloaded
                .iter()
                .find(|item| item.id == imported.id)
                .unwrap()
                .name,
            "动作游戏"
        );

        store.save_all(&reloaded[..1]).unwrap();
        let last = store.delete(&reloaded[0].id).unwrap();
        assert_eq!(last.len(), 1);
        assert!(last[0].is_applied);
    }

    #[test]
    fn corrupted_storage_is_repaired_or_reset() {
        let root = TempRoot::new("repair");
        let store = VirtualControlStore::at(root.path.clone());
        fs::write(store.path(), b"{not-json").unwrap();
        let reset = store.load().unwrap();
        assert_eq!(reset.len(), 1);
        assert_eq!(reset[0].id, "default");
        let rewritten: Value = serde_json::from_slice(&fs::read(store.path()).unwrap()).unwrap();
        assert_eq!(rewritten["codec"], PROFILE_LIST_CODEC);
        assert_eq!(rewritten["profiles"][0]["id"], "default");

        let mut duplicate = VirtualControlProfile::default_profile();
        duplicate.is_applied = false;
        duplicate.elements[0].action = "not-a-real-action".into();
        let mut second = duplicate.clone();
        second.elements.clear();
        second.is_applied = true;
        let payload = ProfileListJson {
            codec: PROFILE_LIST_CODEC,
            schema: 2,
            profiles: &[duplicate, second],
        };
        fs::write(store.path(), serde_json::to_vec(&payload).unwrap()).unwrap();
        let repaired = store.load().unwrap();
        assert_eq!(repaired.len(), 1);
        assert!(repaired[0].is_applied);
        assert!(
            repaired[0]
                .elements
                .iter()
                .all(|element| element.id != "move")
        );

        fs::write(store.path(), b"{\"profiles\":[42,{\"id\":\"raw\"}]}").unwrap();
        let lenient = store.load().unwrap();
        assert_eq!(lenient.len(), 1);
        assert_eq!(lenient[0].id, "raw");
        assert_eq!(lenient[0].name, "导入布局");
        assert!(lenient[0].elements.is_empty());
        assert!(lenient[0].is_applied);
    }

    #[test]
    fn import_rejects_bad_schema_fields_and_actions() {
        let default_value = VirtualControlProfile::default_profile().to_json_value();

        let mut bad_codec = default_value.clone();
        bad_codec["codec"] = Value::String("other.codec".into());
        assert!(VirtualControlProfile::decode(&bad_codec.to_string()).is_err());

        let mut bad_version = default_value.clone();
        bad_version["version"] = Value::from(99);
        assert!(VirtualControlProfile::decode(&bad_version.to_string()).is_err());

        let mut unknown_root = default_value.clone();
        unknown_root["extra"] = Value::Bool(true);
        assert!(VirtualControlProfile::decode(&unknown_root.to_string()).is_err());

        let mut bad_type = default_value.clone();
        bad_type["elements"][0]["type"] = Value::String("not-a-control".into());
        assert!(VirtualControlProfile::decode(&bad_type.to_string()).is_err());

        let mut duplicate_element = default_value.clone();
        duplicate_element["elements"][1]["id"] = Value::String("move".into());
        assert!(VirtualControlProfile::decode(&duplicate_element.to_string()).is_err());

        let mut out_of_bounds = default_value.clone();
        out_of_bounds["elements"][0]["x"] = Value::from(0.95);
        assert!(VirtualControlProfile::decode(&out_of_bounds.to_string()).is_err());

        let mut bad_macro = default_value.clone();
        bad_macro["elements"][0]["macro"] = serde_json::json!({
            "steps": [{
                "id": "step_1",
                "type": "keyTap",
                "keys": [],
                "paths": [],
                "intervalMs": 0,
                "durationMs": 80
            }],
            "loopCount": 1,
            "infiniteLoop": false
        });
        assert!(VirtualControlProfile::decode(&bad_macro.to_string()).is_err());

        let mut bad_path = default_value.clone();
        bad_path["elements"][0]["macro"] = serde_json::json!({
            "steps": [{
                "id": "step_1",
                "type": "swipe",
                "keys": [],
                "paths": [{"points": [{"x": 1.5, "y": 0.5}]}],
                "intervalMs": 0,
                "durationMs": 300
            }],
            "loopCount": 1,
            "infiniteLoop": false
        });
        assert!(VirtualControlProfile::decode(&bad_path.to_string()).is_err());

        let root = TempRoot::new("reject");
        let store = VirtualControlStore::at(root.path.clone());
        assert_eq!(store.load().unwrap().len(), 1);
        let mut invalid_action = default_value.clone();
        invalid_action["elements"][1]["action"] = Value::String("ctrl+definitely_unknown".into());
        let before = fs::read(store.path()).unwrap();
        let error = store
            .import_profile(&invalid_action.to_string())
            .unwrap_err();
        assert!(matches!(error, VirtualControlError::Invalid(_)));
        assert_eq!(store.load().unwrap().len(), 1);
        assert_eq!(fs::read(store.path()).unwrap(), before);

        assert!(action_validation_error(VirtualControlElementType::Dpad, "arrows").is_none());
        assert!(
            action_validation_error(VirtualControlElementType::Touchpad, "mouse_hover").is_none()
        );
        assert!(
            action_validation_error(VirtualControlElementType::Button, "mouse_right").is_none()
        );
        assert!(action_validation_error(VirtualControlElementType::Group, "ctrl+c").is_none());
        assert!(action_validation_error(VirtualControlElementType::Group, "ctrl").is_some());
        assert!(
            action_validation_error(VirtualControlElementType::Button, "mouse_relative").is_some()
        );
        assert!(action_validation_error(VirtualControlElementType::Dpad, "enter").is_some());
    }
}
