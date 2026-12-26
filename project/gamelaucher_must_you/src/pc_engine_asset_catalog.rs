//! Android Wine asset manifest catalogue mirrored from Flutter
//! `PcEngineAssetCatalog` (`lib/services/pc_engine_asset_catalog.dart`).
//!
//! The catalogue reports what the bundled manifests actually prove. A payload
//! without a fresh launch proof stays `ProofRequired`; missing payloads stay
//! `Missing`. Nothing here upgrades a manifest entry to a verified runtime.

use serde_json::Value;

pub const NATIVE_WINE_ENGINE_MANIFEST: &str =
    "flutter_assets/assets/engines/windows/native-wine-engine.json";
pub const WINE_ANDROID_ABI_MANIFEST: &str =
    "flutter_assets/assets/engines/windows/wine-android-abi-assets.json";
const ABI_MANIFEST_DISPLAY_PATH: &str = "assets/engines/windows/wine-android-abi-assets.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PcEngineAssetState {
    Ready,
    ProofRequired,
    ManifestOnly,
    Missing,
}

impl PcEngineAssetState {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ready => "可用",
            Self::ProofRequired => "需运行验证",
            Self::ManifestOnly => "仅配置清单",
            Self::Missing => "未安装",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcEngineAssetEntry {
    pub id: String,
    pub category: String,
    pub label: String,
    pub version: String,
    pub state: PcEngineAssetState,
    pub path: String,
    pub detail: String,
    pub bytes: u64,
}

impl PcEngineAssetEntry {
    pub fn size_label(&self) -> String {
        if self.bytes == 0 {
            return "—".into();
        }
        let units = ["B", "KB", "MB", "GB"];
        let mut value = self.bytes as f64;
        let mut unit = 0usize;
        while value >= 1024.0 && unit < units.len() - 1 {
            value /= 1024.0;
            unit += 1;
        }
        if unit < 2 {
            format!("{value:.0} {}", units[unit])
        } else {
            format!("{value:.1} {}", units[unit])
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcEngineAssetCatalog {
    pub entries: Vec<PcEngineAssetEntry>,
    pub generated_at: String,
    pub selected_abi: String,
    pub runnable_abis: Vec<String>,
}

impl PcEngineAssetCatalog {
    pub fn has_verified_runtime(&self) -> bool {
        self.runnable_abis.iter().any(|abi| abi == &self.selected_abi)
    }

    pub fn from_manifests(
        native_manifest: &str,
        abi_manifest: &str,
        selected_abi: &str,
    ) -> Result<Self, String> {
        let native_value = decode_object(native_manifest, NATIVE_WINE_ENGINE_MANIFEST)?;
        let abi_value = decode_object(abi_manifest, WINE_ANDROID_ABI_MANIFEST)?;
        let native = native_value
            .as_object()
            .ok_or_else(|| format!("{NATIVE_WINE_ENGINE_MANIFEST} 不是 JSON 对象"))?;
        let abi = abi_value
            .as_object()
            .ok_or_else(|| format!("{WINE_ANDROID_ABI_MANIFEST} 不是 JSON 对象"))?;

        let wine_version = text(
            abi.get("wineVersion")
                .filter(|value| !value.is_null())
                .or_else(|| native.get("wineVersion")),
            "未知版本",
        )
        .replacen("Wine version ", "", 1);
        let runnable_abis = strings(abi.get("runnableAndroidAbis"));
        let build_slots = maps(abi.get("buildSlots"));
        let selected_slot = build_slots
            .iter()
            .find(|slot| slot.get("abi").and_then(Value::as_str) == Some(selected_abi))
            .or_else(|| build_slots.first());
        let size_slots = maps(
            map(abi.get("sizeAndDependencyAudit")).and_then(|audit| audit.get("slots")),
        );
        let selected_size_slot = size_slots
            .iter()
            .find(|slot| slot.get("abi").and_then(Value::as_str) == Some(selected_abi));
        let runtime_bytes = integer(selected_size_slot.and_then(|slot| slot.get("artifactSizeBytes")));
        let payload_audit = map(abi.get("rendererBackendPayloadAudit"));
        let renderer_slots = maps(payload_audit.and_then(|audit| audit.get("slots")));
        let renderer_slot = renderer_slots
            .iter()
            .find(|slot| slot.get("abi").and_then(Value::as_str) == Some(selected_abi));
        let backends = maps(renderer_slot.and_then(|slot| slot.get("backends")));
        let backend = |id: &str| {
            backends
                .iter()
                .find(|entry| entry.get("id").and_then(Value::as_str) == Some(id))
        };

        let runtime_payload_ready = selected_slot
            .and_then(|slot| slot.get("runtimePayloadReady"))
            .and_then(Value::as_bool)
            == Some(true);
        let launch_proof_verified = selected_slot
            .and_then(|slot| slot.get("launchProofVerified"))
            .and_then(Value::as_bool)
            == Some(true)
            && selected_slot
                .and_then(|slot| slot.get("launchProofFreshForArtifact"))
                .and_then(Value::as_bool)
                == Some(true);
        let artifact_path = text(
            selected_slot.and_then(|slot| slot.get("artifactPayload")),
            &format!("release/native_wine/android/{selected_abi}/wine-debug.apk"),
        );
        let wined3d = backend("wined3d");
        let dxvk = backend("dxvk");
        let vkd3d = backend("vkd3d-proton");
        let payload_state = |payload: Option<&&serde_json::Map<String, Value>>| {
            if payload
                .and_then(|value| value.get("payloadPresent"))
                .and_then(Value::as_bool)
                != Some(true)
            {
                PcEngineAssetState::Missing
            } else if launch_proof_verified {
                PcEngineAssetState::Ready
            } else {
                PcEngineAssetState::ProofRequired
            }
        };
        let entry = |id: &str,
                     category: &str,
                     label: String,
                     version: String,
                     state: PcEngineAssetState,
                     path: String,
                     detail: String,
                     bytes: u64| PcEngineAssetEntry {
            id: id.into(),
            category: category.into(),
            label,
            version,
            state,
            path,
            detail,
            bytes,
        };

        let entries = vec![
            entry(
                "firmware",
                "固件",
                "Wine Android 运行清单".into(),
                format!("schema {}", integer(abi.get("schema"))),
                PcEngineAssetState::ManifestOnly,
                ABI_MANIFEST_DISPLAY_PATH.into(),
                format!("清单存在不等于运行验证；当前 ABI：{selected_abi}"),
                0,
            ),
            entry(
                "wine",
                "兼容层",
                format!("Wine {wine_version}"),
                wine_version.clone(),
                if !runtime_payload_ready {
                    PcEngineAssetState::Missing
                } else if launch_proof_verified {
                    PcEngineAssetState::Ready
                } else {
                    PcEngineAssetState::ProofRequired
                },
                artifact_path,
                if launch_proof_verified {
                    format!("{selected_abi} 运行载荷与当前构件验证一致")
                } else {
                    format!("{selected_abi} 构件存在，但缺少当前构件的有效启动证明")
                },
                runtime_bytes,
            ),
            entry(
                "translator",
                "转译器",
                "Box64 / Box86 / FEX".into(),
                "未随当前 Wine 构件提供".into(),
                PcEngineAssetState::Missing,
                "external translator payload".into(),
                "ARM 设备运行 x86/x64 游戏需要独立转译载荷与设备验证".into(),
                0,
            ),
            entry(
                "gpu",
                "GPU 驱动",
                "WineD3D / 系统 OpenGL".into(),
                wine_version.clone(),
                payload_state(wined3d),
                text(
                    wined3d.and_then(|value| value.get("matchedEntries")),
                    "WineD3D payload",
                ),
                text(
                    wined3d.and_then(|value| value.get("payloadEvidence")),
                    "GPU 后端状态未记录",
                ),
                0,
            ),
            entry(
                "dxvk",
                "DXVK",
                "DXVK D3D9–D3D11".into(),
                "未捆绑".into(),
                payload_state(dxvk),
                "dxvk translator payload".into(),
                text(
                    dxvk.and_then(|value| value.get("payloadEvidence")),
                    "DXVK 载荷未记录",
                ),
                0,
            ),
            entry(
                "vkd3d",
                "VKD3D",
                "VKD3D-Proton D3D12".into(),
                "未捆绑".into(),
                payload_state(vkd3d),
                "vkd3d-proton translator payload".into(),
                text(
                    vkd3d.and_then(|value| value.get("payloadEvidence")),
                    "VKD3D 载荷未记录",
                ),
                0,
            ),
        ];

        Ok(Self {
            entries,
            generated_at: text(abi.get("generatedAt"), "未知"),
            selected_abi: selected_abi.into(),
            runnable_abis,
        })
    }
}

fn decode_object(source: &str, path: &str) -> Result<Value, String> {
    let value: Value =
        serde_json::from_str(source).map_err(|error| format!("{path} 不是有效 JSON：{error}"))?;
    if !value.is_object() {
        return Err(format!("{path} 不是 JSON 对象"));
    }
    Ok(value)
}

fn map(value: Option<&Value>) -> Option<&serde_json::Map<String, Value>> {
    value.and_then(Value::as_object)
}

fn maps(value: Option<&Value>) -> Vec<&serde_json::Map<String, Value>> {
    value
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_object).collect())
        .unwrap_or_default()
}

fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn text(value: Option<&Value>, fallback: &str) -> String {
    match value {
        Some(Value::String(text)) if !text.trim().is_empty() => text.trim().to_owned(),
        Some(Value::Array(items)) if !items.is_empty() => items
            .iter()
            .map(|item| match item {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            })
            .collect::<Vec<_>>()
            .join(", "),
        _ => fallback.to_owned(),
    }
}

fn integer(value: Option<&Value>) -> u64 {
    value.and_then(Value::as_u64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_catalog_reports_proof_required_until_launch_proof_is_fresh() {
        let native = r#"{"wineVersion":"11.11"}"#;
        let abi = r#"{
            "schema": 3,
            "generatedAt": "2026-12-26 12:00:00 +08:00",
            "wineVersion": "Wine version 11.11",
            "runnableAndroidAbis": [],
            "buildSlots": [{
                "abi": "x86_64",
                "runtimePayloadReady": true,
                "launchProofVerified": false,
                "launchProofFreshForArtifact": false,
                "artifactPayload": "release/native_wine/android/x86_64/wine-debug.apk"
            }],
            "sizeAndDependencyAudit": {"slots": [{"abi": "x86_64", "artifactSizeBytes": 216549188}]},
            "rendererBackendPayloadAudit": {"slots": [{"abi": "x86_64", "backends": [
                {"id": "wined3d", "payloadPresent": true, "payloadEvidence": "wine_wined3d_dll_present", "matchedEntries": "assets/x86_64/lib/wine/x86_64-windows/wined3d.dll"},
                {"id": "dxvk", "payloadPresent": true, "payloadEvidence": "dxvk_markers_present"},
                {"id": "vkd3d-proton", "payloadPresent": false, "payloadEvidence": "vkd3d_payload_missing"}
            ]}]}
        }"#;
        let catalog = PcEngineAssetCatalog::from_manifests(native, abi, "x86_64").unwrap();
        let ids: Vec<&str> = catalog.entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["firmware", "wine", "translator", "gpu", "dxvk", "vkd3d"]);
        assert!(!catalog.has_verified_runtime());
        assert_eq!(catalog.entries[0].state, PcEngineAssetState::ManifestOnly);
        assert_eq!(catalog.entries[0].version, "schema 3");
        assert_eq!(catalog.entries[1].label, "Wine 11.11");
        assert_eq!(catalog.entries[1].state, PcEngineAssetState::ProofRequired);
        assert_eq!(catalog.entries[1].size_label(), "206.5 MB");
        assert_eq!(catalog.entries[2].state, PcEngineAssetState::Missing);
        assert_eq!(catalog.entries[3].state, PcEngineAssetState::ProofRequired);
        assert_eq!(catalog.entries[3].path, "assets/x86_64/lib/wine/x86_64-windows/wined3d.dll");
        assert_eq!(catalog.entries[4].detail, "dxvk_markers_present");
        assert_eq!(catalog.entries[5].state, PcEngineAssetState::Missing);
        assert_eq!(catalog.entries[5].size_label(), "—");
    }

    #[test]
    fn verified_runtime_requires_fresh_proof_and_runnable_abi() {
        let native = r#"{"wineVersion":"11.11"}"#;
        let abi = r#"{
            "schema": 3, "generatedAt": "now", "wineVersion": "Wine version 11.11",
            "runnableAndroidAbis": ["x86_64"],
            "buildSlots": [{"abi": "x86_64", "runtimePayloadReady": true, "launchProofVerified": true, "launchProofFreshForArtifact": true}],
            "rendererBackendPayloadAudit": {"slots": [{"abi": "x86_64", "backends": [{"id": "wined3d", "payloadPresent": true}]}]}
        }"#;
        let catalog = PcEngineAssetCatalog::from_manifests(native, abi, "x86_64").unwrap();
        assert!(catalog.has_verified_runtime());
        assert_eq!(catalog.entries[1].state, PcEngineAssetState::Ready);
        assert_eq!(catalog.entries[3].state, PcEngineAssetState::Ready);

        let stale = abi.replace("\"launchProofFreshForArtifact\": true", "\"launchProofFreshForArtifact\": false");
        let catalog = PcEngineAssetCatalog::from_manifests(native, &stale, "x86_64").unwrap();
        assert_eq!(catalog.entries[1].state, PcEngineAssetState::ProofRequired);
        assert!(catalog.has_verified_runtime());
    }
}
