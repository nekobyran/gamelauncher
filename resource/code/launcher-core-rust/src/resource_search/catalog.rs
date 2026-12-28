//! Unified source catalogue: static upstream sources, dynamically registered
//! sources (the local multi-view catalogue) and local JSON indexes.
//!
//! Everything the search host exposes goes through [`SourceHandle`], so the UI
//! sees one list and one JSON contract no matter where a source came from, and a
//! site that is already covered by an upstream adapter is never searched twice.

use crate::resource_search::context::SearchContext;
use crate::resource_search::html::host_of;
use crate::resource_search::local_index::LocalIndex;
use crate::resource_search::sources::{dynamic_sources, remote_sources, DynamicSource};
use crate::resource_search::types::{
    SourceDescriptor, SourceKind, SourceProtocol, SourceSearchResult, SourceState,
};
use serde_json::Value;
use std::sync::Arc;
use std::sync::{OnceLock, RwLock};

/// Availability the host learned at runtime for one source.
///
/// Upstream disables a source when the site itself blocks server side search, but
/// that state can change: a site comes back, a session cookie unblocks it. The
/// override keeps `state` in the catalogue honest without a rebuild, and the
/// upstream state stays visible next to it.
#[derive(Clone, Debug)]
pub struct AvailabilityOverride {
    pub state: SourceState,
    pub reason: Option<String>,
}

fn overrides() -> &'static RwLock<std::collections::BTreeMap<String, AvailabilityOverride>> {
    static OVERRIDES: OnceLock<RwLock<std::collections::BTreeMap<String, AvailabilityOverride>>> =
        OnceLock::new();
    OVERRIDES.get_or_init(|| RwLock::new(std::collections::BTreeMap::new()))
}

/// Effective availability of one source id, when the host recorded one.
pub fn availability_override(source_id: &str) -> Option<AvailabilityOverride> {
    overrides()
        .read()
        .expect("availability overrides lock")
        .get(source_id)
        .cloned()
}

/// Record the availability of one source. Returns false for an unknown id.
pub fn set_availability(source_id: &str, state: SourceState, reason: Option<&str>) -> bool {
    let known = merged_catalog(Vec::new())
        .sources
        .iter()
        .any(|handle| handle.id() == source_id);
    if !known {
        return false;
    }
    overrides()
        .write()
        .expect("availability overrides lock")
        .insert(
            source_id.to_string(),
            AvailabilityOverride {
                state,
                reason: reason.map(str::to_string),
            },
        );
    true
}

/// Drop the recorded availability so the source falls back to its upstream state.
pub fn clear_availability(source_id: &str) -> bool {
    overrides()
        .write()
        .expect("availability overrides lock")
        .remove(source_id)
        .is_some()
}

/// One entry of the unified catalogue.
pub enum SourceHandle {
    /// Adapter for an upstream `SearchGal` module.
    Static(SourceDescriptor),
    /// Source registered at runtime from the local multi-view catalogue.
    Dynamic(Arc<DynamicSource>),
    /// Local JSON index on disk.
    Local(LocalIndex),
}

impl SourceHandle {
    pub fn id(&self) -> &str {
        match self {
            Self::Static(descriptor) => descriptor.id,
            Self::Dynamic(source) => &source.descriptor.id,
            Self::Local(index) => &index.id,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Static(descriptor) => descriptor.name,
            Self::Dynamic(source) => &source.descriptor.name,
            Self::Local(index) => &index.name,
        }
    }

    pub fn home(&self) -> &str {
        match self {
            Self::Static(descriptor) => descriptor.home,
            Self::Dynamic(source) => &source.descriptor.home,
            Self::Local(index) => &index.home,
        }
    }

    /// Upstream file name for built-in adapters, `local-index` for local
    /// indexes, and the registering module for dynamic sources.
    pub fn upstream_id(&self) -> &str {
        match self {
            Self::Static(descriptor) => descriptor.upstream_id,
            Self::Dynamic(source) => &source.descriptor.upstream_id,
            Self::Local(_) => "local-index",
        }
    }

    pub fn kind(&self) -> SourceKind {
        match self {
            Self::Static(descriptor) => descriptor.kind,
            Self::Dynamic(source) => source.descriptor.kind,
            Self::Local(_) => SourceKind::Local,
        }
    }

    pub fn protocol(&self) -> SourceProtocol {
        match self {
            Self::Static(descriptor) => descriptor.protocol,
            Self::Dynamic(source) => source.descriptor.protocol,
            Self::Local(_) => SourceProtocol::LocalJsonIndex,
        }
    }

    pub fn state(&self) -> SourceState {
        match self {
            Self::Static(descriptor) => availability_override(descriptor.id)
                .map(|recorded| recorded.state)
                .unwrap_or(descriptor.state),
            Self::Dynamic(source) => source.descriptor.state,
            Self::Local(_) => SourceState::Enabled,
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.state() == SourceState::Enabled
    }

    /// Opt-in sources are listed for the UI but stay out of the default sweep.
    pub fn explicit_only(&self) -> bool {
        match self {
            Self::Static(descriptor) => descriptor.explicit_only,
            Self::Dynamic(_) | Self::Local(_) => false,
        }
    }

    /// Identity used to detect the same site appearing twice. Adapters and
    /// dynamic sources for the same host collapse into one entry.
    pub fn dedup_key(&self) -> String {
        let home = self.home().trim();
        if let Some(host) = host_of(home) {
            return host;
        }
        self.id().to_string()
    }

    pub fn descriptor_json(&self) -> Value {
        match self {
            Self::Static(descriptor) => {
                let mut value =
                    serde_json::to_value(descriptor).expect("static descriptor serializes");
                if let Some(object) = value.as_object_mut() {
                    object.insert(
                        "upstream_state".to_string(),
                        serde_json::to_value(descriptor.state).expect("upstream state serializes"),
                    );
                    if let Some(recorded) = availability_override(descriptor.id) {
                        object.insert(
                            "state".to_string(),
                            serde_json::to_value(recorded.state).expect("state serializes"),
                        );
                        object.insert(
                            "state_reason".to_string(),
                            recorded.reason.map(Value::String).unwrap_or(Value::Null),
                        );
                    }
                }
                value
            }
            Self::Dynamic(source) => {
                serde_json::to_value(&source.descriptor).expect("dynamic descriptor serializes")
            }
            Self::Local(index) => index.descriptor_json(),
        }
    }

    pub fn search(&self, query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
        match self {
            Self::Static(descriptor) => {
                match crate::resource_search::sources::find(descriptor.id) {
                    Some(entry) => (entry.search)(query, context),
                    None => SourceSearchResult::failed(
                        *descriptor,
                        crate::resource_search::types::codes::UNKNOWN_SOURCE,
                        format!("静态源缺少适配器：{}", descriptor.id),
                        0,
                    ),
                }
            }
            Self::Dynamic(source) => (source.search)(query, context),
            Self::Local(index) => index.result_for(query, 0),
        }
    }

    pub(super) fn uses_directory_index(&self) -> bool {
        matches!(self, Self::Dynamic(_))
            && crate::resource_search::sources::duolan::uses_directory_index(self.id())
    }

    /// Result used when a source is deliberately not queried, such as an empty
    /// keyword or a build without a transport.
    pub fn skipped(
        &self,
        code: &'static str,
        message: &str,
        elapsed_ms: u64,
    ) -> SourceSearchResult {
        match self {
            Self::Static(descriptor) => {
                SourceSearchResult::skipped(*descriptor, code, message, elapsed_ms)
            }
            Self::Dynamic(_) | Self::Local(_) => SourceSearchResult {
                source_id: self.id().to_string(),
                name: self.name().to_string(),
                outcome: crate::resource_search::types::SourceOutcome::Skipped,
                count: 0,
                items: Vec::new(),
                error: Some(message.to_string()),
                error_code: Some(code),
                elapsed_ms,
            },
        }
    }
}

/// Result of merging the static and dynamic catalogues.
pub struct MergedCatalog {
    pub sources: Vec<SourceHandle>,
    /// Sources that were dropped because the same host is already covered.
    pub suppressed: Vec<(String, String)>,
}

/// Static adapters first, then dynamic sources, then local indexes. The first
/// entry for a host wins; later duplicates are reported instead of searched.
pub fn merged_catalog(local_indexes: Vec<LocalIndex>) -> MergedCatalog {
    let mut sources: Vec<SourceHandle> = remote_sources()
        .into_iter()
        .map(|entry| SourceHandle::Static(entry.descriptor))
        .collect();
    let mut seen: Vec<String> = sources.iter().map(SourceHandle::dedup_key).collect();
    let mut suppressed = Vec::new();

    for source in dynamic_sources() {
        let handle = SourceHandle::Dynamic(Arc::clone(&source));
        let key = handle.dedup_key();
        if let Some(canonical) = sources
            .iter()
            .find(|existing| existing.dedup_key() == key)
            .map(SourceHandle::id)
            .map(str::to_string)
        {
            suppressed.push((handle.id().to_string(), canonical));
            continue;
        }
        if seen.iter().any(|existing| existing == &key) {
            suppressed.push((handle.id().to_string(), key.clone()));
            continue;
        }
        seen.push(key);
        sources.push(handle);
    }

    for index in local_indexes {
        let handle = SourceHandle::Local(index);
        if seen.iter().any(|existing| existing == &handle.dedup_key()) {
            continue;
        }
        seen.push(handle.dedup_key());
        sources.push(handle);
    }

    MergedCatalog {
        sources,
        suppressed,
    }
}
