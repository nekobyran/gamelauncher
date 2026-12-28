use crate::engine_contract::{EngineError, EngineKind, RuntimePackageManifest};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct ProcessId(pub u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct SurfaceId(pub u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct AudioStreamId(pub u64);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessRequest {
    pub program: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub working_directory: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessExit {
    pub code: Option<i32>,
    pub signalled: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SurfaceRequest {
    pub native_handle: u64,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioRequest {
    pub sample_rate: u32,
    pub channels: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InputState {
    pub enabled: bool,
    pub relative_pointer: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostEvidenceLevel {
    SourceOnly,
    RuntimePartial,
    RuntimeVerified,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PlatformCapabilityProfile {
    pub platform: String,
    pub abi: String,
    pub process: bool,
    pub filesystem: bool,
    pub surface: bool,
    pub audio: bool,
    pub input: bool,
    pub window: bool,
    pub runtime: bool,
    pub evidence_level: HostEvidenceLevel,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostConformanceStatus {
    RuntimePass,
    RuntimePartial,
    SourceOnly,
    TargetMismatch,
    MissingCapabilities,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct HostConformanceReport {
    pub package_id: String,
    pub engine_kind: EngineKind,
    pub platform: String,
    pub abi: String,
    pub status: HostConformanceStatus,
    pub missing_capabilities: Vec<String>,
}

impl HostConformanceReport {
    pub fn adapter_compatible(&self) -> bool {
        matches!(
            self.status,
            HostConformanceStatus::RuntimePass
                | HostConformanceStatus::RuntimePartial
                | HostConformanceStatus::SourceOnly
        )
    }

    pub fn runtime_verified(&self) -> bool {
        self.status == HostConformanceStatus::RuntimePass
    }
}

pub fn evaluate_host_conformance(
    manifest: &RuntimePackageManifest,
    profile: &PlatformCapabilityProfile,
) -> Result<HostConformanceReport, EngineError> {
    manifest.validate()?;

    if manifest.launch.platform != profile.platform || manifest.launch.abi != profile.abi {
        return Ok(HostConformanceReport {
            package_id: manifest.package_id.clone(),
            engine_kind: manifest.engine.kind,
            platform: profile.platform.clone(),
            abi: profile.abi.clone(),
            status: HostConformanceStatus::TargetMismatch,
            missing_capabilities: Vec::new(),
        });
    }

    let mut missing = Vec::new();
    let mut require = |name: &str, available: bool| {
        if !available {
            missing.push(name.to_owned());
        }
    };

    match manifest.engine.kind {
        EngineKind::NativeExecutable
        | EngineKind::NativeReplacementEngine
        | EngineKind::ScriptRuntime => {
            require("process", profile.process);
            require("filesystem", profile.filesystem);
        }
        EngineKind::DynamicCore => {
            require("filesystem", profile.filesystem);
            require("runtime", profile.runtime);
        }
        EngineKind::Emulator | EngineKind::CompatibilityLayer => {
            require("process", profile.process);
            require("filesystem", profile.filesystem);
            require("runtime", profile.runtime);
        }
    }

    let status = if !missing.is_empty() {
        HostConformanceStatus::MissingCapabilities
    } else {
        match profile.evidence_level {
            HostEvidenceLevel::SourceOnly => HostConformanceStatus::SourceOnly,
            HostEvidenceLevel::RuntimePartial => HostConformanceStatus::RuntimePartial,
            HostEvidenceLevel::RuntimeVerified => HostConformanceStatus::RuntimePass,
        }
    };

    Ok(HostConformanceReport {
        package_id: manifest.package_id.clone(),
        engine_kind: manifest.engine.kind,
        platform: profile.platform.clone(),
        abi: profile.abi.clone(),
        status,
        missing_capabilities: missing,
    })
}

pub trait ProcessAdapter {
    fn spawn_process(&mut self, request: &ProcessRequest) -> Result<ProcessId, EngineError>;
    fn poll_process(&mut self, process: ProcessId) -> Result<Option<ProcessExit>, EngineError>;
    fn cancel_process(&mut self, process: ProcessId) -> Result<(), EngineError>;
    fn cleanup_process(&mut self, process: ProcessId) -> Result<(), EngineError>;
}

pub trait FilesystemAdapter {
    fn path_exists(&self, path: &str) -> Result<bool, EngineError>;
    fn read_file(&self, path: &str) -> Result<Vec<u8>, EngineError>;
    fn create_runtime_directory(&mut self, session_id: &str) -> Result<String, EngineError>;
    fn remove_runtime_directory(&mut self, session_id: &str) -> Result<(), EngineError>;
}

pub trait SurfaceAdapter {
    fn attach_surface(&mut self, request: SurfaceRequest) -> Result<SurfaceId, EngineError>;
    fn resize_surface(
        &mut self,
        surface: SurfaceId,
        width: u32,
        height: u32,
    ) -> Result<(), EngineError>;
    fn detach_surface(&mut self, surface: SurfaceId) -> Result<(), EngineError>;
}

pub trait AudioAdapter {
    fn open_audio(&mut self, request: AudioRequest) -> Result<AudioStreamId, EngineError>;
    fn close_audio(&mut self, stream: AudioStreamId) -> Result<(), EngineError>;
}

pub trait InputAdapter {
    fn set_input_state(&mut self, state: InputState) -> Result<(), EngineError>;
}

pub trait WindowAdapter {
    fn set_focus(&mut self, focused: bool) -> Result<(), EngineError>;
    fn set_fullscreen(&mut self, fullscreen: bool) -> Result<(), EngineError>;
    fn set_cursor_visible(&mut self, visible: bool) -> Result<(), EngineError>;
}

pub trait RuntimeAdapter {
    fn prepare_runtime(&mut self, manifest: &RuntimePackageManifest) -> Result<(), EngineError>;
    fn cleanup_runtime(&mut self, session_id: &str) -> Result<(), EngineError>;
}

pub trait PlatformAdapter:
    ProcessAdapter
    + FilesystemAdapter
    + SurfaceAdapter
    + AudioAdapter
    + InputAdapter
    + WindowAdapter
    + RuntimeAdapter
{
}

impl<T> PlatformAdapter for T where
    T: ProcessAdapter
        + FilesystemAdapter
        + SurfaceAdapter
        + AudioAdapter
        + InputAdapter
        + WindowAdapter
        + RuntimeAdapter
{
}
