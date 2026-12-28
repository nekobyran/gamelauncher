//! Local multi-view JSON resource indexes.
//!
//! A local index is a JSON file that lists resources the user already knows
//! about, optionally split into several views (for example one view per
//! collection, mirror or site). Views may inline their items or point at a
//! sibling JSON file, so the same resource can be described once and referenced
//! from several views.
//!
//! ```json
//! {
//!   "schema": "gamelaucher.local-resource-index/v0.1",
//!   "id": "local.example",
//!   "name": "本地索引",
//!   "home": "https://example.invalid/",
//!   "views": [
//!     { "name": "主库", "items": [ { "name": "ATRI", "url": "https://example.invalid/atri" } ] },
//!     { "name": "备份", "path": "backup.json" }
//!   ]
//! }
//! ```

use crate::resource_search::html::is_http_url;
use crate::resource_search::sources::common::{SourceError, SourceOutcome};
use crate::resource_search::types::{codes, SearchItem, SourceSearchResult, LOCAL_INDEX_SCHEMA};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawIndex {
    #[serde(default)]
    schema: Option<String>,
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    home: Option<String>,
    #[serde(default)]
    views: Vec<RawView>,
    #[serde(default)]
    items: Vec<RawItem>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawView {
    name: String,
    #[serde(default)]
    items: Vec<RawItem>,
    #[serde(default)]
    path: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawItem {
    name: String,
    url: String,
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct LocalIndexView {
    pub name: String,
    pub items: Vec<SearchItem>,
}

#[derive(Clone, Debug)]
pub struct LocalIndex {
    pub id: String,
    pub name: String,
    pub home: String,
    pub views: Vec<LocalIndexView>,
    pub path: PathBuf,
}

impl LocalIndex {
    pub fn item_count(&self) -> usize {
        self.views.iter().map(|view| view.items.len()).sum()
    }

    /// Search every view and merge hits that share a URL.
    ///
    /// The merged item carries the view names as tags so the UI can show where
    /// a resource came from.
    pub fn search(&self, query: &str) -> Vec<SearchItem> {
        let needle = query.trim().to_lowercase();
        let mut merged: BTreeMap<String, SearchItem> = BTreeMap::new();
        for view in &self.views {
            for item in &view.items {
                let haystack = item.name.to_lowercase();
                let matches = needle.is_empty()
                    || haystack.contains(&needle)
                    || item
                        .tags
                        .iter()
                        .any(|tag| tag.to_lowercase().contains(&needle));
                if !matches {
                    continue;
                }
                match merged.get_mut(&item.url) {
                    Some(existing) => {
                        if !existing.tags.iter().any(|tag| tag == &view.name) {
                            existing.tags.push(view.name.clone());
                        }
                        for tag in &item.tags {
                            if !existing.tags.iter().any(|existing_tag| existing_tag == tag) {
                                existing.tags.push(tag.clone());
                            }
                        }
                    }
                    None => {
                        let mut tags = vec![view.name.clone()];
                        for tag in &item.tags {
                            if !tags.iter().any(|existing| existing == tag) {
                                tags.push(tag.clone());
                            }
                        }
                        merged.insert(
                            item.url.clone(),
                            SearchItem::with_tags(item.name.clone(), item.url.clone(), tags),
                        );
                    }
                }
            }
        }
        merged.into_values().collect()
    }

    pub fn result_for(&self, query: &str, elapsed_ms: u64) -> SourceSearchResult {
        let items = self.search(query);
        SourceSearchResult {
            source_id: self.id.clone(),
            name: self.name.clone(),
            outcome: if items.is_empty() {
                crate::resource_search::types::SourceOutcome::Empty
            } else {
                crate::resource_search::types::SourceOutcome::Ok
            },
            count: items.len(),
            items,
            error: None,
            error_code: None,
            elapsed_ms,
        }
    }

    /// Public descriptor for the `resourceSearch.sources` listing.
    pub fn descriptor_json(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id,
            "upstream_id": "local-index",
            "name": self.name,
            "color": "lime",
            "tags": ["Local"],
            "magic": false,
            "kind": "local",
            "protocol": "local-json-index",
            "state": "enabled",
            "state_reason": serde_json::Value::Null,
            "home": self.home,
            "requires_config": false,
            "item_count": self.item_count(),
            "views": self.views.iter().map(|view| view.name.clone()).collect::<Vec<_>>(),
            "path": self.path.to_string_lossy(),
        })
    }
}

fn read_items(path: &Path) -> SourceOutcome<Vec<RawItem>> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        SourceError::new(
            codes::LOCAL_INDEX,
            format!("读取本地索引失败 {}：{error}", path.display()),
        )
    })?;
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Shape {
        List(Vec<RawItem>),
        Wrapped { items: Vec<RawItem> },
    }
    let shape: Shape = serde_json::from_str(&text).map_err(|error| {
        SourceError::new(
            codes::LOCAL_INDEX,
            format!("解析本地索引视图失败 {}：{error}", path.display()),
        )
    })?;
    Ok(match shape {
        Shape::List(items) => items,
        Shape::Wrapped { items } => items,
    })
}

pub fn load_local_index(path: &Path) -> SourceOutcome<LocalIndex> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        SourceError::new(
            codes::LOCAL_INDEX,
            format!("读取本地索引失败 {}：{error}", path.display()),
        )
    })?;
    let raw: RawIndex = serde_json::from_str(&text).map_err(|error| {
        SourceError::new(
            codes::LOCAL_INDEX,
            format!("解析本地索引失败 {}：{error}", path.display()),
        )
    })?;
    if let Some(schema) = &raw.schema {
        if schema != LOCAL_INDEX_SCHEMA {
            return Err(SourceError::new(
                codes::LOCAL_INDEX,
                format!("本地索引 schema 不支持：{schema}，期望 {LOCAL_INDEX_SCHEMA}"),
            ));
        }
    }

    let directory = path.parent().unwrap_or_else(|| Path::new("."));
    let mut views = Vec::new();
    if !raw.items.is_empty() {
        views.push(LocalIndexView {
            name: raw.name.clone().unwrap_or_else(|| raw.id.clone()),
            items: convert(raw.items),
        });
    }
    for view in raw.views {
        let items = match &view.path {
            Some(relative) => read_items(&directory.join(relative))?,
            None => view.items,
        };
        views.push(LocalIndexView {
            name: view.name,
            items: convert(items),
        });
    }

    Ok(LocalIndex {
        id: format!("local.{}", raw.id),
        name: raw.name.unwrap_or_else(|| raw.id.clone()),
        home: raw.home.unwrap_or_default(),
        views,
        path: path.to_path_buf(),
    })
}

fn convert(items: Vec<RawItem>) -> Vec<SearchItem> {
    items
        .into_iter()
        .filter(|item| !item.name.trim().is_empty() && is_http_url(&item.url))
        .map(|item| SearchItem::with_tags(item.name.trim(), item.url, item.tags))
        .collect()
}

/// Every `*.json` index directly inside the given directories.
pub fn discover_local_indexes(directories: &[PathBuf]) -> Vec<LocalIndex> {
    let mut discovered = Vec::new();
    for directory in directories {
        let Ok(entries) = std::fs::read_dir(directory) else {
            continue;
        };
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file()
                    && path
                        .extension()
                        .map(|extension| extension.eq_ignore_ascii_case("json"))
                        .unwrap_or(false)
            })
            .collect();
        files.sort();
        for file in files {
            if let Ok(index) = load_local_index(&file) {
                discovered.push(index);
            }
        }
    }
    discovered
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, contents: &str) {
        std::fs::write(path, contents).expect("write fixture");
    }

    #[test]
    fn merges_multi_view_hits_by_url() {
        let directory = std::env::temp_dir().join("gamelaucher-local-index-test");
        std::fs::create_dir_all(&directory).expect("temp dir");
        let index_path = directory.join("index.json");
        write(
            &index_path,
            r#"{
                "schema": "gamelaucher.local-resource-index/v0.1",
                "id": "example",
                "name": "本地索引",
                "views": [
                    { "name": "主库", "items": [ { "name": "ATRI", "url": "https://a.invalid/atri" } ] },
                    { "name": "备份", "path": "backup.json" }
                ]
            }"#,
        );
        write(
            &directory.join("backup.json"),
            r#"[ { "name": "ATRI -My Dear Moments-", "url": "https://a.invalid/atri" },
                 { "name": "Summer Pockets", "url": "https://a.invalid/sp" } ]"#,
        );

        let index = load_local_index(&index_path).expect("load index");
        assert_eq!(index.views.len(), 2);
        assert_eq!(index.item_count(), 3);

        let hits = index.search("atri");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].tags, vec!["主库".to_string(), "备份".to_string()]);
        assert_eq!(index.search("summer").len(), 1);
    }
}
