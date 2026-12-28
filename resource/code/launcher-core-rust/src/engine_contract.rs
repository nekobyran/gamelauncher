use crate::{validate_component_id, validate_distribution_target};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt::{Display, Formatter};

pub const RUNTIME_PACKAGE_SCHEMA: &str = "gamelaucher.runtime-package/v0.1";
pub const LAUNCH_PLAN_SCHEMA: &str = "gamelaucher.launch-plan/v0.1";
pub const DYNAMIC_CORE_ABI_VERSION: u32 = 1;
pub const ENGINE_CONTRACT_VERSION: ContractVersion = ContractVersion { major: 0, minor: 1 };

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct ContractVersion {
    pub major: u16,
    pub minor: u16,
}

impl ContractVersion {
    pub const fn new(major: u16, minor: u16) -> Self {
        Self { major, minor }
    }

    pub const fn supports(self, required: Self) -> bool {
        self.major == required.major && self.minor >= required.minor
    }
}

impl Display for ContractVersion {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}.{}", self.major, self.minor)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineKind {
    NativeExecutable,
    NativeReplacementEngine,
    ScriptRuntime,
    DynamicCore,
    Emulator,
    CompatibilityLayer,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct EngineCapabilities {
    pub process: bool,
    pub filesystem: bool,
    pub surface: bool,
    pub audio: bool,
    pub input: bool,
    pub window: bool,
    pub runtime: bool,
    pub cancellation: bool,
    pub timeout: bool,
    pub cleanup: bool,
}

impl EngineCapabilities {
    pub const fn full_runtime() -> Self {
        Self {
            process: true,
            filesystem: true,
            surface: true,
            audio: true,
            input: true,
            window: true,
            runtime: true,
            cancellation: true,
            timeout: true,
            cleanup: true,
        }
    }

    pub const fn native_process() -> Self {
        Self {
            process: true,
            filesystem: true,
            surface: false,
            audio: false,
            input: false,
            window: true,
            runtime: false,
            cancellation: true,
            timeout: true,
            cleanup: true,
        }
    }

    pub const fn dynamic_core() -> Self {
        Self {
            process: false,
            filesystem: true,
            surface: true,
            audio: true,
            input: true,
            window: true,
            runtime: true,
            cancellation: true,
            timeout: true,
            cleanup: true,
        }
    }

    fn validate_for(&self, kind: EngineKind) -> Result<(), EngineError> {
        if !self.cleanup || !self.cancellation || !self.timeout {
            return Err(EngineError::invalid_manifest(
                "engine capabilities must expose cancellation, timeout, and cleanup",
            ));
        }
        let valid = match kind {
            EngineKind::NativeExecutable => self.process && self.filesystem,
            EngineKind::NativeReplacementEngine | EngineKind::ScriptRuntime => {
                self.process && self.filesystem
            }
            EngineKind::DynamicCore => self.filesystem && self.runtime,
            EngineKind::Emulator | EngineKind::CompatibilityLayer => {
                self.process && self.filesystem && self.runtime
            }
        };
        if valid {
            Ok(())
        } else {
            Err(EngineError::invalid_manifest(format!(
                "capabilities do not satisfy {kind:?}"
            )))
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct EngineDescriptor {
    pub id: String,
    pub name: String,
    pub kind: EngineKind,
    pub contract_version: ContractVersion,
    pub engine_version: String,
    pub capabilities: EngineCapabilities,
}

impl EngineDescriptor {
    pub fn validate(&self) -> Result<(), EngineError> {
        if !validate_component_id(&self.id) {
            return Err(EngineError::invalid_manifest(format!(
                "invalid engine id: {}",
                self.id
            )));
        }
        if self.name.trim().is_empty() || self.engine_version.trim().is_empty() {
            return Err(EngineError::invalid_manifest(
                "engine name and engine_version must be non-empty",
            ));
        }
        if !self.contract_version.supports(ENGINE_CONTRACT_VERSION) {
            return Err(EngineError::new(
                EngineErrorCode::UnsupportedContractVersion,
                format!(
                    "engine contract {} is incompatible with required {}",
                    self.contract_version, ENGINE_CONTRACT_VERSION
                ),
            ));
        }
        self.capabilities.validate_for(self.kind)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineArtifactKind {
    NativeExecutable,
    ReplacementEngine,
    ScriptRuntime,
    Script,
    DynamicLibrary,
    Emulator,
    CompatibilityRuntime,
    GuestExecutable,
    Data,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct EngineArtifact {
    pub id: String,
    pub path: String,
    pub kind: EngineArtifactKind,
    pub platform: String,
    pub abi: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abi_version: Option<u32>,
}

impl EngineArtifact {
    pub fn validate(&self) -> Result<(), EngineError> {
        if !validate_component_id(&self.id) {
            return Err(EngineError::invalid_manifest(format!(
                "invalid artifact id: {}",
                self.id
            )));
        }
        validate_relative_path(&self.path, "artifact path")?;
        if !validate_distribution_target(&self.platform, &self.abi) {
            return Err(EngineError::invalid_manifest(format!(
                "unsupported artifact target: {}/{}",
                self.platform, self.abi
            )));
        }
        if self.kind == EngineArtifactKind::DynamicLibrary
            && self.abi_version != Some(DYNAMIC_CORE_ABI_VERSION)
        {
            return Err(EngineError::new(
                EngineErrorCode::AbiMismatch,
                format!(
                    "dynamic artifact {} ABI {:?} does not match required {}",
                    self.id, self.abi_version, DYNAMIC_CORE_ABI_VERSION
                ),
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct NativeExecutable {
    pub executable_artifact: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct NativeReplacementEngine {
    pub engine_artifact: String,
    pub implementation: String,
    pub game_data_path: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ScriptRuntime {
    pub runtime_artifact: String,
    pub script_artifact: String,
    pub language: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DynamicCore {
    pub library_artifact: String,
    pub abi_version: u32,
    pub entry_symbol: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Emulator {
    pub emulator_artifact: String,
    pub machine: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guest_artifact: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CompatibilityLayer {
    pub runtime_artifact: String,
    pub guest_executable_artifact: String,
    pub layer: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum EngineLaunchSpec {
    NativeExecutable(NativeExecutable),
    NativeReplacementEngine(NativeReplacementEngine),
    ScriptRuntime(ScriptRuntime),
    DynamicCore(DynamicCore),
    Emulator(Emulator),
    CompatibilityLayer(CompatibilityLayer),
}

impl EngineLaunchSpec {
    pub const fn kind(&self) -> EngineKind {
        match self {
            Self::NativeExecutable(_) => EngineKind::NativeExecutable,
            Self::NativeReplacementEngine(_) => EngineKind::NativeReplacementEngine,
            Self::ScriptRuntime(_) => EngineKind::ScriptRuntime,
            Self::DynamicCore(_) => EngineKind::DynamicCore,
            Self::Emulator(_) => EngineKind::Emulator,
            Self::CompatibilityLayer(_) => EngineKind::CompatibilityLayer,
        }
    }

    fn referenced_artifacts(&self) -> Vec<(&str, EngineArtifactKind)> {
        match self {
            Self::NativeExecutable(spec) => vec![(
                spec.executable_artifact.as_str(),
                EngineArtifactKind::NativeExecutable,
            )],
            Self::NativeReplacementEngine(spec) => vec![(
                spec.engine_artifact.as_str(),
                EngineArtifactKind::ReplacementEngine,
            )],
            Self::ScriptRuntime(spec) => vec![
                (
                    spec.runtime_artifact.as_str(),
                    EngineArtifactKind::ScriptRuntime,
                ),
                (spec.script_artifact.as_str(), EngineArtifactKind::Script),
            ],
            Self::DynamicCore(spec) => vec![(
                spec.library_artifact.as_str(),
                EngineArtifactKind::DynamicLibrary,
            )],
            Self::Emulator(spec) => {
                let mut refs = vec![(
                    spec.emulator_artifact.as_str(),
                    EngineArtifactKind::Emulator,
                )];
                if let Some(guest) = spec.guest_artifact.as_deref() {
                    refs.push((guest, EngineArtifactKind::Data));
                }
                refs
            }
            Self::CompatibilityLayer(spec) => vec![
                (
                    spec.runtime_artifact.as_str(),
                    EngineArtifactKind::CompatibilityRuntime,
                ),
                (
                    spec.guest_executable_artifact.as_str(),
                    EngineArtifactKind::GuestExecutable,
                ),
            ],
        }
    }

    fn validate_details(&self) -> Result<(), EngineError> {
        match self {
            Self::NativeExecutable(_) => Ok(()),
            Self::NativeReplacementEngine(spec) => {
                if spec.implementation.trim().is_empty() {
                    return Err(EngineError::invalid_launch(
                        "replacement implementation must be non-empty",
                    ));
                }
                validate_relative_path(&spec.game_data_path, "game data path")
            }
            Self::ScriptRuntime(spec) => {
                if spec.language.trim().is_empty() {
                    Err(EngineError::invalid_launch(
                        "script language must be non-empty",
                    ))
                } else {
                    Ok(())
                }
            }
            Self::DynamicCore(spec) => {
                if spec.abi_version != DYNAMIC_CORE_ABI_VERSION {
                    return Err(EngineError::new(
                        EngineErrorCode::AbiMismatch,
                        format!(
                            "launch ABI {} does not match dynamic core ABI {}",
                            spec.abi_version, DYNAMIC_CORE_ABI_VERSION
                        ),
                    ));
                }
                if spec.entry_symbol.trim().is_empty() {
                    Err(EngineError::invalid_launch(
                        "dynamic core entry symbol must be non-empty",
                    ))
                } else {
                    Ok(())
                }
            }
            Self::Emulator(spec) => {
                if spec.machine.trim().is_empty() {
                    Err(EngineError::invalid_launch(
                        "emulator machine must be non-empty",
                    ))
                } else {
                    Ok(())
                }
            }
            Self::CompatibilityLayer(spec) => {
                if spec.layer.trim().is_empty() {
                    Err(EngineError::invalid_launch(
                        "compatibility layer must be non-empty",
                    ))
                } else {
                    Ok(())
                }
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct LaunchPlan {
    pub schema: String,
    pub contract_version: ContractVersion,
    pub session_id: String,
    pub engine_id: String,
    pub platform: String,
    pub abi: String,
    pub spec: EngineLaunchSpec,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    pub working_directory: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

impl LaunchPlan {
    pub fn validate(&self) -> Result<(), EngineError> {
        if self.schema != LAUNCH_PLAN_SCHEMA {
            return Err(EngineError::invalid_launch(format!(
                "unsupported launch plan schema: {}",
                self.schema
            )));
        }
        if !self.contract_version.supports(ENGINE_CONTRACT_VERSION) {
            return Err(EngineError::new(
                EngineErrorCode::UnsupportedContractVersion,
                format!(
                    "launch contract {} is incompatible with {}",
                    self.contract_version, ENGINE_CONTRACT_VERSION
                ),
            ));
        }
        if !validate_component_id(&self.session_id) || !validate_component_id(&self.engine_id) {
            return Err(EngineError::invalid_launch(
                "session_id and engine_id must be safe component ids",
            ));
        }
        if !validate_distribution_target(&self.platform, &self.abi) {
            return Err(EngineError::invalid_launch(format!(
                "unsupported launch target: {}/{}",
                self.platform, self.abi
            )));
        }
        validate_working_directory(&self.working_directory)?;
        if matches!(self.timeout_ms, Some(0)) {
            return Err(EngineError::invalid_launch(
                "timeout_ms must be positive when present",
            ));
        }
        if self
            .env
            .keys()
            .any(|key| !is_environment_key(key) || key.contains('='))
        {
            return Err(EngineError::invalid_launch(
                "environment contains an invalid key",
            ));
        }
        self.spec.validate_details()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeDelivery {
    Bundled,
    External,
    System,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RuntimePackageRuntime {
    pub platform: String,
    pub abi: String,
    pub delivery: RuntimeDelivery,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compatibility_layer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emulator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_translator: Option<String>,
    #[serde(default)]
    pub metadata: BTreeMap<String, String>,
}

impl RuntimePackageRuntime {
    fn validate(&self) -> Result<(), EngineError> {
        if !validate_distribution_target(&self.platform, &self.abi) {
            return Err(EngineError::invalid_manifest(format!(
                "unsupported runtime target: {}/{}",
                self.platform, self.abi
            )));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RuntimePackageManifest {
    pub schema: String,
    pub contract_version: ContractVersion,
    pub package_id: String,
    pub engine: EngineDescriptor,
    pub artifacts: Vec<EngineArtifact>,
    pub launch: LaunchPlan,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<RuntimePackageRuntime>,
}

impl RuntimePackageManifest {
    pub fn from_json(input: &str) -> Result<Self, EngineError> {
        let value: Value = serde_json::from_str(input).map_err(|error| {
            EngineError::invalid_manifest(format!("manifest JSON parse failed: {error}"))
        })?;
        if value.get("schema").and_then(Value::as_str) == Some(RUNTIME_PACKAGE_SCHEMA) {
            let manifest: Self = serde_json::from_value(value).map_err(|error| {
                EngineError::invalid_manifest(format!(
                    "canonical runtime manifest decode failed: {error}"
                ))
            })?;
            manifest.validate()?;
            Ok(manifest)
        } else {
            Self::from_a_runtime_manifest_value(value)
        }
    }

    pub fn to_json(&self) -> Result<String, EngineError> {
        self.validate()?;
        serde_json::to_string_pretty(self).map_err(|error| {
            EngineError::invalid_manifest(format!("manifest JSON encode failed: {error}"))
        })
    }

    pub fn validate(&self) -> Result<(), EngineError> {
        if self.schema != RUNTIME_PACKAGE_SCHEMA {
            return Err(EngineError::invalid_manifest(format!(
                "unsupported runtime package schema: {}",
                self.schema
            )));
        }
        if !self.contract_version.supports(ENGINE_CONTRACT_VERSION) {
            return Err(EngineError::new(
                EngineErrorCode::UnsupportedContractVersion,
                format!(
                    "manifest contract {} is incompatible with {}",
                    self.contract_version, ENGINE_CONTRACT_VERSION
                ),
            ));
        }
        if !validate_component_id(&self.package_id) {
            return Err(EngineError::invalid_manifest(format!(
                "invalid package_id: {}",
                self.package_id
            )));
        }
        self.engine.validate()?;
        self.launch.validate()?;
        if self.launch.engine_id != self.engine.id {
            return Err(EngineError::invalid_manifest(
                "launch engine_id does not match descriptor id",
            ));
        }
        if self.launch.spec.kind() != self.engine.kind {
            return Err(EngineError::invalid_manifest(format!(
                "launch kind {:?} does not match descriptor kind {:?}",
                self.launch.spec.kind(),
                self.engine.kind
            )));
        }

        let mut ids = BTreeSet::new();
        for artifact in &self.artifacts {
            artifact.validate()?;
            if !ids.insert(artifact.id.as_str()) {
                return Err(EngineError::invalid_manifest(format!(
                    "duplicate artifact id: {}",
                    artifact.id
                )));
            }
        }
        for (id, kind) in self.launch.spec.referenced_artifacts() {
            let artifact = self
                .artifacts
                .iter()
                .find(|artifact| artifact.id == id)
                .ok_or_else(|| {
                    EngineError::invalid_manifest(format!(
                        "launch references missing artifact: {id}"
                    ))
                })?;
            if artifact.kind != kind {
                return Err(EngineError::invalid_manifest(format!(
                    "artifact {id} has kind {:?}, expected {:?}",
                    artifact.kind, kind
                )));
            }
            if artifact.platform != self.launch.platform || artifact.abi != self.launch.abi {
                return Err(EngineError::invalid_manifest(format!(
                    "artifact {id} target {}/{} differs from launch target {}/{}",
                    artifact.platform, artifact.abi, self.launch.platform, self.launch.abi
                )));
            }
        }

        if let EngineLaunchSpec::DynamicCore(spec) = &self.launch.spec {
            let artifact = self
                .artifacts
                .iter()
                .find(|artifact| artifact.id == spec.library_artifact)
                .expect("dynamic artifact was checked above");
            if artifact.abi_version != Some(spec.abi_version) {
                return Err(EngineError::new(
                    EngineErrorCode::AbiMismatch,
                    format!(
                        "dynamic plan ABI {} differs from artifact ABI {:?}",
                        spec.abi_version, artifact.abi_version
                    ),
                ));
            }
        }

        if let Some(runtime) = &self.runtime {
            runtime.validate()?;
            if runtime.platform != self.launch.platform || runtime.abi != self.launch.abi {
                return Err(EngineError::invalid_manifest(
                    "runtime target differs from launch target",
                ));
            }
        }

        match &self.launch.spec {
            EngineLaunchSpec::CompatibilityLayer(spec) => {
                let runtime = self.runtime.as_ref().ok_or_else(|| {
                    EngineError::invalid_manifest("compatibility layer requires runtime metadata")
                })?;
                if runtime.compatibility_layer.as_deref() != Some(spec.layer.as_str()) {
                    return Err(EngineError::invalid_manifest(
                        "compatibility layer identity differs between launch and runtime",
                    ));
                }
            }
            EngineLaunchSpec::Emulator(_) if self.runtime.is_none() => {
                return Err(EngineError::invalid_manifest(
                    "emulator requires runtime metadata",
                ));
            }
            _ => {}
        }

        Ok(())
    }

    pub fn conformance(&self) -> Result<ConformanceReport, EngineError> {
        self.validate()?;
        Ok(ConformanceReport {
            package_id: self.package_id.clone(),
            engine_kind: self.engine.kind,
            contract_version: self.contract_version,
            artifact_count: self.artifacts.len(),
        })
    }

    pub fn from_a_runtime_manifest(input: &str) -> Result<Self, EngineError> {
        let value: Value = serde_json::from_str(input).map_err(|error| {
            EngineError::invalid_manifest(format!("A runtime manifest JSON parse failed: {error}"))
        })?;
        Self::from_a_runtime_manifest_value(value)
    }

    fn from_a_runtime_manifest_value(value: Value) -> Result<Self, EngineError> {
        let runtime = value
            .get("runtime")
            .and_then(Value::as_object)
            .ok_or_else(|| EngineError::invalid_manifest("A runtime manifest lacks runtime"))?;

        let selected_engine = string_at(&value, &["selectedEngine", "engine"])
            .or_else(|| {
                value.get("launcherPackageMetadata").and_then(|metadata| {
                    string_at(metadata, &["selectedEngine", "engine", "requestedEngine"])
                })
            })
            .ok_or_else(|| EngineError::invalid_manifest("A runtime manifest lacks engine"))?;
        let start_file = string_at(&value, &["startFile"])
            .ok_or_else(|| EngineError::invalid_manifest("A runtime manifest lacks startFile"))?;
        let abi = runtime
            .get("androidAbi")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                EngineError::invalid_manifest("A runtime manifest lacks runtime.androidAbi")
            })?
            .to_owned();
        let wine_version = runtime
            .get("wineVersion")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                EngineError::invalid_manifest("A runtime manifest lacks runtime.wineVersion")
            })?
            .to_owned();
        let emulator = runtime
            .get("emulator")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let delivery = match runtime
            .get("runtimeDelivery")
            .and_then(Value::as_str)
            .or_else(|| value.get("runtimeDelivery").and_then(Value::as_str))
            .unwrap_or("bundled")
        {
            "bundled" => RuntimeDelivery::Bundled,
            "external" => RuntimeDelivery::External,
            "system" => RuntimeDelivery::System,
            other => {
                return Err(EngineError::invalid_manifest(format!(
                    "unsupported A runtimeDelivery: {other}"
                )))
            }
        };

        let snapshot = value.get("runtimeSettingsSnapshot").or_else(|| {
            value
                .get("launcherPackageMetadata")
                .and_then(|metadata| metadata.get("runtimeSettingsSnapshot"))
        });
        let layer = snapshot
            .and_then(|snapshot| snapshot.get("runtimeWineCompatibilityLayer"))
            .and_then(Value::as_str)
            .unwrap_or(wine_version.as_str())
            .to_owned();
        let cpu_translator = snapshot
            .and_then(|snapshot| snapshot.get("runtimeWineCpuTranslator"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let runtime_id = value
            .get("bundledRuntimeId")
            .and_then(Value::as_str)
            .unwrap_or(wine_version.as_str());
        let package_id = normalize_external_id(
            value
                .get("safeName")
                .and_then(Value::as_str)
                .or_else(|| value.get("gameId").and_then(Value::as_str))
                .unwrap_or("a-runtime-package"),
        );
        let engine_id = normalize_external_id(&selected_engine);

        let descriptor = EngineDescriptor {
            id: engine_id.clone(),
            name: format!("A runtime {selected_engine}"),
            kind: EngineKind::CompatibilityLayer,
            contract_version: ENGINE_CONTRACT_VERSION,
            engine_version: wine_version.clone(),
            capabilities: EngineCapabilities::full_runtime(),
        };
        let artifacts = vec![
            EngineArtifact {
                id: "compat-runtime".to_owned(),
                path: format!("runtime/{}", normalize_external_id(runtime_id)),
                kind: EngineArtifactKind::CompatibilityRuntime,
                platform: "android".to_owned(),
                abi: abi.clone(),
                abi_version: None,
            },
            EngineArtifact {
                id: "guest-executable".to_owned(),
                path: start_file,
                kind: EngineArtifactKind::GuestExecutable,
                platform: "android".to_owned(),
                abi: abi.clone(),
                abi_version: None,
            },
        ];
        let launch = LaunchPlan {
            schema: LAUNCH_PLAN_SCHEMA.to_owned(),
            contract_version: ENGINE_CONTRACT_VERSION,
            session_id: "a-runtime-session".to_owned(),
            engine_id,
            platform: "android".to_owned(),
            abi: abi.clone(),
            spec: EngineLaunchSpec::CompatibilityLayer(CompatibilityLayer {
                runtime_artifact: "compat-runtime".to_owned(),
                guest_executable_artifact: "guest-executable".to_owned(),
                layer: layer.clone(),
            }),
            args: Vec::new(),
            env: BTreeMap::new(),
            working_directory: ".".to_owned(),
            timeout_ms: None,
        };
        let mut metadata = BTreeMap::new();
        metadata.insert(
            "source".to_owned(),
            "work-package-a-runtime-manifest".to_owned(),
        );
        metadata.insert("wine_version".to_owned(), wine_version);
        if !emulator.is_empty() {
            metadata.insert("emulator".to_owned(), emulator.clone());
        }

        let manifest = Self {
            schema: RUNTIME_PACKAGE_SCHEMA.to_owned(),
            contract_version: ENGINE_CONTRACT_VERSION,
            package_id,
            engine: descriptor,
            artifacts,
            launch,
            runtime: Some(RuntimePackageRuntime {
                platform: "android".to_owned(),
                abi,
                delivery,
                compatibility_layer: Some(layer),
                emulator: (!emulator.is_empty()).then_some(emulator),
                cpu_translator,
                metadata,
            }),
        };
        manifest.validate()?;
        Ok(manifest)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ConformanceReport {
    pub package_id: String,
    pub engine_kind: EngineKind,
    pub contract_version: ContractVersion,
    pub artifact_count: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineErrorCode {
    InvalidManifest,
    UnsupportedContractVersion,
    InvalidLaunchPlan,
    Platform,
    Lifecycle,
    Cancelled,
    Timeout,
    Cleanup,
    DynamicLoad,
    MissingSymbol,
    AbiMismatch,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct EngineError {
    pub code: EngineErrorCode,
    pub message: String,
}

impl EngineError {
    pub fn new(code: EngineErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn invalid_manifest(message: impl Into<String>) -> Self {
        Self::new(EngineErrorCode::InvalidManifest, message)
    }

    pub fn invalid_launch(message: impl Into<String>) -> Self {
        Self::new(EngineErrorCode::InvalidLaunchPlan, message)
    }

    pub fn lifecycle(message: impl Into<String>) -> Self {
        Self::new(EngineErrorCode::Lifecycle, message)
    }

    pub fn platform(message: impl Into<String>) -> Self {
        Self::new(EngineErrorCode::Platform, message)
    }
}

impl Display for EngineError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{:?}: {}", self.code, self.message)
    }
}

impl Error for EngineError {}

fn validate_relative_path(value: &str, label: &str) -> Result<(), EngineError> {
    let normalized = value.replace('\\', "/");
    if normalized.trim().is_empty()
        || normalized.starts_with('/')
        || normalized.contains(':')
        || normalized
            .split('/')
            .any(|segment| segment == ".." || segment.is_empty())
    {
        return Err(EngineError::invalid_manifest(format!(
            "unsafe {label}: {value}"
        )));
    }
    Ok(())
}

fn validate_working_directory(value: &str) -> Result<(), EngineError> {
    if value == "." {
        return Ok(());
    }
    validate_relative_path(value, "working directory")
        .map_err(|error| EngineError::invalid_launch(error.message))
}

fn is_environment_key(key: &str) -> bool {
    let mut chars = key.chars();
    matches!(chars.next(), Some(first) if first == '_' || first.is_ascii_alphabetic())
        && chars.all(|character| character == '_' || character.is_ascii_alphanumeric())
}

fn string_at(value: &Value, names: &[&str]) -> Option<String> {
    names
        .iter()
        .find_map(|name| value.get(*name).and_then(Value::as_str))
        .map(ToOwned::to_owned)
}

fn normalize_external_id(value: &str) -> String {
    let mut normalized = String::with_capacity(value.len());
    for character in value.chars() {
        if character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.') {
            normalized.push(character.to_ascii_lowercase());
        } else if !normalized.ends_with('-') {
            normalized.push('-');
        }
    }
    let normalized = normalized.trim_matches(|character| matches!(character, '-' | '_' | '.'));
    if normalized.is_empty() {
        "external-runtime".to_owned()
    } else {
        normalized.chars().take(64).collect()
    }
}
