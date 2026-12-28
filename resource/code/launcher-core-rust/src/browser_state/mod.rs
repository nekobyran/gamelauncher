//! Browser state and download engine of the launcher core.
//!
//! This module adds the `browser` namespace to the core's one resource dispatch.
//! It does **not** add a second C ABI: Flutter reaches it through the existing
//! `gamelaucher_resources_request_json` / `gamelaucher_resources_free_json`
//! pair, with the same request and response envelope every other namespace uses:
//!
//! ```text
//! {"method":"browser.download.enqueue","arguments":{...},"storageRoot":"..."}
//! {"ok":true,"result":{...},"error":null}
//! ```
//!
//! [`dispatch_operation`] is the adapter point: the central Rust dispatcher
//! registers `browser` as a domain, declares [`OPERATIONS`] as its operations and
//! forwards each call here. [`dispatch_json`] performs the same routing for a
//! whole envelope, which is what the probe and the tests use, so no second code
//! path exists to drift.
//!
//! Business truth lives here: Flutter sends typed intent, receives a snapshot,
//! and never assembles a file or computes a resumed offset itself.
//!
//! Storage layout under the root Flutter supplies:
//!
//! ```text
//! browser/state.json           history, bookmarks, cache index
//! browser/session.json         private request material, never returned
//! browser/cache/<id>/payload   cached bodies
//! downloads/.tasks/<id>/       part file plus metadata.json, one per task
//! downloads/<name>             a finished download, published by rename
//! ```

mod download;
#[cfg(test)]
mod fixture;
mod navigation;
mod store;
#[cfg(test)]
pub(crate) mod tests;
mod transport;

pub(crate) use navigation::percent_decode;

pub use download::{
    classify_download, DownloadEngine, DownloadEvent, EnqueueRequest, TaskRecord, TaskState,
    DEFAULT_MAX_PARALLEL, INLINE_PAYLOAD_LIMIT_BYTES, MAX_PARALLEL_LIMIT,
};
pub use store::{
    BookmarkEntry, CacheEntry, HistoryEntry, SessionMaterial, StateStore, BROWSER_DIRECTORY,
    CACHE_LIMIT_BYTES,
};

use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::fmt::{Display, Formatter};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Namespace this module answers in the central resource dispatch.
pub const DISPATCH_NAMESPACE: &str = "browser";

/// Operations this namespace answers, as they appear after `browser.`.
///
/// The central dispatcher declares this list, so an operation it does not find
/// here is refused before this module is reached.
pub const OPERATIONS: &[&str] = &[
    "state.initialize",
    "state.snapshot",
    "state.poll",
    "state.shutdown",
    "navigation.resolve",
    "history.upsert",
    "history.list",
    "history.remove",
    "history.clear",
    "bookmark.upsert",
    "bookmark.list",
    "bookmark.remove",
    "bookmark.move",
    "cache.put",
    "cache.get",
    "cache.list",
    "cache.evict",
    "cache.clear",
    "cache.stats",
    "session.update",
    "session.status",
    "session.clear",
    "download.enqueue",
    "download.list",
    "download.status",
    "download.pause",
    "download.resume",
    "download.retry",
    "download.cancel",
    "download.forget",
    "download.reveal",
    "download.setConcurrency",
];

/// Default number of rows one list method returns.
pub const DEFAULT_PAGE_LIMIT: usize = 200;

/// Largest page one list method returns.
pub const MAX_PAGE_LIMIT: usize = 2000;

/// Machine readable codes of a failed call.
///
/// The first five are the codes the central dispatch already publishes; the rest
/// belong to this namespace. Dart branches on these constants, not on message
/// text.
pub mod error_codes {
    /// The request document is not a JSON object of the documented shape.
    pub const INVALID_JSON: &str = "invalid_json";
    /// A field has the wrong type or a required value is missing.
    pub const INVALID_REQUEST: &str = "invalid_request";
    /// The method is not a browser namespace operation.
    pub const UNSUPPORTED_METHOD: &str = "unsupported_method";
    /// The call needs a storage root and the request carried none.
    pub const MISSING_STORAGE_ROOT: &str = "missing_storage_root";
    /// A different storage root arrived while tasks are live.
    pub const STATE_LOCKED: &str = "state_locked";
    /// No task carries that id.
    pub const TASK_NOT_FOUND: &str = "task_not_found";
    /// The task is in a state that cannot run this operation.
    pub const TASK_NOT_ACTIVE: &str = "task_not_active";
    /// The task is not paused.
    pub const TASK_NOT_PAUSED: &str = "task_not_paused";
    /// The task is not retryable.
    pub const TASK_NOT_RETRYABLE: &str = "task_not_retryable";
    /// The task is not terminal.
    pub const TASK_NOT_TERMINAL: &str = "task_not_terminal";
    /// The task has not published a file yet.
    pub const TASK_NOT_COMPLETED: &str = "task_not_completed";
    /// A request could not be carried out.
    pub const METHOD_FAILED: &str = "method_failed";
}

/// Current wall clock in milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

/// A failure carrying a stable machine code.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BrowserStateError {
    pub code: &'static str,
    pub message: String,
}

impl BrowserStateError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::new(error_codes::INVALID_REQUEST, message)
    }

    pub fn io(message: impl Into<String>) -> Self {
        Self::new("io", message)
    }

    pub fn failed(message: impl Into<String>) -> Self {
        Self::new(error_codes::METHOD_FAILED, message)
    }
}

impl Display for BrowserStateError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for BrowserStateError {}

/// Result of one namespace operation.
pub type Result<T> = std::result::Result<T, BrowserStateError>;

/// The live engine of the open storage root.
struct Engine {
    storage_root: PathBuf,
    store: Arc<Mutex<StateStore>>,
    downloads: DownloadEngine,
    cache_limit_bytes: u64,
}

impl Engine {
    fn open(
        storage_root: &Path,
        max_parallel: usize,
        cache_limit_bytes: Option<u64>,
    ) -> Result<Self> {
        let mut store = StateStore::open(storage_root)?;
        if let Some(limit) = cache_limit_bytes.filter(|value| *value > 0) {
            store.set_cache_limit(limit)?;
        }
        let cache_limit_bytes = store.cache_limit();
        let store = Arc::new(Mutex::new(store));
        let downloads = DownloadEngine::open(storage_root, Arc::clone(&store), max_parallel)?;
        Ok(Self {
            storage_root: storage_root.to_path_buf(),
            store,
            downloads,
            cache_limit_bytes,
        })
    }

    /// Non-terminal task count, used to decide whether the root may change.
    fn live_tasks(&self) -> usize {
        self.downloads
            .list("all", MAX_PAGE_LIMIT, 0)
            .1
            .iter()
            .filter(|task| !task.state.is_terminal())
            .count()
    }
}

static ENGINE: OnceLock<Mutex<Option<Engine>>> = OnceLock::new();

fn engine_cell() -> &'static Mutex<Option<Engine>> {
    ENGINE.get_or_init(|| Mutex::new(None))
}

fn engine_guard() -> MutexGuard<'static, Option<Engine>> {
    engine_cell()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn store_of(engine: &Engine) -> MutexGuard<'_, StateStore> {
    engine
        .store
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Makes the requested storage root the open one and hands back its engine.
///
/// The first call with a root opens it. A different root is only accepted when no
/// task is still running on the open one, so a page can never point the engine at
/// another directory while bytes are in flight.
fn ensure_engine(storage_root: Option<&Path>) -> Result<MutexGuard<'static, Option<Engine>>> {
    let mut guard = engine_guard();
    let Some(root) = storage_root.map(normalize_root) else {
        return Err(BrowserStateError::new(
            error_codes::MISSING_STORAGE_ROOT,
            "this call needs storageRoot, and the request did not carry one",
        ));
    };
    enum Decision {
        Reuse,
        Locked(PathBuf),
        Open,
    }
    let decision = match guard.as_ref() {
        Some(engine) if engine.storage_root == root => Decision::Reuse,
        Some(engine) if engine.live_tasks() > 0 => Decision::Locked(engine.storage_root.clone()),
        _ => Decision::Open,
    };
    match decision {
        Decision::Reuse => return Ok(guard),
        Decision::Locked(open) => {
            return Err(BrowserStateError::new(
                error_codes::STATE_LOCKED,
                format!(
                    "the browser state is open on {} and still has live tasks; finish or cancel \
                     them before switching to {}",
                    open.display(),
                    root.display()
                ),
            ));
        }
        Decision::Open => {}
    }
    if let Some(previous) = guard.take() {
        previous.downloads.shutdown();
        let store = store_of(&previous);
        store.flush()?;
    }
    *guard = Some(Engine::open(&root, download::DEFAULT_MAX_PARALLEL, None)?);
    Ok(guard)
}

/// The engine of a guard produced by [`ensure_engine`].
fn engine_mut<'a>(guard: &'a mut MutexGuard<'static, Option<Engine>>) -> &'a mut Engine {
    guard
        .as_mut()
        .expect("ensure_engine leaves an open engine behind")
}

/// The engine of a guard produced by [`ensure_engine`], by shared reference.
fn engine_ref<'a>(guard: &'a MutexGuard<'static, Option<Engine>>) -> &'a Engine {
    guard
        .as_ref()
        .expect("ensure_engine leaves an open engine behind")
}

fn normalize_root(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return PathBuf::from(trimmed);
    }
    let without_trailing = trimmed.trim_end_matches(['/', '\\']);
    // A drive root such as `D:\` keeps its separator, because dropping it names a
    // different path.
    if without_trailing.len() == 2 && without_trailing.ends_with(':') {
        PathBuf::from(trimmed)
    } else {
        PathBuf::from(without_trailing)
    }
}

/// Stops the workers of the open engine and drops it.
///
/// A transfer that was running is re-queued with its part file intact, so the
/// next call on that root resumes it instead of starting over.
pub fn shutdown() {
    let mut guard = engine_guard();
    if let Some(engine) = guard.take() {
        engine.downloads.shutdown();
        let store = store_of(&engine);
        let _ = store.flush();
    }
}

/// Private request material of every partition the open state holds.
///
/// `browser.session.update` writes the cookie and the user agent of the site host
/// the page resolved, and no dispatch method ever returns them. A Rust consumer
/// that has to speak to the same sites itself — the resource search transport —
/// reads them here, so it serves the session of the engine that is really open
/// instead of opening the store a second time and answering from a snapshot that
/// the next `session.update` never reaches.
pub fn session_materials(storage_root: &Path) -> Result<BTreeMap<String, SessionMaterial>> {
    let guard = ensure_engine(Some(storage_root))?;
    let store = store_of(engine_ref(&guard));
    Ok(store.session_materials())
}

// ------------------------------------------------------------------- dispatch

/// Typed reader over one call's `arguments` object.
struct Params<'a>(&'a Map<String, Value>);

impl<'a> Params<'a> {
    fn new(arguments: &'a Value) -> Result<Self> {
        match arguments {
            Value::Null => Ok(Self(empty_object())),
            Value::Object(map) => Ok(Self(map)),
            other => Err(BrowserStateError::invalid_request(format!(
                "arguments must be a JSON object, got {other}"
            ))),
        }
    }

    fn raw(&self, name: &str) -> Option<&Value> {
        self.0.get(name).filter(|value| !value.is_null())
    }

    fn string(&self, name: &str) -> Result<Option<String>> {
        match self.raw(name) {
            None => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.clone())),
            Some(other) => Err(BrowserStateError::invalid_request(format!(
                "arguments.{name} must be a string, got {other}"
            ))),
        }
    }

    fn required_string(&self, name: &str) -> Result<String> {
        self.string(name)?.ok_or_else(|| {
            BrowserStateError::invalid_request(format!("arguments.{name} is required"))
        })
    }

    fn trimmed_string(&self, name: &str) -> Result<Option<String>> {
        Ok(self
            .string(name)?
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty()))
    }

    fn integer(&self, name: &str) -> Result<Option<i64>> {
        match self.raw(name) {
            None => Ok(None),
            Some(Value::Number(number)) => number.as_i64().map(Some).ok_or_else(|| {
                BrowserStateError::invalid_request(format!(
                    "arguments.{name} must be an integer, got {number}"
                ))
            }),
            Some(other) => Err(BrowserStateError::invalid_request(format!(
                "arguments.{name} must be an integer, got {other}"
            ))),
        }
    }

    fn usize(&self, name: &str) -> Result<Option<usize>> {
        match self.integer(name)? {
            None => Ok(None),
            Some(value) if value >= 0 => Ok(Some(value as usize)),
            Some(value) => Err(BrowserStateError::invalid_request(format!(
                "arguments.{name} must not be negative, got {value}"
            ))),
        }
    }

    fn page(&self) -> Result<(usize, usize)> {
        let limit = self
            .usize("limit")?
            .unwrap_or(DEFAULT_PAGE_LIMIT)
            .clamp(1, MAX_PAGE_LIMIT);
        let offset = self.usize("offset")?.unwrap_or(0);
        Ok((limit, offset))
    }

    fn string_array(&self, name: &str) -> Result<Option<Vec<String>>> {
        match self.raw(name) {
            None => Ok(None),
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| match item {
                    Value::String(text) => Ok(text.clone()),
                    other => Err(BrowserStateError::invalid_request(format!(
                        "arguments.{name} must be an array of strings, got {other}"
                    ))),
                })
                .collect::<Result<Vec<String>>>()
                .map(Some),
            Some(other) => Err(BrowserStateError::invalid_request(format!(
                "arguments.{name} must be an array of strings, got {other}"
            ))),
        }
    }

    /// A flat string map, used for request headers.
    fn string_map(&self, name: &str) -> Result<Vec<(String, String)>> {
        match self.raw(name) {
            None => Ok(Vec::new()),
            Some(Value::Object(map)) => map
                .iter()
                .map(|(key, value)| match value {
                    Value::String(text) => Ok((key.clone(), text.clone())),
                    other => Err(BrowserStateError::invalid_request(format!(
                        "arguments.{name}.{key} must be a string, got {other}"
                    ))),
                })
                .collect(),
            Some(other) => Err(BrowserStateError::invalid_request(format!(
                "arguments.{name} must be an object of header values, got {other}"
            ))),
        }
    }
}

/// Shared empty argument object, so a call without arguments costs no allocation
/// beyond the one every call already makes.
fn empty_object() -> &'static Map<String, Value> {
    static EMPTY: OnceLock<Map<String, Value>> = OnceLock::new();
    EMPTY.get_or_init(Map::new)
}

/// Answers one `browser.*` operation.
///
/// This is the adapter the central Rust dispatcher registers as the `browser`
/// domain: it receives the operation name without the namespace prefix, the
/// decoded `arguments` object, and the storage root the request carried.
pub fn dispatch_operation(
    operation: &str,
    arguments: &Value,
    storage_root: Option<&Path>,
) -> Result<Value> {
    let params = Params::new(arguments)?;
    let operation = parse_operation(operation)?;
    // `state.shutdown` needs no storage root, so it is answered before the engine
    // is touched. Its arm below is kept because the dispatch match has to stay
    // exhaustive over the table.
    if operation == Op::StateShutdown {
        return state_shutdown();
    }
    // `navigation.resolve` is pure policy: it answers without an engine and
    // without a storage root, so the address bar keeps working before anything
    // has been persisted. Its arm below is kept for the same reason as the
    // shutdown arm: the dispatch match stays exhaustive over the table.
    if operation == Op::NavigationResolve {
        return navigation::dispatch(&params);
    }
    let mut guard = ensure_engine(storage_root)?;
    let engine = engine_mut(&mut guard);
    match operation {
        Op::StateShutdown => state_shutdown(),
        Op::StateInitialize => state_initialize(engine, &params),
        Op::StateSnapshot => state_snapshot(engine),
        Op::StatePoll => state_poll(engine, &params),
        Op::NavigationResolve => navigation::dispatch(&params),

        Op::HistoryUpsert => history_upsert(engine, &params),
        Op::HistoryList => history_list(engine, &params),
        Op::HistoryRemove => history_remove(engine, &params),
        Op::HistoryClear => history_clear(engine),

        Op::BookmarkUpsert => bookmark_upsert(engine, &params),
        Op::BookmarkList => bookmark_list(engine, &params),
        Op::BookmarkRemove => bookmark_remove(engine, &params),
        Op::BookmarkMove => bookmark_move(engine, &params),

        Op::CachePut => cache_put(engine, &params),
        Op::CacheGet => cache_get(engine, &params),
        Op::CacheList => cache_list(engine, &params),
        Op::CacheEvict => cache_evict(engine, &params),
        Op::CacheClear => cache_clear(engine),
        Op::CacheStats => cache_stats(engine),

        Op::SessionUpdate => session_update(engine, &params),
        Op::SessionStatus => session_status(engine),
        Op::SessionClear => session_clear(engine, &params),

        Op::DownloadEnqueue => download_enqueue(engine, &params),
        Op::DownloadList => download_list(engine, &params),
        Op::DownloadStatus => download_status(engine, &params),
        Op::DownloadPause => download_control(engine, &params, Control::Pause),
        Op::DownloadResume => download_control(engine, &params, Control::Resume),
        Op::DownloadRetry => download_control(engine, &params, Control::Retry),
        Op::DownloadCancel => download_control(engine, &params, Control::Cancel),
        Op::DownloadForget => download_forget(engine, &params),
        Op::DownloadReveal => download_reveal(engine, &params),
        Op::DownloadSetConcurrency => download_set_concurrency(engine, &params),
    }
}

/// Every operation, paired with the arm that answers it.
///
/// The pairing is what makes the dispatch match exhaustive at compile time: a new
/// operation cannot be added to the table without an arm, and an arm cannot exist
/// without a declared name.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Op {
    StateInitialize,
    StateSnapshot,
    StatePoll,
    StateShutdown,
    NavigationResolve,
    HistoryUpsert,
    HistoryList,
    HistoryRemove,
    HistoryClear,
    BookmarkUpsert,
    BookmarkList,
    BookmarkRemove,
    BookmarkMove,
    CachePut,
    CacheGet,
    CacheList,
    CacheEvict,
    CacheClear,
    CacheStats,
    SessionUpdate,
    SessionStatus,
    SessionClear,
    DownloadEnqueue,
    DownloadList,
    DownloadStatus,
    DownloadPause,
    DownloadResume,
    DownloadRetry,
    DownloadCancel,
    DownloadForget,
    DownloadReveal,
    DownloadSetConcurrency,
}

const OPERATION_TABLE: &[(&str, Op)] = &[
    ("state.initialize", Op::StateInitialize),
    ("state.snapshot", Op::StateSnapshot),
    ("state.poll", Op::StatePoll),
    ("state.shutdown", Op::StateShutdown),
    ("navigation.resolve", Op::NavigationResolve),
    ("history.upsert", Op::HistoryUpsert),
    ("history.list", Op::HistoryList),
    ("history.remove", Op::HistoryRemove),
    ("history.clear", Op::HistoryClear),
    ("bookmark.upsert", Op::BookmarkUpsert),
    ("bookmark.list", Op::BookmarkList),
    ("bookmark.remove", Op::BookmarkRemove),
    ("bookmark.move", Op::BookmarkMove),
    ("cache.put", Op::CachePut),
    ("cache.get", Op::CacheGet),
    ("cache.list", Op::CacheList),
    ("cache.evict", Op::CacheEvict),
    ("cache.clear", Op::CacheClear),
    ("cache.stats", Op::CacheStats),
    ("session.update", Op::SessionUpdate),
    ("session.status", Op::SessionStatus),
    ("session.clear", Op::SessionClear),
    ("download.enqueue", Op::DownloadEnqueue),
    ("download.list", Op::DownloadList),
    ("download.status", Op::DownloadStatus),
    ("download.pause", Op::DownloadPause),
    ("download.resume", Op::DownloadResume),
    ("download.retry", Op::DownloadRetry),
    ("download.cancel", Op::DownloadCancel),
    ("download.forget", Op::DownloadForget),
    ("download.reveal", Op::DownloadReveal),
    ("download.setConcurrency", Op::DownloadSetConcurrency),
];

fn parse_operation(name: &str) -> Result<Op> {
    OPERATION_TABLE
        .iter()
        .find(|(candidate, _)| *candidate == name)
        .map(|(_, operation)| *operation)
        .ok_or_else(|| unsupported_operation(name))
}

fn unsupported_operation(operation: &str) -> BrowserStateError {
    BrowserStateError::new(
        error_codes::UNSUPPORTED_METHOD,
        format!(
            "{DISPATCH_NAMESPACE}.{operation} is not a browser state method; the namespace answers {}",
            OPERATIONS.join(", ")
        ),
    )
}

/// One full dispatch envelope.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Envelope {
    method: String,
    #[serde(default)]
    arguments: Value,
    #[serde(default)]
    storage_root: Option<String>,
}

/// Answers one request document with one response document.
///
/// The envelope is the core's resource dispatch envelope, so this function is the
/// same routing the central dispatcher performs, and a probe result is evidence
/// about the shipped method. The central dispatcher calls [`dispatch_operation`]
/// directly; both paths share the same handlers.
pub fn dispatch_json(request_json: &str) -> String {
    let outcome = match serde_json::from_str::<Envelope>(request_json) {
        Ok(envelope) => {
            let method = envelope.method.trim().to_string();
            match method.split_once('.') {
                Some((namespace, operation)) if namespace == DISPATCH_NAMESPACE => {
                    let root = envelope
                        .storage_root
                        .as_deref()
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(PathBuf::from);
                    dispatch_operation(operation, &envelope.arguments, root.as_deref())
                }
                Some((namespace, _)) => Err(BrowserStateError::new(
                    error_codes::UNSUPPORTED_METHOD,
                    format!(
                        "{method} belongs to the {namespace:?} namespace; browser state answers \
                         {DISPATCH_NAMESPACE}.{{operation}}"
                    ),
                )),
                None => Err(BrowserStateError::invalid_request(format!(
                    "method {method:?} must be \"{DISPATCH_NAMESPACE}.<operation>\""
                ))),
            }
        }
        Err(error) => Err(BrowserStateError::new(
            error_codes::INVALID_JSON,
            format!("the request is not a resource dispatch envelope: {error}"),
        )),
    };
    let envelope = match outcome {
        Ok(result) => json!({ "ok": true, "result": result, "error": Value::Null }),
        Err(error) => json!({
            "ok": false,
            "result": Value::Null,
            "error": { "code": error.code, "message": error.message },
        }),
    };
    serde_json::to_string(&envelope).expect("a resource dispatch envelope serializes")
}

// ------------------------------------------------------------------ lifecycle

fn state_initialize(engine: &mut Engine, params: &Params<'_>) -> Result<Value> {
    if let Some(max_parallel) = params.usize("maxParallel")? {
        engine.downloads.set_max_parallel(max_parallel);
    }
    if let Some(limit) = params.usize("cacheLimitBytes")? {
        if limit > 0 {
            let applied = {
                let mut store = store_of(engine);
                store.set_cache_limit(limit as u64)?;
                store.cache_limit()
            };
            engine.cache_limit_bytes = applied;
        }
    }
    let downloads = engine.downloads.clone();
    let recovered = engine.live_tasks();
    Ok(json!({
        "schema": BROWSER_STATE_SCHEMA,
        "namespace": DISPATCH_NAMESPACE,
        "storageRoot": engine.storage_root.to_string_lossy(),
        "browserDirectory": engine.storage_root.join(BROWSER_DIRECTORY).to_string_lossy(),
        "downloadsDirectory": downloads.work_root().to_string_lossy(),
        "transport": transport::TRANSPORT_ID,
        "maxParallel": downloads.max_parallel(),
        "cacheLimitBytes": engine.cache_limit_bytes,
        "recoveredTasks": recovered,
        "operations": OPERATIONS,
    }))
}

/// Schema stamped into every result of this namespace.
pub const BROWSER_STATE_SCHEMA: &str = "gamelaucher.browser-state/v1";

fn state_snapshot(engine: &Engine) -> Result<Value> {
    let downloads = engine.downloads.stats();
    let (cache, history, bookmarks) = {
        let store = store_of(engine);
        (
            store.cache_stats(),
            store.list_history(None, 0, 0).0,
            store.list_bookmarks(None, None, 0, 0).0,
        )
    };
    let (revision, _tasks, _events) = engine.downloads.poll(u64::MAX, 1);
    Ok(json!({
        "schema": BROWSER_STATE_SCHEMA,
        "revision": revision,
        "storageRoot": engine.storage_root.to_string_lossy(),
        "transport": transport::TRANSPORT_ID,
        "stats": {
            "downloads": downloads,
            "cache": cache,
            "historyEntries": history,
            "bookmarkEntries": bookmarks,
        },
    }))
}

fn state_poll(engine: &Engine, params: &Params<'_>) -> Result<Value> {
    let since = params.usize("sinceRevision")?.unwrap_or(0) as u64;
    let limit = params
        .usize("limit")?
        .unwrap_or(DEFAULT_PAGE_LIMIT)
        .clamp(1, MAX_PAGE_LIMIT);
    let (revision, tasks, events) = engine.downloads.poll(since, limit);
    let events: Vec<Value> = events
        .iter()
        .map(|event| serde_json::to_value(event).unwrap_or(Value::Null))
        .collect();
    Ok(json!({
        "revision": revision,
        "tasks": tasks,
        "events": events,
    }))
}

fn state_shutdown() -> Result<Value> {
    let mut guard = engine_guard();
    let mut stopped = 0usize;
    if let Some(engine) = guard.as_mut() {
        stopped = engine.live_tasks();
    }
    if let Some(engine) = guard.take() {
        engine.downloads.shutdown();
        let store = store_of(&engine);
        store.flush()?;
    }
    Ok(json!({ "shutdown": true, "pendingTasks": stopped }))
}

// -------------------------------------------------------------------- history

fn history_upsert(engine: &Engine, params: &Params<'_>) -> Result<Value> {
    let url = params.required_string("url")?;
    let title = params.string("title")?;
    let visited_at = params.integer("visitedAtMs")?;
    let mut store = store_of(engine);
    let entry = store.upsert_history(&url, title.as_deref(), visited_at)?;
    serde_json::to_value(entry).map_err(|error| BrowserStateError::failed(error.to_string()))
}

fn history_list(engine: &Engine, params: &Params<'_>) -> Result<Value> {
    let query = params.trimmed_string("query")?;
    let (limit, offset) = params.page()?;
    let store = store_of(engine);
    let (total, entries) = store.list_history(query.as_deref(), limit, offset);
    Ok(json!({
        "total": total,
        "limit": limit,
        "offset": offset,
        "entries": entries,
    }))
}

fn history_remove(engine: &Engine, params: &Params<'_>) -> Result<Value> {
    let ids = params.string_array("ids")?.unwrap_or_default();
    let mut store = store_of(engine);
    let removed = store.remove_history(&ids)?;
    Ok(json!({ "removed": removed }))
}

fn history_clear(engine: &Engine) -> Result<Value> {
    let mut store = store_of(engine);
    Ok(json!({ "removed": store.clear_history()? }))
}

// ------------------------------------------------------------------ bookmarks

fn bookmark_upsert(engine: &Engine, params: &Params<'_>) -> Result<Value> {
    let url = params.required_string("url")?;
    let title = params.string("title")?;
    let folder = params.trimmed_string("folder")?;
    let tags = params.string_array("tags")?;
    let mut store = store_of(engine);
    let entry = store.upsert_bookmark(&url, title.as_deref(), folder.as_deref(), tags)?;
    serde_json::to_value(entry).map_err(|error| BrowserStateError::failed(error.to_string()))
}

fn bookmark_list(engine: &Engine, params: &Params<'_>) -> Result<Value> {
    let query = params.trimmed_string("query")?;
    let folder = params.trimmed_string("folder")?;
    let (limit, offset) = params.page()?;
    let store = store_of(engine);
    let (total, entries, folders) =
        store.list_bookmarks(query.as_deref(), folder.as_deref(), limit, offset);
    Ok(json!({
        "total": total,
        "limit": limit,
        "offset": offset,
        "entries": entries,
        "folders": folders,
    }))
}

fn bookmark_remove(engine: &Engine, params: &Params<'_>) -> Result<Value> {
    let ids = params.string_array("ids")?.unwrap_or_default();
    let mut store = store_of(engine);
    let removed = store.remove_bookmarks(&ids)?;
    Ok(json!({ "removed": removed }))
}

fn bookmark_move(engine: &Engine, params: &Params<'_>) -> Result<Value> {
    let ids = params.string_array("ids")?.unwrap_or_default();
    let folder = params.trimmed_string("folder")?.unwrap_or_default();
    let mut store = store_of(engine);
    let updated = store.move_bookmarks(&ids, &folder)?;
    Ok(json!({ "updated": updated, "folder": folder }))
}

// ---------------------------------------------------------------------- cache

fn cache_put(engine: &Engine, params: &Params<'_>) -> Result<Value> {
    let namespace = params.required_string("namespace")?;
    let key = params.required_string("key")?;
    let text = params.string("text")?;
    let bytes = match params.string("bytesBase64")? {
        Some(encoded) => Some(decode_base64(encoded.trim())?),
        None => None,
    };
    if text.is_some() && bytes.is_some() {
        return Err(BrowserStateError::invalid_request(
            "arguments must carry either text or bytesBase64, not both",
        ));
    }
    if text.is_none() && bytes.is_none() {
        return Err(BrowserStateError::invalid_request(
            "arguments must carry text or bytesBase64",
        ));
    }
    let content_type = params.trimmed_string("contentType")?;
    let ttl_ms = params.integer("ttlMs")?;
    let source_url = params.trimmed_string("sourceUrl")?;
    let mut store = store_of(engine);
    let (entry, total_bytes) = store.cache_put(
        &namespace,
        &key,
        text.as_deref(),
        bytes.as_deref(),
        content_type.as_deref(),
        ttl_ms,
        source_url.as_deref(),
    )?;
    Ok(json!({
        "entry": entry,
        "totalBytes": total_bytes,
    }))
}

fn cache_get(engine: &Engine, params: &Params<'_>) -> Result<Value> {
    let namespace = params.required_string("namespace")?;
    let key = params.required_string("key")?;
    let mut store = store_of(engine);
    let (entry, body) = store.cache_get(&namespace, &key)?;
    match (entry, body) {
        (Some(entry), Some(body)) => {
            let is_text = entry
                .content_type
                .as_deref()
                .is_some_and(|value| value.starts_with("text/") || value.contains("json"));
            let mut result = json!({
                "hit": true,
                "entry": entry,
                "sizeBytes": body.len(),
            });
            let object = result
                .as_object_mut()
                .expect("the cache.get result is an object");
            if is_text {
                if let Ok(text) = String::from_utf8(body.clone()) {
                    object.insert("text".to_string(), Value::String(text));
                }
            }
            object.insert(
                "bytesBase64".to_string(),
                Value::String(encode_base64(&body)),
            );
            Ok(result)
        }
        _ => Ok(json!({ "hit": false })),
    }
}

fn cache_list(engine: &Engine, params: &Params<'_>) -> Result<Value> {
    let namespace = params.trimmed_string("namespace")?;
    let store = store_of(engine);
    let entries: Vec<Value> = store
        .cache_list(namespace.as_deref())
        .iter()
        .map(store::CacheEntry::summary)
        .collect();
    Ok(json!({
        "total": entries.len(),
        "entries": entries,
    }))
}

fn cache_evict(engine: &Engine, params: &Params<'_>) -> Result<Value> {
    let namespace = params.trimmed_string("namespace")?;
    let key = params.trimmed_string("key")?;
    let mut store = store_of(engine);
    let (removed, freed_bytes) = store.cache_evict(namespace.as_deref(), key.as_deref())?;
    Ok(json!({
        "removed": removed,
        "freedBytes": freed_bytes,
    }))
}

fn cache_clear(engine: &Engine) -> Result<Value> {
    let mut store = store_of(engine);
    let (removed, freed_bytes) = store.cache_evict(None, None)?;
    Ok(json!({
        "removed": removed,
        "freedBytes": freed_bytes,
    }))
}

fn cache_stats(engine: &Engine) -> Result<Value> {
    let store = store_of(engine);
    Ok(store.cache_stats())
}

// -------------------------------------------------------------------- session

fn session_update(engine: &Engine, params: &Params<'_>) -> Result<Value> {
    let partition = params.required_string("partition")?;
    let user_agent = params.string("userAgent")?;
    let cookie = params.string("cookie")?;
    let referrer = params.string("referrer")?;
    let headers = match params.raw("headers") {
        None => None,
        Some(_) => Some(params.string_map("headers")?),
    };
    let replace = matches!(params.raw("replace"), Some(Value::Bool(true)));
    let mut store = store_of(engine);
    let updated = store.session_update(
        &partition,
        user_agent.as_deref(),
        cookie.as_deref(),
        referrer.as_deref(),
        headers,
        replace,
    )?;
    Ok(updated.summary(partition.trim()))
}

fn session_status(engine: &Engine) -> Result<Value> {
    let store = store_of(engine);
    let partitions = store.session_status();
    Ok(json!({
        "partitionCount": partitions.len(),
        "partitions": partitions,
    }))
}

fn session_clear(engine: &Engine, params: &Params<'_>) -> Result<Value> {
    let partition = params.trimmed_string("partition")?;
    let mut store = store_of(engine);
    let cleared = store.session_clear(partition.as_deref())?;
    Ok(json!({
        "cleared": cleared,
        "partition": partition,
    }))
}

// ------------------------------------------------------------------ downloads

fn download_enqueue(engine: &Engine, params: &Params<'_>) -> Result<Value> {
    let request = EnqueueRequest {
        url: params.required_string("url")?,
        file_name: params.trimmed_string("fileName")?,
        directory: params.trimmed_string("directory")?,
        partition: params.trimmed_string("partition")?,
        referrer: params.trimmed_string("referrer")?,
        headers: params.string_map("headers")?,
        title: params.trimmed_string("title")?,
        import_title: params.trimmed_string("importTitle")?,
        max_attempts: params.usize("maxAttempts")?.map(|value| value as u32),
        mime_type: params.trimmed_string("mimeType")?,
        content_length: match params.raw("contentLength") {
            None => None,
            Some(value) => Some(value.as_u64().ok_or_else(|| {
                BrowserStateError::invalid_request(
                    "arguments.contentLength must be a non-negative integer",
                )
            })?),
        },
        inline_payload_base64: params.string("inlinePayloadBase64")?,
    };
    let task = engine.downloads.enqueue(request)?;
    Ok(task.snapshot())
}

fn download_list(engine: &Engine, params: &Params<'_>) -> Result<Value> {
    let status = params
        .trimmed_string("status")?
        .unwrap_or_else(|| "all".to_string());
    if !matches!(status.as_str(), "all" | "active" | "completed") {
        return Err(BrowserStateError::invalid_request(format!(
            "arguments.status must be all, active or completed, got {status:?}"
        )));
    }
    let (limit, offset) = params.page()?;
    let (total, tasks) = engine.downloads.list(&status, limit, offset);
    let tasks: Vec<Value> = tasks.iter().map(TaskRecord::snapshot).collect();
    Ok(json!({
        "total": total,
        "limit": limit,
        "offset": offset,
        "tasks": tasks,
    }))
}

fn download_status(engine: &Engine, params: &Params<'_>) -> Result<Value> {
    let id = params.required_string("id")?;
    Ok(engine.downloads.status(id.trim())?.snapshot())
}

/// One of the four state transitions of the download queue.
enum Control {
    Pause,
    Resume,
    Retry,
    Cancel,
}

fn download_control(engine: &Engine, params: &Params<'_>, control: Control) -> Result<Value> {
    let id = params.required_string("id")?;
    let id = id.trim();
    let task = match control {
        Control::Pause => engine.downloads.pause(id)?,
        Control::Resume => engine.downloads.resume(id)?,
        Control::Retry => engine.downloads.retry(id)?,
        Control::Cancel => engine.downloads.cancel(id)?,
    };
    Ok(task.snapshot())
}

fn download_forget(engine: &Engine, params: &Params<'_>) -> Result<Value> {
    let ids = params.string_array("ids")?.unwrap_or_default();
    let removed = engine.downloads.forget(&ids)?;
    Ok(json!({ "removed": removed }))
}

fn download_reveal(engine: &Engine, params: &Params<'_>) -> Result<Value> {
    let id = params.required_string("id")?;
    engine.downloads.reveal(id.trim())
}

fn download_set_concurrency(engine: &Engine, params: &Params<'_>) -> Result<Value> {
    let max_parallel = params
        .usize("maxParallel")?
        .ok_or_else(|| BrowserStateError::invalid_request("arguments.maxParallel is required"))?;
    let applied = engine.downloads.set_max_parallel(max_parallel);
    Ok(json!({
        "maxParallel": applied,
        "requested": max_parallel,
    }))
}

// ---------------------------------------------------------------------- base64

const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encodes bytes with the standard alphabet, which is what `dart:convert` reads.
pub fn encode_base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = chunk[0];
        let second = chunk.get(1).copied().unwrap_or(0);
        let third = chunk.get(2).copied().unwrap_or(0);
        out.push(BASE64_ALPHABET[(first >> 2) as usize] as char);
        out.push(BASE64_ALPHABET[(((first & 0x03) << 4) | (second >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(BASE64_ALPHABET[(((second & 0x0f) << 2) | (third >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(BASE64_ALPHABET[(third & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Decodes the standard alphabet produced by `dart:convert`'s `base64Encode`.
pub fn decode_base64(value: &str) -> Result<Vec<u8>> {
    let mut out: Vec<u8> = Vec::with_capacity(value.len() / 4 * 3);
    let mut accumulator: u32 = 0;
    let mut bits = 0u32;
    for byte in value.bytes() {
        let digit = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b'\t' | b' ' => continue,
            other => {
                return Err(BrowserStateError::invalid_request(format!(
                    "the base64 value carries the character {:?}",
                    other as char
                )))
            }
        };
        accumulator = (accumulator << 6) | u32::from(digit);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((accumulator >> bits) & 0xff) as u8);
        }
    }
    if bits >= 6 {
        return Err(BrowserStateError::invalid_request(
            "the base64 value is not a complete document",
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    /// The published operation list and the dispatch table must stay in step, so
    /// a declared operation always has an arm and an arm is always declared.
    #[test]
    fn the_declared_operations_match_the_dispatch_table() {
        let names: Vec<&str> = OPERATION_TABLE.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, OPERATIONS);
    }

    #[test]
    fn root_paths_are_compared_without_a_trailing_separator() {
        assert_eq!(
            normalize_root(Path::new("D:\\vibecoding\\store\\")),
            PathBuf::from("D:\\vibecoding\\store")
        );
        assert_eq!(
            normalize_root(Path::new("D:\\vibecoding\\store")),
            PathBuf::from("D:\\vibecoding\\store")
        );
        assert_eq!(normalize_root(Path::new("  ")), PathBuf::from(""));
    }

    #[test]
    fn base64_round_trips_every_padding_case() {
        for payload in [
            Vec::new(),
            b"a".to_vec(),
            b"ab".to_vec(),
            b"abc".to_vec(),
            b"abcd".to_vec(),
            (0u8..=255).collect::<Vec<u8>>(),
        ] {
            let encoded = encode_base64(&payload);
            assert_eq!(
                decode_base64(&encoded).expect("round trip"),
                payload,
                "payload of {} bytes",
                payload.len()
            );
        }
        assert_eq!(encode_base64(b"hello"), "aGVsbG8=");
        assert_eq!(encode_base64(b"abcd"), "YWJjZA==");
    }

    #[test]
    fn base64_rejects_input_that_is_not_base64() {
        assert!(decode_base64("not base64!").is_err());
        assert!(decode_base64("a").is_err());
    }

    #[test]
    fn an_unknown_operation_is_refused_with_a_machine_code() {
        let error = dispatch_operation("nope.nope", &json!({}), Some(Path::new("/tmp")))
            .expect_err("an unknown operation is refused");
        assert_eq!(error.code, error_codes::UNSUPPORTED_METHOD);
        assert!(error.message.contains("browser."), "{}", error.message);
    }

    #[test]
    fn a_call_without_a_storage_root_names_the_missing_field() {
        let error = dispatch_operation("history.list", &json!({}), None)
            .expect_err("a missing storage root is refused");
        assert_eq!(error.code, error_codes::MISSING_STORAGE_ROOT);
    }

    #[test]
    fn the_envelope_requires_the_browser_namespace() {
        let response = dispatch_json(r#"{"method":"search.query","arguments":{}}"#);
        let value: Value = serde_json::from_str(&response).expect("a JSON response");
        assert_eq!(value["ok"].as_bool(), Some(false));
        assert_eq!(
            value["error"]["code"].as_str(),
            Some(error_codes::UNSUPPORTED_METHOD)
        );
        assert_eq!(
            serde_json::from_str::<Value>(&dispatch_json("not json")).expect("JSON")["error"]
                ["code"]
                .as_str(),
            Some(error_codes::INVALID_JSON)
        );
    }
}
