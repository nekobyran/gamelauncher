use crate::engine_contract::{EngineError, EngineKind};
use crate::{validate_component_id, validate_distribution_target};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FirstClassPlatform {
    Windows,
    Linux,
    Macos,
    Android,
    Ios,
}

pub const FIRST_CLASS_PLATFORMS: [FirstClassPlatform; 5] = [
    FirstClassPlatform::Windows,
    FirstClassPlatform::Linux,
    FirstClassPlatform::Macos,
    FirstClassPlatform::Android,
    FirstClassPlatform::Ios,
];

impl FirstClassPlatform {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Macos => "macos",
            Self::Android => "android",
            Self::Ios => "ios",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityState {
    Implemented,
    UnsupportedWithReason,
    BlockedByEnvironment,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CapabilityStatus {
    pub state: CapabilityState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl CapabilityStatus {
    pub const fn implemented() -> Self {
        Self {
            state: CapabilityState::Implemented,
            reason: None,
        }
    }

    pub fn unsupported(reason: impl Into<String>) -> Self {
        Self {
            state: CapabilityState::UnsupportedWithReason,
            reason: Some(reason.into()),
        }
    }

    pub fn blocked(reason: impl Into<String>) -> Self {
        Self {
            state: CapabilityState::BlockedByEnvironment,
            reason: Some(reason.into()),
        }
    }

    pub fn validate(&self) -> Result<(), EngineError> {
        match self.state {
            CapabilityState::Implemented if self.reason.is_none() => Ok(()),
            CapabilityState::Implemented => Err(EngineError::invalid_manifest(
                "implemented capability must not carry a reason",
            )),
            CapabilityState::UnsupportedWithReason | CapabilityState::BlockedByEnvironment => {
                if self
                    .reason
                    .as_deref()
                    .is_some_and(|reason| !reason.trim().is_empty())
                {
                    Ok(())
                } else {
                    Err(EngineError::invalid_manifest(
                        "non-implemented capability requires a non-empty reason",
                    ))
                }
            }
        }
    }

    pub const fn is_implemented(&self) -> bool {
        matches!(self.state, CapabilityState::Implemented)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Store,
    LocalLibrary,
    Custom,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderOperation {
    Authenticate,
    SyncLibrary,
    Install,
    Update,
    Repair,
    Move,
    Import,
    Uninstall,
    CloudSave,
    LocalSave,
    Download,
    Verify,
}

pub const PROVIDER_OPERATIONS: [ProviderOperation; 12] = [
    ProviderOperation::Authenticate,
    ProviderOperation::SyncLibrary,
    ProviderOperation::Install,
    ProviderOperation::Update,
    ProviderOperation::Repair,
    ProviderOperation::Move,
    ProviderOperation::Import,
    ProviderOperation::Uninstall,
    ProviderOperation::CloudSave,
    ProviderOperation::LocalSave,
    ProviderOperation::Download,
    ProviderOperation::Verify,
];

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProviderPlatformCapabilities {
    pub platform: FirstClassPlatform,
    pub operations: BTreeMap<ProviderOperation, CapabilityStatus>,
}

impl ProviderPlatformCapabilities {
    pub fn validate(&self) -> Result<(), EngineError> {
        validate_operation_matrix(
            "provider",
            &self.operations,
            &PROVIDER_OPERATIONS,
            self.platform,
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProviderDescriptor {
    pub id: String,
    pub display_name: String,
    pub kind: ProviderKind,
    pub platforms: Vec<ProviderPlatformCapabilities>,
}

impl ProviderDescriptor {
    pub fn validate(&self) -> Result<(), EngineError> {
        if !validate_component_id(&self.id) {
            return Err(EngineError::invalid_manifest(format!(
                "invalid provider id: {}",
                self.id
            )));
        }
        if self.display_name.trim().is_empty() {
            return Err(EngineError::invalid_manifest(
                "provider display_name must be non-empty",
            ));
        }
        validate_first_class_platform_matrix(
            "provider",
            self.platforms.iter().map(|entry| entry.platform),
        )?;
        for platform in &self.platforms {
            platform.validate()?;
        }
        Ok(())
    }

    pub fn capability(
        &self,
        platform: FirstClassPlatform,
        operation: ProviderOperation,
    ) -> Option<&CapabilityStatus> {
        self.platforms
            .iter()
            .find(|entry| entry.platform == platform)
            .and_then(|entry| entry.operations.get(&operation))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunnerKind {
    Native,
    CompatibilityLayer,
    Emulator,
    Engine,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunnerOperation {
    Discover,
    Import,
    Download,
    Update,
    Select,
    Rollback,
}

pub const RUNNER_OPERATIONS: [RunnerOperation; 6] = [
    RunnerOperation::Discover,
    RunnerOperation::Import,
    RunnerOperation::Download,
    RunnerOperation::Update,
    RunnerOperation::Select,
    RunnerOperation::Rollback,
];

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RunnerTarget {
    pub platform: FirstClassPlatform,
    pub abi: String,
}

impl RunnerTarget {
    pub fn validate(&self) -> Result<(), EngineError> {
        if validate_distribution_target(self.platform.as_str(), &self.abi) {
            Ok(())
        } else {
            Err(EngineError::invalid_manifest(format!(
                "unsupported runner target: {}/{}",
                self.platform.as_str(),
                self.abi
            )))
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RunnerPlatformCapabilities {
    pub platform: FirstClassPlatform,
    pub operations: BTreeMap<RunnerOperation, CapabilityStatus>,
}

impl RunnerPlatformCapabilities {
    pub fn validate(&self) -> Result<(), EngineError> {
        validate_operation_matrix(
            "runner",
            &self.operations,
            &RUNNER_OPERATIONS,
            self.platform,
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RunnerDescriptor {
    pub id: String,
    pub display_name: String,
    pub kind: RunnerKind,
    pub engine_kinds: BTreeSet<EngineKind>,
    pub targets: Vec<RunnerTarget>,
    pub platforms: Vec<RunnerPlatformCapabilities>,
}

impl RunnerDescriptor {
    pub fn validate(&self) -> Result<(), EngineError> {
        if !validate_component_id(&self.id) {
            return Err(EngineError::invalid_manifest(format!(
                "invalid runner id: {}",
                self.id
            )));
        }
        if self.display_name.trim().is_empty() {
            return Err(EngineError::invalid_manifest(
                "runner display_name must be non-empty",
            ));
        }
        if self.engine_kinds.is_empty() {
            return Err(EngineError::invalid_manifest(
                "runner must declare at least one engine kind",
            ));
        }
        if !self
            .engine_kinds
            .iter()
            .all(|engine_kind| runner_kind_accepts_engine(self.kind, *engine_kind))
        {
            return Err(EngineError::invalid_manifest(
                "runner kind and engine kind declarations disagree",
            ));
        }

        validate_first_class_platform_matrix(
            "runner",
            self.platforms.iter().map(|entry| entry.platform),
        )?;
        for platform in &self.platforms {
            platform.validate()?;
        }

        let mut targets = BTreeSet::new();
        for target in &self.targets {
            target.validate()?;
            if !targets.insert((target.platform, target.abi.as_str())) {
                return Err(EngineError::invalid_manifest(format!(
                    "duplicate runner target: {}/{}",
                    target.platform.as_str(),
                    target.abi
                )));
            }
        }
        if self.targets.is_empty() {
            return Err(EngineError::invalid_manifest(
                "runner must declare at least one supported target",
            ));
        }
        Ok(())
    }

    pub fn capability(
        &self,
        platform: FirstClassPlatform,
        operation: RunnerOperation,
    ) -> Option<&CapabilityStatus> {
        self.platforms
            .iter()
            .find(|entry| entry.platform == platform)
            .and_then(|entry| entry.operations.get(&operation))
    }

    pub fn supports_target(&self, platform: FirstClassPlatform, abi: &str) -> bool {
        self.targets
            .iter()
            .any(|target| target.platform == platform && target.abi == abi)
    }
}

fn runner_kind_accepts_engine(kind: RunnerKind, engine_kind: EngineKind) -> bool {
    match kind {
        RunnerKind::Native => engine_kind == EngineKind::NativeExecutable,
        RunnerKind::CompatibilityLayer => engine_kind == EngineKind::CompatibilityLayer,
        RunnerKind::Emulator => engine_kind == EngineKind::Emulator,
        RunnerKind::Engine => matches!(
            engine_kind,
            EngineKind::NativeReplacementEngine
                | EngineKind::ScriptRuntime
                | EngineKind::DynamicCore
        ),
    }
}

fn validate_first_class_platform_matrix(
    label: &str,
    platforms: impl IntoIterator<Item = FirstClassPlatform>,
) -> Result<(), EngineError> {
    let platforms = platforms.into_iter().collect::<BTreeSet<_>>();
    let required = FIRST_CLASS_PLATFORMS.into_iter().collect::<BTreeSet<_>>();
    if platforms == required {
        Ok(())
    } else {
        Err(EngineError::invalid_manifest(format!(
                        "{label} capability matrix must declare windows, linux, macos, android, and ios exactly once"
        )))
    }
}

fn validate_operation_matrix<O>(
    label: &str,
    operations: &BTreeMap<O, CapabilityStatus>,
    required_operations: &[O],
    platform: FirstClassPlatform,
) -> Result<(), EngineError>
where
    O: Copy + Ord,
{
    if operations.len() != required_operations.len()
        || required_operations
            .iter()
            .any(|operation| !operations.contains_key(operation))
    {
        return Err(EngineError::invalid_manifest(format!(
            "{label} capability matrix is incomplete for {}",
            platform.as_str()
        )));
    }
    for status in operations.values() {
        status.validate()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider_operations(
        status: CapabilityStatus,
    ) -> BTreeMap<ProviderOperation, CapabilityStatus> {
        PROVIDER_OPERATIONS
            .into_iter()
            .map(|operation| (operation, status.clone()))
            .collect()
    }

    fn runner_operations(status: CapabilityStatus) -> BTreeMap<RunnerOperation, CapabilityStatus> {
        RUNNER_OPERATIONS
            .into_iter()
            .map(|operation| (operation, status.clone()))
            .collect()
    }

    fn provider_platforms() -> Vec<ProviderPlatformCapabilities> {
        FIRST_CLASS_PLATFORMS
            .into_iter()
            .map(|platform| ProviderPlatformCapabilities {
                platform,
                operations: provider_operations(CapabilityStatus::implemented()),
            })
            .collect()
    }

    fn runner_platforms() -> Vec<RunnerPlatformCapabilities> {
        FIRST_CLASS_PLATFORMS
            .into_iter()
            .map(|platform| RunnerPlatformCapabilities {
                platform,
                operations: runner_operations(CapabilityStatus::implemented()),
            })
            .collect()
    }

    #[test]
    fn capability_status_is_fail_closed() {
        assert!(CapabilityStatus::implemented().validate().is_ok());
        assert!(CapabilityStatus::unsupported("provider API unavailable")
            .validate()
            .is_ok());
        assert!(CapabilityStatus::blocked("runtime not installed")
            .validate()
            .is_ok());

        assert!(CapabilityStatus {
            state: CapabilityState::Implemented,
            reason: Some("unexpected".to_owned()),
        }
        .validate()
        .is_err());
        assert!(CapabilityStatus {
            state: CapabilityState::UnsupportedWithReason,
            reason: None,
        }
        .validate()
        .is_err());
        assert!(CapabilityStatus {
            state: CapabilityState::BlockedByEnvironment,
            reason: Some("   ".to_owned()),
        }
        .validate()
        .is_err());
    }

    #[test]
    fn provider_requires_complete_five_platform_operation_matrix() {
        let provider = ProviderDescriptor {
            id: "store-provider".to_owned(),
            display_name: "Store Provider".to_owned(),
            kind: ProviderKind::Store,
            platforms: provider_platforms(),
        };
        provider.validate().unwrap();

        let mut incomplete = provider.clone();
        incomplete.platforms.pop();
        assert!(incomplete.validate().is_err());

        let mut missing_operation = provider;
        missing_operation.platforms[0]
            .operations
            .remove(&ProviderOperation::Verify);
        assert!(missing_operation.validate().is_err());
    }

    #[test]
    fn runner_targets_reuse_distribution_target_validation() {
        assert!(RunnerTarget {
            platform: FirstClassPlatform::Windows,
            abi: "x64".to_owned(),
        }
        .validate()
        .is_ok());
        assert!(RunnerTarget {
            platform: FirstClassPlatform::Linux,
            abi: "arm64".to_owned(),
        }
        .validate()
        .is_ok());
        assert!(RunnerTarget {
            platform: FirstClassPlatform::Macos,
            abi: "x64".to_owned(),
        }
        .validate()
        .is_ok());
        assert!(RunnerTarget {
            platform: FirstClassPlatform::Android,
            abi: "arm64-v8a".to_owned(),
        }
        .validate()
        .is_ok());
        assert!(RunnerTarget {
            platform: FirstClassPlatform::Ios,
            abi: "arm64".to_owned(),
        }
        .validate()
        .is_ok());
        assert!(RunnerTarget {
            platform: FirstClassPlatform::Ios,
            abi: "x64".to_owned(),
        }
        .validate()
        .is_ok());

        assert!(RunnerTarget {
            platform: FirstClassPlatform::Android,
            abi: "x64".to_owned(),
        }
        .validate()
        .is_err());
        assert!(RunnerTarget {
            platform: FirstClassPlatform::Macos,
            abi: "armeabi-v7a".to_owned(),
        }
        .validate()
        .is_err());
    }

    #[test]
    fn runner_kind_is_separate_from_provider_and_engine_kind_is_consistent() {
        let runner = RunnerDescriptor {
            id: "compat-runner".to_owned(),
            display_name: "Compatibility Runner".to_owned(),
            kind: RunnerKind::CompatibilityLayer,
            engine_kinds: BTreeSet::from([EngineKind::CompatibilityLayer]),
            targets: vec![
                RunnerTarget {
                    platform: FirstClassPlatform::Linux,
                    abi: "x64".to_owned(),
                },
                RunnerTarget {
                    platform: FirstClassPlatform::Macos,
                    abi: "arm64".to_owned(),
                },
                RunnerTarget {
                    platform: FirstClassPlatform::Android,
                    abi: "arm64-v8a".to_owned(),
                },
            ],
            platforms: runner_platforms(),
        };
        runner.validate().unwrap();
        assert!(runner.supports_target(FirstClassPlatform::Linux, "x64"));
        assert!(!runner.supports_target(FirstClassPlatform::Windows, "x64"));

        let mut invalid = runner;
        invalid.engine_kinds = BTreeSet::from([EngineKind::Emulator]);
        assert!(invalid.validate().is_err());
    }

    #[test]
    fn provider_and_runner_can_be_selected_independently() {
        let provider = ProviderDescriptor {
            id: "remote-store".to_owned(),
            display_name: "Remote Store".to_owned(),
            kind: ProviderKind::Store,
            platforms: provider_platforms(),
        };
        let runner = RunnerDescriptor {
            id: "portable-compat-runtime".to_owned(),
            display_name: "Portable Compatibility Runtime".to_owned(),
            kind: RunnerKind::CompatibilityLayer,
            engine_kinds: BTreeSet::from([EngineKind::CompatibilityLayer]),
            targets: vec![
                RunnerTarget {
                    platform: FirstClassPlatform::Linux,
                    abi: "x64".to_owned(),
                },
                RunnerTarget {
                    platform: FirstClassPlatform::Android,
                    abi: "arm64-v8a".to_owned(),
                },
            ],
            platforms: runner_platforms(),
        };

        provider.validate().unwrap();
        runner.validate().unwrap();

        assert_eq!(provider.id, "remote-store");
        assert_eq!(runner.id, "portable-compat-runtime");
        assert_eq!(
            provider
                .capability(FirstClassPlatform::Linux, ProviderOperation::SyncLibrary,)
                .unwrap()
                .state,
            CapabilityState::Implemented
        );
        assert_eq!(
            runner
                .capability(FirstClassPlatform::Linux, RunnerOperation::Select)
                .unwrap()
                .state,
            CapabilityState::Implemented
        );

        let provider_json = serde_json::to_value(&provider).unwrap();
        assert!(provider_json.get("runner").is_none());
        assert!(provider_json.get("executable").is_none());
    }
}
