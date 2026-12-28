//! Runtime registration for sources that are not compiled into the upstream
//! adapter list, such as the local multi-view website catalogue.
//!
//! A dynamic source must answer through its own real protocol adapter: a
//! catalogue entry that only names a website is a navigation link, not a search
//! result, and must not be matched against game names.

use crate::resource_search::context::SearchContext;
use crate::resource_search::types::{SourceKind, SourceProtocol, SourceSearchResult, SourceState};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock, RwLock};

pub type DynamicSearchFn =
    Arc<dyn Fn(&str, &SearchContext<'_>) -> SourceSearchResult + Send + Sync>;

/// Descriptor of a dynamically registered source. Field names match
/// [`crate::resource_search::types::SourceDescriptor`] so both serialise to the
/// same JSON object.
#[derive(Clone, Debug, Serialize)]
pub struct DynamicSourceDescriptor {
    pub id: String,
    pub upstream_id: String,
    pub name: String,
    pub color: String,
    pub tags: Vec<String>,
    pub magic: bool,
    pub kind: SourceKind,
    pub protocol: SourceProtocol,
    pub state: SourceState,
    pub state_reason: Option<String>,
    pub home: String,
    pub requires_config: bool,
}

pub struct DynamicSource {
    pub descriptor: DynamicSourceDescriptor,
    pub search: DynamicSearchFn,
}

fn registry() -> &'static RwLock<BTreeMap<String, Arc<DynamicSource>>> {
    static REGISTRY: OnceLock<RwLock<BTreeMap<String, Arc<DynamicSource>>>> = OnceLock::new();
    REGISTRY.get_or_init(|| RwLock::new(BTreeMap::new()))
}

/// Register a source. A duplicate id is rejected with the id of the source that
/// already owns it, so a caller never silently replaces another adapter.
pub fn register(source: DynamicSource) -> Result<(), String> {
    let id = source.descriptor.id.clone();
    if id.trim().is_empty() {
        return Err("动态源 id 不能为空".to_string());
    }
    if crate::resource_search::sources::find(&id).is_some() {
        return Err(format!("动态源 id 与内置适配器冲突：{id}"));
    }
    let mut guard = registry()
        .write()
        .expect("dynamic source registry poisoned");
    if guard.contains_key(&id) {
        return Err(format!("动态源 id 已注册：{id}"));
    }
    guard.insert(id, Arc::new(source));
    Ok(())
}

pub fn dynamic_sources() -> Vec<Arc<DynamicSource>> {
    let mut sources: Vec<_> = registry()
        .read()
        .expect("dynamic source registry poisoned")
        .values()
        .cloned()
        .collect();
    sources.extend(super::duolan::sources());
    sources
}

pub fn unregister(id: &str) -> bool {
    registry()
        .write()
        .expect("dynamic source registry poisoned")
        .remove(id)
        .is_some()
}

pub fn clear() {
    registry()
        .write()
        .expect("dynamic source registry poisoned")
        .clear();
}
