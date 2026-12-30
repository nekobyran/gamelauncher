//! Typed, asynchronous access to the shared Rust resource dispatch.
//!
//! The Flutter service of the same name owns the merge policy. This module
//! carries that policy without changing the host protocol: one request returns
//! a typed value, and every provider page is merged using only a real identity.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
};

use gamelaucher_core::browser_state::MAX_PAGE_LIMIT;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

type Dispatch = dyn Fn(&str) -> String + Send + Sync;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogFailure {
    pub code: String,
    pub message: String,
}

impl CatalogFailure {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogLink {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceSourceReference {
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub id: String,
    #[serde(default, rename = "sourceUrl")]
    pub source_url: String,
    #[serde(default)]
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogRecord {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub cover_url: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub released: Option<String>,
    #[serde(default)]
    pub developer: Option<String>,
    #[serde(default)]
    pub rating: Option<String>,
    #[serde(default)]
    pub tag_ids: BTreeMap<String, String>,
    #[serde(default)]
    pub links: Vec<CatalogLink>,
    #[serde(default)]
    pub source_references: Vec<ResourceSourceReference>,
}

impl CatalogRecord {
    pub fn names(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.title.as_str()).chain(self.aliases.iter().map(String::as_str))
    }

    pub fn references(&self) -> Vec<ResourceSourceReference> {
        if !self.source_references.is_empty() {
            return self.source_references.clone();
        }
        vec![ResourceSourceReference {
            provider: self.provider.clone(),
            id: self.id.clone(),
            source_url: self.source_url.clone(),
            title: self.title.clone(),
        }]
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceProvider {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub home: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogPage {
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub page: u32,
    #[serde(default)]
    pub limit: u32,
    #[serde(default)]
    pub has_more: bool,
    #[serde(default)]
    pub next_cursor: Option<String>,
    #[serde(default)]
    pub items: Vec<CatalogRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceCatalogSourcePage {
    pub provider: ResourceProvider,
    pub page: u32,
    pub has_more: bool,
    pub item_count: usize,
    pub failure: Option<CatalogFailure>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceCatalogAggregate {
    pub records: Vec<CatalogRecord>,
    pub sources: Vec<ResourceCatalogSourcePage>,
}

impl ResourceCatalogAggregate {
    pub fn all_failed(&self) -> bool {
        !self.sources.is_empty() && self.sources.iter().all(|source| source.failure.is_some())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceGuide {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub work_id: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub language: String,
    #[serde(default, rename = "endingCount")]
    pub ending_count: u64,
    #[serde(default, rename = "saveCount")]
    pub save_count: u64,
    #[serde(default)]
    pub routes: Vec<ResourceGuideRoute>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceGuidePage {
    #[serde(default)]
    pub items: Vec<ResourceGuide>,
    #[serde(default)]
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceGuideRoute {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub segments: Vec<ResourceGuideSegment>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceGuideSegment {
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub condition: String,
    #[serde(default)]
    pub steps: Vec<ResourceGuideStep>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceGuideStep {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub remark: Option<String>,
    #[serde(default)]
    pub alternatives: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceCharacter {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub image_url: String,
    #[serde(default)]
    pub role: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceSourceDescriptor {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub state: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceSourceCatalog {
    #[serde(default)]
    pub sources: Vec<ResourceSourceDescriptor>,
}

impl ResourceSourceCatalog {
    pub fn find(&self, source_id: &str) -> Option<&ResourceSourceDescriptor> {
        self.sources.iter().find(|source| source.id == source_id)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceSearchItem {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub is_directory: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceSearchSourceResult {
    #[serde(default)]
    pub source_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub outcome: String,
    #[serde(default)]
    pub count: u64,
    #[serde(default)]
    pub items: Vec<ResourceSearchItem>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub error_code: Option<String>,
    #[serde(default)]
    pub elapsed_ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceSearchJob {
    #[serde(default)]
    pub job_id: u64,
    #[serde(default)]
    pub queries: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceSearchSnapshot {
    #[serde(default)]
    pub job_id: u64,
    #[serde(default)]
    pub queries: Vec<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub total: u64,
    #[serde(default)]
    pub completed: u64,
    #[serde(default)]
    pub results: Vec<ResourceSearchSourceResult>,
    #[serde(default)]
    pub source_revisions: HashMap<String, u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserNavigationResolution {
    #[serde(default)]
    pub route: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub launchable_url: Option<String>,
    #[serde(default)]
    pub fallback_url: Option<String>,
    #[serde(default)]
    pub display_host: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct BrowserLinkRow {
    pub id: String,
    pub url: String,
    pub title: String,
    pub host: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserDownloadRow {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub committed_bytes: u64,
    #[serde(default)]
    pub total_bytes: u64,
    #[serde(default)]
    pub bytes_per_second: f64,
    #[serde(default)]
    pub attempt: u32,
    #[serde(default)]
    pub eta_seconds: Option<f64>,
    #[serde(default)]
    pub error_code: Option<String>,
    #[serde(default)]
    pub error_message: Option<String>,
    #[serde(default)]
    pub target_path: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub archive_format: Option<String>,
    #[serde(default)]
    pub import_title: Option<String>,
}

pub struct Pending<T> {
    receiver: Receiver<Result<T, CatalogFailure>>,
}

impl<T> Pending<T> {
    pub fn try_take(&mut self) -> Option<Result<T, CatalogFailure>> {
        match self.receiver.try_recv() {
            Ok(value) => Some(value),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(CatalogFailure::new(
                "worker_disconnected",
                "资源请求线程意外结束",
            ))),
        }
    }
}

#[derive(Clone)]
pub struct CatalogService {
    dispatch: Arc<Dispatch>,
    storage_root: Option<String>,
}

impl Default for CatalogService {
    fn default() -> Self {
        Self::new()
    }
}

impl CatalogService {
    pub fn new() -> Self {
        let storage_root = crate::resource_settings::default_storage_root()
            .to_string_lossy()
            .into_owned();
        Self {
            dispatch: Arc::new(gamelaucher_core::resources_dispatch::dispatch_json),
            storage_root: Some(storage_root),
        }
    }

    pub fn from_fn(dispatch: impl Fn(&str) -> String + Send + Sync + 'static) -> Self {
        Self {
            dispatch: Arc::new(dispatch),
            storage_root: None,
        }
    }

    fn spawn<T, F>(&self, method: &'static str, arguments: Value, parse: F) -> Pending<T>
    where
        T: Send + 'static,
        F: FnOnce(Value) -> Result<T, CatalogFailure> + Send + 'static,
    {
        let (sender, receiver) = mpsc::channel();
        let dispatch = Arc::clone(&self.dispatch);
        let storage_root = self.storage_root.clone();
        let worker_sender = sender.clone();
        let started = thread::Builder::new()
            .name(format!("gamelauncher-{method}"))
            .spawn(move || {
                let result = perform(
                    dispatch.as_ref(),
                    method,
                    arguments,
                    storage_root.as_deref(),
                )
                .and_then(parse);
                let _ = worker_sender.send(result);
            });
        if let Err(error) = started {
            let _ = sender.send(Err(CatalogFailure::new(
                "worker_start_failed",
                format!("无法启动资源请求：{error}"),
            )));
        }
        Pending { receiver }
    }

    pub fn providers(&self) -> Pending<Vec<ResourceProvider>> {
        self.spawn("catalog.providers", json!({}), parse_providers)
    }

    pub fn search_sources(&self) -> Pending<Value> {
        self.spawn("search.sources", json!({}), Ok)
    }

    pub fn list(
        &self,
        provider: &str,
        query: &str,
        page: u32,
        tag_id: Option<&str>,
    ) -> Pending<CatalogPage> {
        let mut arguments = json!({
            "provider": provider,
            "query": query,
            "page": page,
            "originalCovers": cfg!(all(target_os = "android", feature = "flutter-skia")),
        });
        if let Some(tag_id) = tag_id {
            arguments["tagId"] = json!(tag_id);
        }
        self.spawn("catalog.list", arguments, parse_page)
    }

    pub fn list_merged(
        &self,
        providers: Vec<ResourceProvider>,
        query: String,
        pages: HashMap<String, u32>,
        tag_id: Option<String>,
    ) -> Pending<ResourceCatalogAggregate> {
        let dispatch = Arc::clone(&self.dispatch);
        let storage_root = self.storage_root.clone();
        let (sender, receiver) = mpsc::channel();
        let worker_sender = sender.clone();
        let started = thread::Builder::new()
            .name("gamelauncher-catalog-merged".into())
            .spawn(move || {
                let answers = thread::scope(|scope| {
                    let handles: Vec<_> = providers
                        .iter()
                        .map(|provider| {
                            let dispatch = Arc::clone(&dispatch);
                            let storage_root = storage_root.clone();
                            let provider = provider.clone();
                            let query = query.clone();
                            let tag_id = tag_id.clone();
                            let page = pages.get(&provider.id).copied().unwrap_or(1);
                            scope.spawn(move || {
                                let mut arguments = json!({
                                    "provider": provider.id,
                                    "query": query,
                                    "page": page,
                                    "originalCovers": cfg!(all(target_os = "android", feature = "flutter-skia")),
                                });
                                if let Some(tag_id) = tag_id {
                                    arguments["tagId"] = json!(tag_id);
                                }
                                let answer = perform(
                                    dispatch.as_ref(),
                                    "catalog.list",
                                    arguments,
                                    storage_root.as_deref(),
                                )
                                .and_then(parse_page);
                                (provider, page, answer)
                            })
                        })
                        .collect();
                    handles
                        .into_iter()
                        .map(|handle| {
                            handle.join().unwrap_or_else(|_| {
                                unreachable!("catalogue provider worker panicked")
                            })
                        })
                        .collect::<Vec<_>>()
                });
                let mut records = Vec::new();
                let mut sources = Vec::new();
                for (provider, page, answer) in answers {
                    let (items, has_more, item_count, failure) = match answer {
                        Ok(page) => {
                            let count = page.items.len();
                            (page.items, page.has_more, count, None)
                        }
                        Err(failure) => (Vec::new(), false, 0, Some(failure)),
                    };
                    records.extend(items);
                    sources.push(ResourceCatalogSourcePage {
                        provider,
                        page,
                        has_more,
                        item_count,
                        failure,
                    });
                }
                let _ = worker_sender.send(Ok(ResourceCatalogAggregate {
                    records: merge_records(&[], records),
                    sources,
                }));
            });
        if let Err(error) = started {
            let _ = sender.send(Err(CatalogFailure::new(
                "worker_start_failed",
                format!("无法启动资源聚合请求：{error}"),
            )));
        }
        Pending { receiver }
    }

    pub fn guides(
        &self,
        work_id: &str,
        limit: Option<u32>,
        cursor: Option<&str>,
    ) -> Pending<ResourceGuidePage> {
        let mut arguments = json!({ "workId": work_id });
        if let Some(limit) = limit {
            arguments["limit"] = json!(limit);
        }
        if let Some(cursor) = cursor {
            arguments["cursor"] = json!(cursor);
        }
        self.spawn("catalog.guides", arguments, |value| {
            serde_json::from_value(value).map_err(decode_failure)
        })
    }

    pub fn guide(&self, id: &str) -> Pending<ResourceGuide> {
        self.spawn("catalog.guide", json!({ "id": id }), |value| {
            serde_json::from_value(value).map_err(decode_failure)
        })
    }

    pub fn guide_works(&self, cursor: Option<&str>) -> Pending<CatalogPage> {
        let mut arguments = json!({});
        if let Some(cursor) = cursor {
            arguments["cursor"] = json!(cursor);
        }
        self.spawn("catalog.guideWorks", arguments, parse_page)
    }

    pub fn detail(&self, provider: &str, id: &str) -> Pending<CatalogRecord> {
        self.spawn(
            "catalog.detail",
            json!({ "provider": provider, "id": id }),
            |value| serde_json::from_value(value).map_err(decode_failure),
        )
    }

    pub fn characters(&self, work_id: &str) -> Pending<Vec<ResourceCharacter>> {
        self.spawn(
            "catalog.characters",
            json!({ "workId": work_id }),
            |value| {
                #[derive(Deserialize)]
                struct Envelope {
                    #[serde(default)]
                    items: Vec<ResourceCharacter>,
                }
                serde_json::from_value::<Envelope>(value)
                    .map(|envelope| envelope.items)
                    .map_err(decode_failure)
            },
        )
    }

    pub fn start_search(
        &self,
        query: &str,
        aliases: &[String],
        aggregate_title: Option<&str>,
        max_parallel: Option<usize>,
    ) -> Pending<ResourceSearchJob> {
        let mut arguments = json!({ "query": query });
        if !aliases.is_empty() {
            arguments["aliases"] = json!(aliases);
        }
        if let Some(title) = aggregate_title.filter(|title| !title.trim().is_empty()) {
            arguments["aggregateTitle"] = json!(title.trim());
        }
        if let Some(max_parallel) = max_parallel {
            arguments["maxParallel"] = json!(max_parallel);
        }
        self.spawn("search.start", arguments, |value| {
            serde_json::from_value(value).map_err(decode_failure)
        })
    }

    pub fn poll_search(&self, job_id: u64) -> Pending<ResourceSearchSnapshot> {
        self.spawn("search.poll", json!({ "jobId": job_id }), |value| {
            serde_json::from_value(value).map_err(decode_failure)
        })
    }

    pub fn cancel_search(&self, job_id: u64) -> Pending<Value> {
        self.spawn("search.cancel", json!({ "jobId": job_id }), Ok)
    }

    pub fn release_search(&self, job_id: u64) -> Pending<Value> {
        self.spawn("search.release", json!({ "jobId": job_id }), Ok)
    }

    pub fn download_resource(
        &self,
        source_id: &str,
        url: &str,
        import_title: Option<&str>,
    ) -> Pending<String> {
        let mut arguments = json!({ "sourceId": source_id, "url": url });
        if let Some(title) = import_title {
            arguments["importTitle"] = json!(title);
        }
        self.spawn("search.download", arguments, |value| {
            value
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| {
                    CatalogFailure::new("unexpected_payload", "下载队列响应缺少任务编号")
                })
        })
    }

    pub fn resolve_browser_input(&self, input: &str) -> Pending<BrowserNavigationResolution> {
        self.spawn(
            "browser.navigation.resolve",
            json!({ "operation": "resolveInput", "input": input }),
            |value| serde_json::from_value(value).map_err(decode_failure),
        )
    }

    pub fn browser_history_upsert(
        &self,
        url: &str,
        title: &str,
        visited_at_ms: i64,
    ) -> Pending<Value> {
        self.spawn(
            "browser.history.upsert",
            json!({ "url": url, "title": title, "visitedAtMs": visited_at_ms }),
            Ok,
        )
    }

    pub fn browser_bookmark_upsert(&self, url: &str, title: &str) -> Pending<Value> {
        self.spawn(
            "browser.bookmark.upsert",
            json!({ "url": url, "title": title }),
            Ok,
        )
    }

    fn browser_links<T: Send + 'static>(
        &self,
        method: &'static str,
        mut arguments: Value,
        finish: impl FnOnce(Vec<BrowserLinkRow>) -> Result<T, CatalogFailure> + Send + 'static,
    ) -> Pending<T> {
        #[derive(Deserialize)]
        struct Page {
            total: usize,
            entries: Vec<BrowserLinkRow>,
        }

        let service = self.clone();
        arguments["limit"] = json!(MAX_PAGE_LIMIT);
        self.spawn(method, arguments.clone(), move |mut value| {
            let mut rows = Vec::new();
            loop {
                let page: Page = serde_json::from_value(value).map_err(decode_failure)?;
                if page.entries.is_empty() {
                    break;
                }
                rows.extend(page.entries);
                if rows.len() >= page.total {
                    break;
                }
                arguments["offset"] = json!(rows.len());
                value = perform(
                    service.dispatch.as_ref(),
                    method,
                    arguments.clone(),
                    service.storage_root.as_deref(),
                )?;
            }
            finish(rows)
        })
    }

    pub fn browser_history_list(&self) -> Pending<Vec<BrowserLinkRow>> {
        self.browser_links("browser.history.list", json!({}), Ok)
    }

    pub fn browser_bookmark_list(&self) -> Pending<Vec<BrowserLinkRow>> {
        self.browser_links("browser.bookmark.list", json!({}), Ok)
    }

    pub fn browser_history_clear(&self) -> Pending<Value> {
        self.spawn("browser.history.clear", json!({}), Ok)
    }

    pub fn browser_session_clear(&self) -> Pending<Value> {
        self.spawn("browser.session.clear", json!({}), Ok)
    }

    pub fn browser_bookmark_remove(&self, id: &str) -> Pending<Value> {
        self.spawn("browser.bookmark.remove", json!({ "ids": [id] }), Ok)
    }

    pub fn browser_bookmark_remove_by_url(&self, url: &str) -> Pending<Value> {
        let service = self.clone();
        let url = url.to_owned();
        self.browser_links("browser.bookmark.list", json!({ "query": url }), move |rows| {
            let Some(row) = rows.into_iter().find(|row| row.url == url) else {
                return Ok(json!({ "removed": 0 }));
            };
            perform(
                service.dispatch.as_ref(),
                "browser.bookmark.remove",
                json!({ "ids": [row.id] }),
                service.storage_root.as_deref(),
            )
        })
    }

    pub fn browser_downloads(&self) -> Pending<Vec<BrowserDownloadRow>> {
        self.spawn("browser.download.list", json!({}), |value| {
            let tasks = value
                .get("tasks")
                .cloned()
                .unwrap_or_else(|| Value::Array(Vec::new()));
            serde_json::from_value(tasks).map_err(decode_failure)
        })
    }

    pub fn browser_download_action(
        &self,
        action: &'static str,
        id: &str,
    ) -> Pending<BrowserDownloadRow> {
        let method = match action {
            "pause" => "browser.download.pause",
            "resume" => "browser.download.resume",
            "retry" => "browser.download.retry",
            "cancel" => "browser.download.cancel",
            _ => "browser.download.status",
        };
        self.spawn(method, json!({ "id": id }), |value| {
            serde_json::from_value(value).map_err(decode_failure)
        })
    }

    pub fn browser_download_forget(&self, id: &str) -> Pending<Value> {
        self.spawn("browser.download.forget", json!({ "ids": [id] }), Ok)
    }
}

fn perform(
    dispatch: &Dispatch,
    method: &str,
    arguments: Value,
    storage_root: Option<&str>,
) -> Result<Value, CatalogFailure> {
    let request = json!({
        "method": method,
        "arguments": arguments,
        "storageRoot": storage_root,
    })
    .to_string();
    let raw = dispatch(&request);
    let response: Value = serde_json::from_str(&raw).map_err(|error| {
        CatalogFailure::new(
            "invalid_response",
            format!("资源核心返回了无法解析的响应：{error}"),
        )
    })?;
    if response.get("ok").and_then(Value::as_bool) != Some(true) {
        let error = response.get("error");
        let code = error
            .and_then(|value| value.get("code"))
            .and_then(Value::as_str)
            .unwrap_or("request_failed");
        let message = error
            .and_then(|value| value.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("资源请求失败");
        return Err(CatalogFailure::new(code, message));
    }
    response
        .get("result")
        .cloned()
        .ok_or_else(|| CatalogFailure::new("invalid_response", "资源核心响应缺少结果"))
}

fn decode_failure(error: serde_json::Error) -> CatalogFailure {
    CatalogFailure::new(
        "unexpected_payload",
        format!("资源核心返回的数据格式不符：{error}"),
    )
}

fn parse_providers(value: Value) -> Result<Vec<ResourceProvider>, CatalogFailure> {
    #[derive(Deserialize)]
    struct Envelope {
        #[serde(default)]
        providers: Vec<ResourceProvider>,
    }
    serde_json::from_value::<Envelope>(value)
        .map(|envelope| envelope.providers)
        .map_err(decode_failure)
}

fn parse_page(value: Value) -> Result<CatalogPage, CatalogFailure> {
    serde_json::from_value(value).map_err(decode_failure)
}

fn normalize_name(value: &str) -> String {
    value
        .trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn unique_names<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for name in names {
        let trimmed = name.trim();
        if trimmed.is_empty() || !seen.insert(normalize_name(trimmed)) {
            continue;
        }
        result.push(trimmed.to_string());
    }
    result
}

fn unique_references(
    references: impl IntoIterator<Item = ResourceSourceReference>,
) -> Vec<ResourceSourceReference> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for reference in references {
        if reference.provider.is_empty()
            || reference.id.is_empty()
            || !seen.insert(format!("{}:{}", reference.provider, reference.id))
        {
            continue;
        }
        result.push(reference);
    }
    result
}

fn is_vndb_id(value: &str) -> bool {
    let mut chars = value.chars();
    matches!(chars.next(), Some('v' | 'V'))
        && chars.next().is_some_and(|ch| ch.is_ascii_digit())
        && chars.all(|ch| ch.is_ascii_digit())
}

fn is_dlsite_id(value: &str) -> bool {
    value.len() >= 7
        && value.as_bytes()[..2].eq_ignore_ascii_case(b"rj")
        && value.as_bytes()[2..].iter().all(u8::is_ascii_digit)
}

fn add_external_keys(keys: &mut HashSet<String>, provider: &str, id: &str) {
    let trimmed = id.trim();
    if provider == "vndb" && is_vndb_id(trimmed) {
        keys.insert(format!("ext:vndb:{}", trimmed.to_lowercase()));
    } else if provider == "dlsite" && is_dlsite_id(trimmed) {
        keys.insert(format!("ext:dlsite:{}", trimmed.to_lowercase()));
    }
}

fn ascii_digits(bytes: &[u8], start: usize) -> String {
    bytes[start.min(bytes.len())..]
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .map(|byte| char::from(*byte))
        .collect()
}

fn add_url_keys(keys: &mut HashSet<String>, url: &str) {
    if url.is_empty() {
        return;
    }
    let lower = url.to_lowercase();
    let bytes = lower.as_bytes();
    if url.contains("vndb.org") {
        let marker = b"vndb.org/v";
        if let Some(at) = lower.find(std::str::from_utf8(marker).expect("ASCII marker")) {
            let digits = ascii_digits(bytes, at + marker.len());
            if !digits.is_empty() {
                keys.insert(format!("ext:vndb:v{digits}"));
            }
        }
    }
    if url.contains("dlsite.com") {
        let mut from = 0;
        while let Some(relative) = lower[from..].find("rj") {
            let at = from + relative;
            let digits = ascii_digits(bytes, at + 2);
            if digits.len() >= 5 {
                keys.insert(format!("ext:dlsite:rj{digits}"));
                break;
            }
            from = at + 2;
        }
    }
}

fn reference_identity(record: &CatalogRecord) -> Vec<ResourceSourceReference> {
    record.references()
}

fn external_keys(record: &CatalogRecord) -> HashSet<String> {
    let mut keys = HashSet::new();
    for reference in reference_identity(record) {
        add_external_keys(&mut keys, &reference.provider, &reference.id);
        add_url_keys(&mut keys, &reference.source_url);
    }
    add_external_keys(&mut keys, &record.provider, &record.id);
    add_url_keys(&mut keys, &record.source_url);
    for link in &record.links {
        add_url_keys(&mut keys, &link.url);
    }
    keys
}

fn identity_keys(
    record: &CatalogRecord,
    references: &[ResourceSourceReference],
) -> HashSet<String> {
    let mut keys = external_keys(record);
    for reference in references {
        keys.insert(format!(
            "id:{}:{}",
            reference.provider,
            reference.id.to_lowercase()
        ));
    }
    keys
}

fn with_references(
    record: CatalogRecord,
    references: Vec<ResourceSourceReference>,
) -> CatalogRecord {
    CatalogRecord {
        source_references: references,
        ..record
    }
}

fn fold(
    base: CatalogRecord,
    incoming: CatalogRecord,
    incoming_references: Vec<ResourceSourceReference>,
) -> CatalogRecord {
    let base_references = base.references();
    let names = unique_names(base.names().chain(incoming.names()));
    let tags = unique_names(
        base.tags
            .iter()
            .chain(incoming.tags.iter())
            .map(String::as_str),
    );
    let mut links: Vec<CatalogLink> = Vec::new();
    for link in base.links.into_iter().chain(incoming.links.clone()) {
        if link.url.is_empty() || links.iter().any(|entry| entry.url == link.url) {
            continue;
        }
        links.push(link);
    }
    let localized = (incoming.provider == "nextmoe")
        .then(|| incoming.description.clone())
        .flatten();
    let mut tag_ids = base.tag_ids;
    tag_ids.extend(incoming.tag_ids);
    let references = unique_references(base_references.into_iter().chain(incoming_references));
    CatalogRecord {
        id: base.id,
        provider: base.provider,
        title: base.title.clone(),
        aliases: names
            .into_iter()
            .filter(|name| name != &base.title)
            .collect(),
        cover_url: if base.cover_url.is_empty() {
            incoming.cover_url.clone()
        } else {
            base.cover_url
        },
        source_url: base.source_url,
        description: localized.or(base.description).or(incoming.description),
        released: base.released.or(incoming.released),
        developer: base.developer.or(incoming.developer),
        rating: base.rating.or(incoming.rating),
        tags,
        tag_ids,
        links,
        source_references: references,
    }
}

fn find_by_name(current: &[CatalogRecord], incoming: &CatalogRecord) -> Option<usize> {
    let names: HashSet<String> = incoming.names().map(normalize_name).collect();
    let incoming_external = external_keys(incoming);
    for (index, existing) in current.iter().enumerate() {
        if existing
            .references()
            .iter()
            .any(|reference| reference.provider == incoming.provider)
        {
            continue;
        }
        let existing_external = external_keys(existing);
        if !incoming_external.is_empty()
            && !existing_external.is_empty()
            && incoming_external.is_disjoint(&existing_external)
        {
            continue;
        }
        if existing
            .names()
            .any(|name| names.contains(&normalize_name(name)))
        {
            return Some(index);
        }
    }
    None
}

pub fn merge_records(
    current: &[CatalogRecord],
    incoming: impl IntoIterator<Item = CatalogRecord>,
) -> Vec<CatalogRecord> {
    let mut result = current.to_vec();
    for record in incoming {
        let references = unique_references(record.references());
        let keys = identity_keys(&record, &references);
        let matches: Vec<usize> = result
            .iter()
            .enumerate()
            .filter(|(_, existing)| {
                let existing_references = existing.references();
                !identity_keys(existing, &existing_references).is_disjoint(&keys)
            })
            .map(|(index, _)| index)
            .collect();
        let Some(index) = matches
            .first()
            .copied()
            .or_else(|| find_by_name(&result, &record))
        else {
            result.push(with_references(record, references));
            continue;
        };
        let mut folded = result[index].clone();
        for matched in matches.iter().skip(1) {
            let existing_references = result[*matched].references();
            folded = fold(folded, result[*matched].clone(), existing_references);
        }
        for matched in matches.iter().skip(1).rev() {
            result.remove(*matched);
        }
        result[index] = fold(folded, record, references);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn bookmark_removal_ignores_fuzzy_matches_and_checks_later_pages() {
        for exact in [false, true] {
            let service = CatalogService::from_fn(move |request| {
                let request: Value = serde_json::from_str(request).unwrap();
                let args = &request["arguments"];
                let result = match request["method"].as_str().unwrap() {
                    "browser.bookmark.list" => {
                        let target = "https://example.org/item";
                        assert_eq!(args["query"], target);
                        let (id, url) = if args["offset"].is_null() {
                            ("other", "https://example.org/item2")
                        } else {
                            assert_eq!(args["offset"], 1);
                            ("exact", target)
                        };
                        json!({
                            "total": if exact { 2 } else { 1 },
                            "entries": [{"id": id, "url": url, "title": target, "host": "example.org"}]
                        })
                    }
                    "browser.bookmark.remove" => {
                        assert!(exact);
                        assert_eq!(args["ids"], json!(["exact"]));
                        json!({ "removed": 1 })
                    }
                    method => panic!("unexpected method {method}"),
                };
                json!({ "ok": true, "result": result }).to_string()
            });
            let pending = service.browser_bookmark_remove_by_url("https://example.org/item");
            let result = pending.receiver.recv().unwrap().unwrap();
            assert_eq!(result["removed"], u8::from(exact));
        }
    }

    fn record(provider: &str, id: &str, title: &str, url: &str) -> CatalogRecord {
        CatalogRecord {
            provider: provider.into(),
            id: id.into(),
            title: title.into(),
            source_url: url.into(),
            ..CatalogRecord::default()
        }
    }

    #[test]
    fn typed_merge_keeps_real_identities_and_localized_description() {
        let vndb = record("vndb", "v123", "Original", "https://vndb.org/v123");
        let mut nextmoe = record(
            "nextmoe",
            "86",
            "Original",
            "https://www.kungal.com/works/86",
        );
        nextmoe.description = Some("本地化简介".into());
        nextmoe.links.push(CatalogLink {
            label: "VNDB".into(),
            url: "https://vndb.org/v123".into(),
        });
        let merged = merge_records(&[], [vndb.clone(), nextmoe.clone()]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].provider, "vndb");
        assert_eq!(merged[0].description.as_deref(), Some("本地化简介"));
        assert_eq!(merged[0].source_references.len(), 2);

        let mut same_provider = record("vndb", "v124", "Original", "https://vndb.org/v124");
        same_provider.aliases.push("Original".into());
        assert_eq!(merge_records(&merged, [same_provider]).len(), 2);
    }

    #[test]
    fn bridge_record_folds_both_existing_cards() {
        let vndb = record("vndb", "v77", "Bridge", "https://vndb.org/v77");
        let dlsite = record(
            "dlsite",
            "RJ012345",
            "別タイトル",
            "https://www.dlsite.com/maniax/work/=/product_id/RJ012345.html",
        );
        let mut bridge = record("nextmoe", "9", "Localized", "https://www.kungal.com/9");
        bridge.links = vec![
            CatalogLink {
                label: "VNDB".into(),
                url: "https://vndb.org/v77".into(),
            },
            CatalogLink {
                label: "DLsite".into(),
                url: "https://www.dlsite.com/maniax/fsr/=/language/jp/RJ012345".into(),
            },
        ];
        let merged = merge_records(&[vndb, dlsite], [bridge]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].source_references.len(), 3);
    }

    #[test]
    fn merged_request_isolates_a_provider_failure() {
        let replies = Arc::new(Mutex::new(Vec::<String>::new()));
        let service = CatalogService::from_fn({
            let replies = Arc::clone(&replies);
            move |request| {
                let request: Value = serde_json::from_str(request).expect("request JSON");
                let provider = request["arguments"]["provider"].as_str().unwrap_or("vndb");
                replies
                    .lock()
                    .expect("test replies")
                    .push(request["method"].as_str().unwrap_or("").to_string());
                if provider == "dlsite" {
                    json!({"ok": false, "result": null, "error": {"code": "upstream_status", "message": "DLsite 暂不可用"}}).to_string()
                } else {
                    json!({"ok": true, "error": null, "result": {
                        "provider": provider, "query": "", "page": 1, "limit": 30,
                        "hasMore": false,
                        "items": [{"id": format!("{provider}-1"), "provider": provider, "title": provider, "coverUrl": "", "sourceUrl": ""}]
                    }}).to_string()
                }
            }
        });
        let providers = vec![
            ResourceProvider {
                id: "vndb".into(),
                label: "VNDB".into(),
                home: String::new(),
            },
            ResourceProvider {
                id: "dlsite".into(),
                label: "DLsite".into(),
                home: String::new(),
            },
        ];
        let mut pending = service.list_merged(providers, String::new(), HashMap::new(), None);
        let aggregate = loop {
            if let Some(result) = pending.try_take() {
                break result.expect("aggregate envelope");
            }
            thread::yield_now();
        };
        assert_eq!(aggregate.records.len(), 1);
        assert_eq!(aggregate.sources.len(), 2);
        assert!(
            aggregate.sources[1]
                .failure
                .as_ref()
                .is_some_and(|failure| failure.message == "DLsite 暂不可用")
        );
        assert!(!aggregate.all_failed());
    }
}
