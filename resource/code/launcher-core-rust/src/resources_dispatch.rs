//! Central resource dispatch for the launcher core.
//!
//! Flutter reaches the resource search through one C ABI pair instead of one
//! export per operation:
//!
//! * `gamelaucher_resources_request_json` takes one request document and returns
//!   a freshly allocated response document,
//! * `gamelaucher_resources_free_json` releases that response.
//!
//! Request: `{"method": "<namespace>.<operation>", "arguments": {...},
//! "storageRoot": "<launcher resource storage root>"}`
//!
//! Response: `{"ok": true|false, "result": ..., "error": {...}|null}`
//!
//! String ownership follows the Rust standard library contract for `CString`
//! (`CString::into_raw` / `CString::from_raw`): the response buffer is allocated by
//! Rust and must be handed back exactly once through
//! `gamelaucher_resources_free_json`. The caller must not call `free()` on it and
//! must not modify its bytes. This is the pattern the Rust standard library
//! documents for `CString` and the one hand written `dart:ffi` bindings use.
//!
//! Domain modules keep their own Rust API. This module owns the public JSON method
//! names and adapts a domain to them, so a domain never has to know about the ABI.
//! Nothing here fabricates a result: an unregistered namespace or operation is
//! answered with `unsupported_method`, and a domain failure keeps that domain's own
//! machine code.
//!
//! The browser state, its history and bookmark stores and the download engine are one
//! more such domain, so they add a namespace here instead of an export of their own.

use crate::resource_search::context::SearchConfig;
use crate::resource_search::transport::default_transport;
use crate::resource_search_settings::{self, SearchSettings};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::{c_char, CStr, CString};
use std::fmt::{Display, Formatter};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Schema of the dispatch envelope itself.
pub const RESOURCES_DISPATCH_SCHEMA: &str = "gamelaucher.resources-dispatch/v0.1";

/// Directory under the storage root that holds local resource indexes.
pub const LOCAL_INDEX_DIRECTORY: &str = "indexes";

/// Directory under the storage root that holds published OpenList directory pages.
pub const OPENLIST_CACHE_DIRECTORY: &str = "openlist-directory-cache";

/// Machine readable error codes the dispatcher itself reports.
///
/// A domain reports its own codes through the same field, so the Flutter side
/// branches on a code instead of on message text, which is free to change.
pub mod error_codes {
    /// The request document is not a JSON object of the documented shape.
    pub const INVALID_JSON: &str = "invalid_json";
    /// The document parsed, but a field has the wrong type or a value is missing.
    pub const INVALID_REQUEST: &str = "invalid_request";
    /// The namespace or the operation is not registered in this build.
    pub const UNSUPPORTED_METHOD: &str = "unsupported_method";
    /// The operation needs `storageRoot` and the request did not carry one.
    pub const MISSING_STORAGE_ROOT: &str = "missing_storage_root";
    /// No search job carries the id the request named.
    pub const JOB_NOT_FOUND: &str = "job_not_found";
    /// A domain reached its target and failed there.
    pub const METHOD_FAILED: &str = "method_failed";
}

/// The JSON transport every build compiles in, reported by
/// `resources.capabilities` as `http_transport`.
const HTTP_TRANSPORT_ID: &str = "ureq";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestEnvelope {
    method: String,
    #[serde(default)]
    arguments: Value,
    #[serde(default)]
    storage_root: Option<String>,
}

/// One decoded dispatch request.
#[derive(Clone, Debug)]
pub struct ResourceRequest {
    namespace: String,
    operation: String,
    arguments: Value,
    storage_root: Option<PathBuf>,
}

impl ResourceRequest {
    fn from_envelope(envelope: RequestEnvelope) -> Result<Self, ResourceDispatchError> {
        let method = envelope.method.trim().to_string();
        if method.is_empty() {
            return Err(ResourceDispatchError::invalid_request(
                "method must be a non-empty string",
            ));
        }
        let Some((namespace, operation)) = method.split_once('.') else {
            return Err(ResourceDispatchError::invalid_request(format!(
                "method {method:?} must be \"<namespace>.<operation>\""
            )));
        };
        if namespace.is_empty() || operation.is_empty() {
            return Err(ResourceDispatchError::invalid_request(format!(
                "method {method:?} must name both a namespace and an operation"
            )));
        }
        let storage_root = match envelope.storage_root {
            Some(root) if !root.trim().is_empty() => Some(PathBuf::from(root)),
            _ => None,
        };
        let arguments = match envelope.arguments {
            Value::Null => json!({}),
            other => other,
        };
        if !arguments.is_object() {
            return Err(ResourceDispatchError::invalid_request(
                "arguments must be a JSON object when present",
            ));
        }
        Ok(Self {
            namespace: namespace.to_string(),
            operation: operation.to_string(),
            arguments,
            storage_root,
        })
    }

    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    pub fn operation(&self) -> &str {
        &self.operation
    }

    pub fn arguments(&self) -> &Value {
        &self.arguments
    }

    /// The arguments as a JSON object.
    ///
    /// [`ResourceRequest::from_envelope`] rejects a non-object document, so every
    /// request the dispatcher routes carries an object here.
    pub fn arguments_object(&self) -> &Map<String, Value> {
        self.arguments
            .as_object()
            .expect("dispatch rejects a non-object arguments value")
    }

    pub fn storage_root(&self) -> Option<&Path> {
        self.storage_root.as_deref()
    }

    fn argument(&self, name: &str) -> Option<&Value> {
        self.arguments
            .as_object()
            .and_then(|map| map.get(name))
            .filter(|value| !value.is_null())
    }

    /// Reads an optional string argument, rejecting a wrong type.
    pub fn string_argument(&self, name: &str) -> Result<Option<String>, ResourceDispatchError> {
        match self.argument(name) {
            None => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.clone())),
            Some(other) => Err(ResourceDispatchError::invalid_request(format!(
                "argument {name:?} must be a string, got {other}"
            ))),
        }
    }

    /// Reads a string argument the operation cannot run without.
    pub fn required_string_argument(&self, name: &str) -> Result<String, ResourceDispatchError> {
        self.string_argument(name)?.ok_or_else(|| {
            ResourceDispatchError::invalid_request(format!("argument {name:?} is required"))
        })
    }

    /// Reads an optional array of strings, rejecting a wrong element type.
    pub fn string_array_argument(
        &self,
        name: &str,
    ) -> Result<Option<Vec<String>>, ResourceDispatchError> {
        match self.argument(name) {
            None => Ok(None),
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| match item {
                    Value::String(text) => Ok(text.clone()),
                    other => Err(ResourceDispatchError::invalid_request(format!(
                        "argument {name:?} must be an array of strings, got {other}"
                    ))),
                })
                .collect::<Result<Vec<String>, ResourceDispatchError>>()
                .map(Some),
            Some(other) => Err(ResourceDispatchError::invalid_request(format!(
                "argument {name:?} must be an array of strings, got {other}"
            ))),
        }
    }

    /// Reads an optional non-negative integer argument such as `maxParallel`.
    pub fn usize_argument(&self, name: &str) -> Result<Option<usize>, ResourceDispatchError> {
        match self.argument(name) {
            None => Ok(None),
            Some(Value::Number(number)) => number
                .as_u64()
                .and_then(|value| usize::try_from(value).ok())
                .map(Some)
                .ok_or_else(|| {
                    ResourceDispatchError::invalid_request(format!(
                        "argument {name:?} must be a non-negative integer, got {number}"
                    ))
                }),
            Some(other) => Err(ResourceDispatchError::invalid_request(format!(
                "argument {name:?} must be a non-negative integer, got {other}"
            ))),
        }
    }
}

/// Host context handed to a domain alongside the request.
pub struct ResourceSession {
    storage_root: Option<PathBuf>,
}

impl ResourceSession {
    pub fn new(storage_root: Option<PathBuf>) -> Self {
        Self { storage_root }
    }

    pub fn storage_root(&self) -> Option<&Path> {
        self.storage_root.as_deref()
    }

    /// `<storageRoot>/indexes`, the directory scanned for local resource indexes.
    pub fn local_index_directory(&self) -> Option<PathBuf> {
        self.storage_root
            .as_ref()
            .map(|root| root.join(LOCAL_INDEX_DIRECTORY))
    }
}

/// A dispatch failure carrying a stable machine code.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResourceDispatchError {
    pub code: String,
    pub message: String,
}

impl ResourceDispatchError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn invalid_json(message: impl Into<String>) -> Self {
        Self::new(error_codes::INVALID_JSON, message)
    }

    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::new(error_codes::INVALID_REQUEST, message)
    }

    pub fn unsupported_method(message: impl Into<String>) -> Self {
        Self::new(error_codes::UNSUPPORTED_METHOD, message)
    }

    /// Wraps a domain failure that has no more specific code of its own.
    pub fn failed(message: impl Into<String>) -> Self {
        Self::new(error_codes::METHOD_FAILED, message)
    }
}

impl Display for ResourceDispatchError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl Error for ResourceDispatchError {}

/// One resource domain: a namespace plus the operations it answers.
///
/// A domain owns its Rust API and its own failure codes. The dispatcher only routes
/// to it, so domains stay independent of each other.
pub trait ResourceDomain: Send + Sync {
    /// Namespace this domain answers, for example `search`.
    fn namespace(&self) -> &'static str;

    /// Operations this domain answers, without the namespace prefix.
    fn operations(&self) -> &'static [&'static str];

    fn call(
        &self,
        operation: &str,
        request: &ResourceRequest,
        session: &ResourceSession,
    ) -> Result<Value, ResourceDispatchError>;
}

const SEARCH_OPERATIONS: &[&str] = &[
    "sources",
    "source",
    "query",
    "start",
    "poll",
    "cancel",
    "release",
    "download",
    "config.read",
    "config.update",
];

/// Adapts the `resource_search` Rust API to `search.*`.
struct SearchDomain;

static SEARCH_DOMAIN: SearchDomain = SearchDomain;

impl ResourceDomain for SearchDomain {
    fn namespace(&self) -> &'static str {
        "search"
    }

    fn operations(&self) -> &'static [&'static str] {
        SEARCH_OPERATIONS
    }

    fn call(
        &self,
        operation: &str,
        request: &ResourceRequest,
        session: &ResourceSession,
    ) -> Result<Value, ResourceDispatchError> {
        match operation {
            "sources" => Ok(crate::resource_search::sources_json(&search_config(
                request, session,
            )?)),
            "source" => {
                let query = request.required_string_argument("query")?;
                let source = request.required_string_argument("sourceId")?;
                let config = authenticated_search_config(request, session)?;
                let result = crate::resource_search::search_source(
                    &source,
                    &query,
                    &config,
                    default_transport(),
                );
                serde_json::to_value(result)
                    .map_err(|error| ResourceDispatchError::failed(error.to_string()))
            }
            "query" => {
                let query = request.required_string_argument("query")?;
                let sources = request.string_array_argument("sources")?;
                let config = authenticated_search_config(request, session)?;
                let max_parallel = search_parallel(request, &config)?;
                Ok(crate::resource_search::search_json(
                    &query,
                    sources.as_deref(),
                    &config,
                    default_transport(),
                    max_parallel,
                ))
            }
            "start" => search_start(request, session),
            "download" => search_download(request, session),
            "poll" => search_poll(request),
            "cancel" => search_job_control(request, SearchJobControl::Cancel),
            "release" => search_job_control(request, SearchJobControl::Release),
            "config.read" => search_config_read(session),
            "config.update" => search_config_update(request, session),
            other => Err(ResourceDispatchError::unsupported_method(format!(
                "search.{other} is not an operation; search answers {}",
                SEARCH_OPERATIONS.join(", ")
            ))),
        }
    }
}

/// Search configuration built from the request and the storage root.
///
/// The credentials of the storage root fill in what the request does not carry, so a
/// settings screen stores a token once and every later search uses it. The request
/// keeps the last word, which is what the probe and a caller that supplies its own key
/// rely on. The generation of the stored credentials travels with the configuration,
/// because it is the cache identity of the search answers.
fn search_config(
    request: &ResourceRequest,
    session: &ResourceSession,
) -> Result<SearchConfig, ResourceDispatchError> {
    let directories = match request.string_array_argument("localIndexDirs")? {
        Some(directories) => directories,
        None => session
            .local_index_directory()
            .into_iter()
            .map(|directory| directory.to_string_lossy().into_owned())
            .collect(),
    };
    let mut config = SearchConfig {
        touchgal_api_token: request.string_argument("touchgalToken")?,
        charlotte_base_url: request.string_argument("charlotteBaseUrl")?,
        charlotte_api_key: request.string_argument("charlotteApiKey")?,
        jiuliacg_base_url: request.string_argument("jiuliacgBaseUrl")?,
        jiuliacg_api_key: request.string_argument("jiuliacgApiKey")?,
        local_index_dirs: directories.into_iter().map(PathBuf::from).collect(),
        session_generation: resource_search_settings::generation(),
        openlist_cache_directory: session
            .storage_root()
            .map(|root| root.join(OPENLIST_CACHE_DIRECTORY)),
        ..SearchConfig::default()
    };
    if let Some(root) = session.storage_root() {
        stored_settings(root)?.merge_into(&mut config);
    }
    Ok(config)
}

/// Search configuration carrying the browser session material of every stored site.
///
/// The built-in browser keeps a site's login cookie and the user agent that created it
/// in the machine-local Rust session store. The search adapters attach both to the
/// requests of the same host, so a member-only source answers without the UI ever
/// sending, reading or printing the values. The engine that is really open answers the
/// read, so the search never serves a snapshot the next `browser.session.update` would
/// not reach.
fn authenticated_search_config(
    request: &ResourceRequest,
    session: &ResourceSession,
) -> Result<SearchConfig, ResourceDispatchError> {
    let mut config = search_config(request, session)?;
    let Some(root) = session.storage_root() else {
        return Ok(config);
    };
    let materials = crate::browser_state::session_materials(root)
        .map_err(|error| ResourceDispatchError::new(error.code, error.message))?;
    attach_session_materials(&mut config, materials);
    Ok(config)
}

/// Attaches the session material of every stored partition to the search configuration.
///
/// The browser page partitions its session by the site host it resolved, which is the
/// key the search adapters look a request host up with, so a cookie and the exact user
/// agent that created it travel together.
fn attach_session_materials(
    config: &mut SearchConfig,
    materials: BTreeMap<String, crate::browser_state::SessionMaterial>,
) {
    for (partition, material) in materials {
        if let Some(cookie) = material.cookie {
            config.session_cookies.insert(partition.clone(), cookie);
        }
        if let Some(user_agent) = material.user_agent {
            config.session_user_agents.insert(partition, user_agent);
        }
    }
}

/// The stored credentials of one storage root.
///
/// A document that cannot be read is reported instead of being taken for "nothing is
/// configured", because a source would then claim it needs a key that is stored.
fn stored_settings(root: &Path) -> Result<SearchSettings, ResourceDispatchError> {
    resource_search_settings::load(root).map_err(settings_failure)
}

fn settings_failure(error: resource_search_settings::SettingsError) -> ResourceDispatchError {
    ResourceDispatchError::new(error.code, error.message)
}

/// The storage root a settings call reads and writes.
fn settings_root(session: &ResourceSession) -> Result<&Path, ResourceDispatchError> {
    session.storage_root().ok_or_else(|| {
        ResourceDispatchError::new(
            error_codes::MISSING_STORAGE_ROOT,
            "the stored search credentials are <storageRoot>/browser/search-settings.json, \
             so the request needs a storageRoot",
        )
    })
}

/// Reports which search credentials are configured.
///
/// Only the boolean flags and the site address are reported: the token and the API key
/// never leave Rust, so no response document can carry one.
fn search_config_read(session: &ResourceSession) -> Result<Value, ResourceDispatchError> {
    Ok(stored_settings(settings_root(session)?)?.redacted())
}

/// Stores the search credentials of the request and reports the stored document.
///
/// The stored credentials change the cache identity of every search answer, so a
/// successful update moves the generation on and drops the cached answers.
fn search_config_update(
    request: &ResourceRequest,
    session: &ResourceSession,
) -> Result<Value, ResourceDispatchError> {
    let root = settings_root(session)?;
    let stored = resource_search_settings::update(root, request.arguments_object())
        .map_err(settings_failure)?;
    resource_search_settings::bump_generation();
    crate::resource_search::jobs::clear_cache();
    Ok(stored)
}

/// Resolves one download URL and hands it to the browser download queue.
fn search_download(
    request: &ResourceRequest,
    session: &ResourceSession,
) -> Result<Value, ResourceDispatchError> {
    let source = request.required_string_argument("sourceId")?;
    let url = request.required_string_argument("url")?;
    let config = authenticated_search_config(request, session)?;
    let context = crate::resource_search::context::SearchContext::new(default_transport(), &config);
    let resolved = crate::resource_search::direct_download::resolve(&source, &url, &context)
        .map_err(|error| ResourceDispatchError::new(error.code, error.message))?;
    let mut arguments = json!({
        "url":resolved.url,"fileName":resolved.file_name,"title":resolved.title,
        "referrer":resolved.referrer,"contentLength":resolved.content_length
    });
    if let Some(import_title) = request.string_argument("importTitle")? {
        arguments["importTitle"] = json!(import_title);
    }
    if let Some(partition) = resolved.partition {
        arguments["partition"] = json!(partition);
    }
    crate::browser_state::dispatch_operation("download.enqueue", &arguments, session.storage_root())
        .map_err(|error| ResourceDispatchError::new(error.code, error.message))
}

/// Starts one progressive job for one query and every alias of it.
///
/// The aliases share one job, so a detail screen that knows three names of one title
/// polls one progress and the sources that repeat a hit are merged. The job answers as
/// soon as each source has finished, so the fast sites are visible while the slow ones
/// are still running.
///
/// `aggregateTitle` folds the two opt-in SearchGal aggregate endpoints into the
/// default sweep and calls each one once with that main title, while direct
/// adapters keep their query/alias flow. Explicit `sources` stay exact. A
/// non-empty `aggregateTitle` must equal the query or one of its aliases.
fn search_start(
    request: &ResourceRequest,
    session: &ResourceSession,
) -> Result<Value, ResourceDispatchError> {
    let queries = search_queries(request)?;
    let sources = request.string_array_argument("sources")?;
    let aggregate_title = request
        .string_argument("aggregateTitle")?
        .map(|title| title.trim().to_string())
        .filter(|title| !title.is_empty());
    if let Some(title) = aggregate_title.as_deref() {
        if !queries.iter().any(|query| query == title) {
            return Err(ResourceDispatchError::invalid_request(
                "aggregateTitle must equal the query or one of its aliases",
            ));
        }
    }
    let config = authenticated_search_config(request, session)?;
    let max_parallel = search_parallel(request, &config)?;
    let job_id = crate::resource_search::jobs::start(
        &queries,
        sources.as_deref(),
        aggregate_title.as_deref(),
        config,
        max_parallel,
    );
    Ok(json!({ "jobId": job_id, "queries": queries }))
}

fn search_parallel(
    request: &ResourceRequest,
    config: &SearchConfig,
) -> Result<usize, ResourceDispatchError> {
    let count = request
        .usize_argument("maxParallel")?
        .unwrap_or(config.max_parallel);
    if !(1..=crate::resource_search::MAX_PARALLEL).contains(&count) {
        return Err(ResourceDispatchError::invalid_request(
            "maxParallel must be an integer between 1 and 64",
        ));
    }
    Ok(count)
}

/// The aliases one started job sweeps, the requested query first.
///
/// A blank alias is dropped and a repeated one is kept once, so a caller may send the
/// display name and every known alternate title without thinking about it.
fn search_queries(request: &ResourceRequest) -> Result<Vec<String>, ResourceDispatchError> {
    let mut queries: Vec<String> = Vec::new();
    for candidate in request.string_argument("query")?.into_iter().chain(
        request
            .string_array_argument("aliases")?
            .unwrap_or_default(),
    ) {
        let candidate = candidate.trim();
        if !candidate.is_empty() && !queries.iter().any(|kept| kept == candidate) {
            queries.push(candidate.to_string());
        }
    }
    if queries.is_empty() {
        return Err(ResourceDispatchError::invalid_request(
            "search.start needs a query or at least one alias",
        ));
    }
    Ok(queries)
}

/// Reads one started job. Only finished sources are reported, so a caller sees each
/// source as soon as it answers.
fn search_poll(request: &ResourceRequest) -> Result<Value, ResourceDispatchError> {
    let job_id = search_job_id(request)?;
    match crate::resource_search::jobs::poll(job_id) {
        Some(snapshot) => serde_json::to_value(snapshot)
            .map_err(|error| ResourceDispatchError::failed(error.to_string())),
        None => Err(job_not_found(job_id)),
    }
}

/// What one `search.cancel` or `search.release` does to a job.
enum SearchJobControl {
    Cancel,
    Release,
}

/// Stops or forgets one job. A job that already ended is still cancelled or released.
fn search_job_control(
    request: &ResourceRequest,
    control: SearchJobControl,
) -> Result<Value, ResourceDispatchError> {
    let job_id = search_job_id(request)?;
    let known = match control {
        SearchJobControl::Cancel => crate::resource_search::jobs::cancel(job_id),
        SearchJobControl::Release => crate::resource_search::jobs::release(job_id),
    };
    if !known {
        return Err(job_not_found(job_id));
    }
    Ok(json!({ "jobId": job_id }))
}

fn search_job_id(request: &ResourceRequest) -> Result<u64, ResourceDispatchError> {
    request
        .usize_argument("jobId")?
        .map(|id| id as u64)
        .ok_or_else(|| ResourceDispatchError::invalid_request("the request needs a numeric jobId"))
}

fn job_not_found(job_id: u64) -> ResourceDispatchError {
    ResourceDispatchError::new(
        error_codes::JOB_NOT_FOUND,
        format!("no search job carries the id {job_id}"),
    )
}

const CATALOG_OPERATIONS: &[&str] = &[
    "providers",
    "list",
    "detail",
    "characters",
    "guides",
    "guide",
    "guideWorks",
];

/// Adapts the `resource_catalog` Rust API to `catalog.*`.
struct CatalogDomain;

static CATALOG_DOMAIN: CatalogDomain = CatalogDomain;

impl ResourceDomain for CatalogDomain {
    fn namespace(&self) -> &'static str {
        "catalog"
    }

    fn operations(&self) -> &'static [&'static str] {
        CATALOG_OPERATIONS
    }

    fn call(
        &self,
        operation: &str,
        request: &ResourceRequest,
        _session: &ResourceSession,
    ) -> Result<Value, ResourceDispatchError> {
        let transport = default_transport();
        match operation {
            "providers" => Ok(crate::resource_catalog::providers_json()),
            "list" => {
                let parsed = crate::resource_catalog::parse_list(request.arguments_object())
                    .map_err(catalog_failure)?;
                let page =
                    crate::resource_catalog::list(&parsed, transport).map_err(catalog_failure)?;
                serde_json::to_value(page)
                    .map_err(|error| ResourceDispatchError::failed(error.to_string()))
            }
            "detail" => {
                let parsed =
                    crate::resource_catalog::DetailRequest::parse(request.arguments_object())
                        .map_err(catalog_failure)?;
                let record =
                    crate::resource_catalog::detail(&parsed, transport).map_err(catalog_failure)?;
                serde_json::to_value(record)
                    .map_err(|error| ResourceDispatchError::failed(error.to_string()))
            }
            "characters" | "guides" | "guide" => {
                let args = request.arguments_object();
                let key = if operation == "guide" { "id" } else { "workId" };
                let id = args
                    .get(key)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| {
                        catalog_failure(crate::resource_catalog::CatalogError::new(
                            crate::resource_catalog::types::codes::INVALID_ARGUMENT,
                            format!("缺少 {key} 参数"),
                        ))
                    })?;
                let result = match operation {
                    "characters" => crate::resource_catalog::nextmoe::characters(id, transport),
                    "guides" => crate::resource_catalog::nextmoe::guides(
                        id,
                        args.get("limit")
                            .and_then(Value::as_u64)
                            .map(|v| v.min(100) as u32),
                        args.get("cursor").and_then(Value::as_str),
                        transport,
                    ),
                    _ => crate::resource_catalog::nextmoe::guide(id, transport),
                };
                result.map_err(catalog_failure)
            }
            "guideWorks" => {
                let args = request.arguments_object();
                let page = crate::resource_catalog::nextmoe::guide_works(
                    args.get("limit")
                        .and_then(Value::as_u64)
                        .map(|value| value.min(100) as u32),
                    args.get("cursor").and_then(Value::as_str),
                    transport,
                )
                .map_err(catalog_failure)?;
                serde_json::to_value(page)
                    .map_err(|error| ResourceDispatchError::failed(error.to_string()))
            }
            other => Err(ResourceDispatchError::unsupported_method(format!(
                "catalog.{other} is not an operation; catalog answers {}",
                CATALOG_OPERATIONS.join(", ")
            ))),
        }
    }
}

/// Lifts a catalogue failure into the dispatch envelope, keeping its machine code.
///
/// The dispatch envelope is the client's single error channel, so an argument fault or
/// an upstream fault arrives under the catalogue's own code
/// (`invalid_argument`, `unknown_provider`, `upstream_status`, ...) instead of being
/// flattened into one code.
fn catalog_failure(error: crate::resource_catalog::CatalogError) -> ResourceDispatchError {
    ResourceDispatchError::new(error.code, error.message)
}

/// Adapts the `browser_state` Rust API to `browser.*`.
///
/// The browser engine owns its Rust API, its operation table and its own failure
/// codes. This adapter only routes to it and lifts a failure into the dispatch
/// envelope, so the browser history, the private session store and the download
/// engine are reached through the one resource ABI instead of an export of their own.
struct BrowserDomain;

static BROWSER_DOMAIN: BrowserDomain = BrowserDomain;

impl ResourceDomain for BrowserDomain {
    fn namespace(&self) -> &'static str {
        crate::browser_state::DISPATCH_NAMESPACE
    }

    fn operations(&self) -> &'static [&'static str] {
        crate::browser_state::OPERATIONS
    }

    fn call(
        &self,
        operation: &str,
        request: &ResourceRequest,
        session: &ResourceSession,
    ) -> Result<Value, ResourceDispatchError> {
        // `storageRoot` travels on the central request, so the engine reads the root
        // off the same field every other domain reads it from.
        let outcome = crate::browser_state::dispatch_operation(
            operation,
            request.arguments(),
            session.storage_root(),
        )
        .map_err(|error| ResourceDispatchError::new(error.code, error.message));
        if outcome.is_ok() && changes_browser_session(operation) {
            // A cached answer was fetched under the previous credentials, so a login or
            // a logout moves the search generation on and drops the cache; otherwise the
            // new session never shows up and the old answers stay reachable.
            resource_search_settings::bump_generation();
            crate::resource_search::jobs::clear_cache();
        }
        outcome
    }
}

/// Whether one browser operation changed the stored private session material.
///
/// `session.status` only reads, so it leaves the cache alone.
fn changes_browser_session(operation: &str) -> bool {
    operation.starts_with("session.") && operation != "session.status"
}

/// Every domain wired into this build.
///
/// This is the single integration point: a new domain module adds one entry here,
/// and no ABI export has to change.
fn builtin_domains() -> Vec<&'static dyn ResourceDomain> {
    vec![
        &SEARCH_DOMAIN as &'static dyn ResourceDomain,
        &CATALOG_DOMAIN as &'static dyn ResourceDomain,
        &BROWSER_DOMAIN as &'static dyn ResourceDomain,
    ]
}

fn domains() -> &'static [&'static dyn ResourceDomain] {
    static DOMAINS: OnceLock<Vec<&'static dyn ResourceDomain>> = OnceLock::new();
    DOMAINS.get_or_init(builtin_domains)
}

fn registered_namespaces() -> String {
    let names: Vec<&str> = domains().iter().map(|domain| domain.namespace()).collect();
    if names.is_empty() {
        return "<none>".to_string();
    }
    names.join(", ")
}

fn capabilities(session: &ResourceSession) -> Value {
    let namespaces: Vec<Value> = domains()
        .iter()
        .map(|domain| {
            json!({
                "namespace": domain.namespace(),
                "operations": domain.operations(),
            })
        })
        .collect();
    json!({
        "schema": RESOURCES_DISPATCH_SCHEMA,
        "namespaces": namespaces,
        "http_transport": HTTP_TRANSPORT_ID,
        "storage_root": session
            .storage_root()
            .map(|root| root.to_string_lossy().into_owned()),
    })
}

/// `resources.*` is answered by the dispatcher itself.
fn dispatch_host_operation(
    operation: &str,
    session: &ResourceSession,
) -> Result<Value, ResourceDispatchError> {
    match operation {
        "capabilities" => Ok(capabilities(session)),
        other => Err(ResourceDispatchError::unsupported_method(format!(
            "resources.{other} is not an operation; resources answers capabilities"
        ))),
    }
}

fn run(request: &ResourceRequest) -> Result<Value, ResourceDispatchError> {
    let session = ResourceSession::new(request.storage_root().map(Path::to_path_buf));
    if request.namespace() == "resources" {
        return dispatch_host_operation(request.operation(), &session);
    }
    let Some(domain) = domains()
        .iter()
        .copied()
        .find(|domain| domain.namespace() == request.namespace())
    else {
        return Err(ResourceDispatchError::unsupported_method(format!(
            "unknown resource namespace {:?}; registered namespaces: {}",
            request.namespace(),
            registered_namespaces()
        )));
    };
    if !domain
        .operations()
        .iter()
        .any(|operation| *operation == request.operation())
    {
        return Err(ResourceDispatchError::unsupported_method(format!(
            "{}.{} is not an operation; {} answers {}",
            domain.namespace(),
            request.operation(),
            domain.namespace(),
            domain.operations().join(", ")
        )));
    }
    domain.call(request.operation(), request, &session)
}

fn render(outcome: Result<Value, ResourceDispatchError>) -> String {
    let envelope = match outcome {
        Ok(result) => json!({ "ok": true, "result": result, "error": Value::Null }),
        Err(error) => json!({
            "ok": false,
            "result": Value::Null,
            "error": { "code": error.code, "message": error.message },
        }),
    };
    serde_json::to_string(&envelope).expect("resource dispatch envelope serializes")
}

/// Answers one request document with one response document.
///
/// The response always carries `ok`, `result` and `error`, so a caller never has to
/// probe for a missing key.
pub fn dispatch_json(request_json: &str) -> String {
    let outcome = match serde_json::from_str::<RequestEnvelope>(request_json) {
        Ok(envelope) => ResourceRequest::from_envelope(envelope).and_then(|request| run(&request)),
        Err(error) => Err(ResourceDispatchError::invalid_json(format!(
            "request is not a resource dispatch envelope: {error}"
        ))),
    };
    render(outcome)
}

/// One request, one response. The returned buffer is owned by Rust.
///
/// # Safety
///
/// `input` must be null or point to a NUL-terminated byte string that stays valid
/// for the duration of this call. The returned pointer must be released exactly once
/// with [`gamelaucher_resources_free_json`]; it must not be passed to `free()`, and
/// its bytes must not be modified.
#[no_mangle]
pub unsafe extern "C" fn gamelaucher_resources_request_json(input: *const c_char) -> *mut c_char {
    let request = if input.is_null() {
        String::new()
    } else {
        CStr::from_ptr(input).to_string_lossy().into_owned()
    };
    CString::new(dispatch_json(&request))
        .expect("a resource dispatch response never contains an interior NUL")
        .into_raw()
}

/// Releases a response produced by [`gamelaucher_resources_request_json`].
///
/// # Safety
///
/// `pointer` must be null or a pointer returned by
/// [`gamelaucher_resources_request_json`] that has not been freed yet. Freeing the
/// same pointer twice is undefined behaviour, matching the `CString` ownership
/// contract in the Rust standard library. A null pointer is ignored, matching C's
/// own `free(NULL)`.
#[no_mangle]
pub unsafe extern "C" fn gamelaucher_resources_free_json(pointer: *mut c_char) {
    if pointer.is_null() {
        return;
    }
    drop(CString::from_raw(pointer));
}

/// Exit code of a probe run that answered with `ok: true`.
pub const PROBE_OK: i32 = 0;
/// Exit code of a probe run with a usage error.
pub const PROBE_USAGE: i32 = 2;
/// Exit code of a probe run that answered with `ok: false`.
pub const PROBE_FAILED: i32 = 3;

const PROBE_USAGE_TEXT: &str = "\
resource dispatch probe
  cargo run --release --example resources_probe -- <options>

  --method         dispatch method, for example search.query
  --arguments      JSON object merged into the request arguments
  --request-file   reads the whole request document from a JSON file
  --storage-root   launcher resource storage root
  --query          sets arguments.query
  --source         appends one id to arguments.sources (repeatable)
  --source-id      sets arguments.sourceId, for one source run
  --methods        prints resources.capabilities

One source at a time:
  --method search.source --source-id searchgal.ggbases --query <text>
  --method search.query  --query <text> --source searchgal.ggbases

The catalogue:
  --method catalog.providers
  --method catalog.list --arguments {\"provider\":\"vndb\",\"query\":\"<text>\"}
  --method catalog.detail --arguments {\"provider\":\"vndb\",\"id\":\"v<id>\"}

--request-file reads the document verbatim and cannot be combined with the other
request options.

The probe prints the response document the Flutter ABI receives and never echoes
the request document or the request file, so a request file that carries cookies
or a token stays local.";

fn probe_value(argv: &[String], index: usize, flag: &str) -> Result<String, String> {
    argv.get(index + 1)
        .cloned()
        .ok_or_else(|| format!("{flag} needs a value"))
}

fn build_probe_request(argv: &[String]) -> Result<String, String> {
    let mut method: Option<String> = None;
    let mut arguments = serde_json::Map::new();
    let mut storage_root: Option<String> = None;
    let mut sources: Vec<Value> = Vec::new();
    let mut request_file: Option<String> = None;

    let mut index = 0;
    while index < argv.len() {
        let flag = argv[index].as_str();
        match flag {
            "--methods" => {
                method = Some("resources.capabilities".to_string());
                index += 1;
            }
            "--method" => {
                method = Some(probe_value(argv, index, flag)?);
                index += 2;
            }
            "--arguments" => {
                let raw = probe_value(argv, index, flag)?;
                let parsed: Value = serde_json::from_str(&raw)
                    .map_err(|error| format!("--arguments is not JSON: {error}"))?;
                let Some(object) = parsed.as_object() else {
                    return Err("--arguments must be a JSON object".to_string());
                };
                for (key, value) in object {
                    arguments.insert(key.clone(), value.clone());
                }
                index += 2;
            }
            "--storage-root" => {
                storage_root = Some(probe_value(argv, index, flag)?);
                index += 2;
            }
            "--source" => {
                sources.push(Value::String(probe_value(argv, index, flag)?));
                index += 2;
            }
            "--source-id" => {
                arguments.insert(
                    "sourceId".to_string(),
                    Value::String(probe_value(argv, index, flag)?),
                );
                index += 2;
            }
            "--query" => {
                arguments.insert(
                    "query".to_string(),
                    Value::String(probe_value(argv, index, flag)?),
                );
                index += 2;
            }
            "--request-file" => {
                request_file = Some(probe_value(argv, index, flag)?);
                index += 2;
            }
            other => return Err(format!("unknown probe option {other}")),
        }
    }

    if let Some(path) = request_file {
        if method.is_some()
            || !arguments.is_empty()
            || storage_root.is_some()
            || !sources.is_empty()
        {
            return Err(
                "--request-file cannot be combined with --method, --arguments, --query, \
                 --source, --source-id, --storage-root or --methods"
                    .to_string(),
            );
        }
        return std::fs::read_to_string(&path)
            .map_err(|error| format!("--request-file {path} could not be read: {error}"));
    }

    let Some(method) = method else {
        return Err("--method is required".to_string());
    };
    if !sources.is_empty() {
        arguments.insert("sources".to_string(), Value::Array(sources));
    }

    let mut request = serde_json::Map::new();
    request.insert("method".to_string(), Value::String(method));
    request.insert("arguments".to_string(), Value::Object(arguments));
    if let Some(root) = storage_root {
        request.insert("storageRoot".to_string(), Value::String(root));
    }
    serde_json::to_string(&Value::Object(request))
        .map_err(|error| format!("probe request could not be encoded: {error}"))
}

/// Command line entry of the dispatch probe.
///
/// It sends exactly one request through [`dispatch_json`], the same path the ABI
/// uses, so a probe result is evidence about the shipped method rather than about a
/// second code path.
pub fn probe_main(argv: &[String], stdout: &mut dyn Write, stderr: &mut dyn Write) -> i32 {
    if argv.iter().any(|flag| flag == "--help" || flag == "-h") {
        let _ = writeln!(stdout, "{PROBE_USAGE_TEXT}");
        return PROBE_OK;
    }
    let request = match build_probe_request(argv) {
        Ok(request) => request,
        Err(message) => {
            let _ = writeln!(stderr, "{message}\n\n{PROBE_USAGE_TEXT}");
            return PROBE_USAGE;
        }
    };
    let response = dispatch_json(&request);
    let _ = writeln!(stdout, "{response}");
    if probe_response_ok(&response) {
        PROBE_OK
    } else {
        PROBE_FAILED
    }
}

fn probe_response_ok(response: &str) -> bool {
    serde_json::from_str::<Value>(response)
        .ok()
        .and_then(|value| value.get("ok").and_then(Value::as_bool))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configurable_parallel_uses_saved_settings_and_explicit_request_overrides() {
        let root = temp_root("parallel-dispatch");
        let session = ResourceSession::new(Some(root.clone()));
        resource_search_settings::update(
            &root,
            &serde_json::from_value(json!({"maxParallel":3})).unwrap(),
        )
        .unwrap();
        for (arguments, expected) in [(json!({}), 3), (json!({"maxParallel":24}), 24)] {
            let request = ResourceRequest::from_envelope(RequestEnvelope {
                method: "search.start".into(),
                arguments,
                storage_root: Some(root.to_string_lossy().into_owned()),
            })
            .unwrap();
            let config = search_config(&request, &session).unwrap();
            assert_eq!(search_parallel(&request, &config).unwrap(), expected);
        }
        let read = response(&rooted(&root, "search.config.read", json!({})));
        assert_eq!(read["result"]["maxParallel"], 3);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn openlist_download_routes_to_origin_checked_native_resolution() {
        let _lock = crate::browser_state::tests::exclusive();
        let root = temp_root("openlist-download");
        let value = response(&rooted(
            &root,
            "search.download",
            json!({
                "sourceId":"searchgal.wei-zhi-yunpan","url":"https://another.invalid/game.7z"
            }),
        ));
        assert_eq!(value["error"]["code"], "invalid_resource_url");
    }

    fn response(request: &str) -> Value {
        serde_json::from_str(&dispatch_json(request)).expect("response is JSON")
    }

    /// One request document for one storage root.
    fn rooted(root: &Path, method: &str, arguments: Value) -> String {
        json!({
            "method": method,
            "arguments": arguments,
            "storageRoot": root.to_string_lossy(),
        })
        .to_string()
    }

    /// An empty temporary storage root for one test.
    fn temp_root(tag: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("gamelaucher-dispatch-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    #[test]
    fn every_response_carries_ok_result_and_error() {
        let value = response(r#"{"method":"resources.capabilities"}"#);
        assert_eq!(value.get("ok").and_then(Value::as_bool), Some(true));
        assert!(value.get("result").is_some());
        assert!(value.get("error").is_some_and(Value::is_null));

        let value = response(r#"{"method":"nope.query"}"#);
        assert_eq!(value.get("ok").and_then(Value::as_bool), Some(false));
        assert!(value.get("result").is_some_and(Value::is_null));
        assert_eq!(
            value["error"]["code"].as_str(),
            Some(error_codes::UNSUPPORTED_METHOD)
        );
    }

    #[test]
    fn capabilities_lists_every_registered_namespace() {
        let value =
            response(r#"{"method":"resources.capabilities","storageRoot":"/tmp/resources"}"#);
        assert_eq!(
            value["result"]["schema"].as_str(),
            Some(RESOURCES_DISPATCH_SCHEMA)
        );
        assert_eq!(
            value["result"]["storage_root"].as_str(),
            Some("/tmp/resources")
        );
        assert_eq!(
            value["result"]["namespaces"][0]["namespace"].as_str(),
            Some("search")
        );
        assert_eq!(
            value["result"]["namespaces"][1]["namespace"].as_str(),
            Some("catalog")
        );
        assert_eq!(
            value["result"]["namespaces"][2]["namespace"].as_str(),
            Some("browser")
        );
    }

    #[test]
    fn the_browser_namespace_answers_through_the_one_abi() {
        let value = response(r#"{"method":"resources.capabilities"}"#);
        let browser = value["result"]["namespaces"]
            .as_array()
            .expect("namespaces is an array")
            .iter()
            .find(|entry| entry["namespace"].as_str() == Some("browser"))
            .expect("the browser namespace is registered");
        assert!(
            browser["operations"]
                .as_array()
                .is_some_and(|operations| operations
                    .iter()
                    .any(|name| name.as_str() == Some("download.enqueue"))),
            "{browser}"
        );

        // The engine reads the root off the central request, so a call without one is
        // refused in the browser engine's own machine code.
        let value = response(r#"{"method":"browser.state.snapshot","arguments":{}}"#);
        assert_eq!(value["ok"].as_bool(), Some(false));
        assert_eq!(
            value["error"]["code"].as_str(),
            Some(crate::browser_state::error_codes::MISSING_STORAGE_ROOT)
        );

        let value = response(r#"{"method":"browser.nope"}"#);
        assert_eq!(
            value["error"]["code"].as_str(),
            Some(error_codes::UNSUPPORTED_METHOD)
        );
    }

    #[test]
    fn a_started_job_sweeps_the_query_and_every_clean_alias_once() {
        let started = response(
            r#"{"method":"search.start","arguments":{"query":"fate","aliases":["Fate/stay night","fate","   "],"sources":["nope.nope"]}}"#,
        );
        assert_eq!(started["ok"].as_bool(), Some(true), "{started}");
        assert_eq!(
            started["result"]["queries"],
            json!(["fate", "Fate/stay night"]),
            "{started}"
        );
        let job_id = started["result"]["jobId"].as_u64().expect("a job id");

        // No source carries that id, so the plan is empty and the job is readable.
        let polled = response(&format!(
            r#"{{"method":"search.poll","arguments":{{"jobId":{job_id}}}}}"#
        ));
        assert_eq!(polled["ok"].as_bool(), Some(true), "{polled}");
        assert_eq!(polled["result"]["job_id"].as_u64(), Some(job_id));
        assert_eq!(
            polled["result"]["queries"],
            json!(["fate", "Fate/stay night"]),
            "{polled}"
        );
        assert_eq!(polled["result"]["total"].as_u64(), Some(0));

        let cancelled = response(&format!(
            r#"{{"method":"search.cancel","arguments":{{"jobId":{job_id}}}}}"#
        ));
        assert_eq!(cancelled["ok"].as_bool(), Some(true), "{cancelled}");

        let released = response(&format!(
            r#"{{"method":"search.release","arguments":{{"jobId":{job_id}}}}}"#
        ));
        assert_eq!(released["ok"].as_bool(), Some(true), "{released}");

        let gone = response(&format!(
            r#"{{"method":"search.poll","arguments":{{"jobId":{job_id}}}}}"#
        ));
        assert_eq!(gone["ok"].as_bool(), Some(false));
        assert_eq!(
            gone["error"]["code"].as_str(),
            Some(error_codes::JOB_NOT_FOUND)
        );
    }

    #[test]
    fn a_job_call_names_the_missing_or_unknown_id() {
        for request in [
            r#"{"method":"search.start","arguments":{}}"#,
            r#"{"method":"search.poll","arguments":{}}"#,
        ] {
            let value = response(request);
            assert_eq!(
                value["error"]["code"].as_str(),
                Some(error_codes::INVALID_REQUEST),
                "{request}"
            );
        }

        let value = response(r#"{"method":"search.cancel","arguments":{"jobId":987654}}"#);
        assert_eq!(
            value["error"]["code"].as_str(),
            Some(error_codes::JOB_NOT_FOUND)
        );
    }

    #[test]
    fn the_session_cookie_and_its_user_agent_reach_the_search_config() {
        let mut config = SearchConfig::default();
        attach_session_materials(
            &mut config,
            BTreeMap::from([(
                "www.dlsite.com".to_string(),
                crate::browser_state::SessionMaterial {
                    cookie: Some("sessionid=abc".to_string()),
                    user_agent: Some("Agent/1".to_string()),
                    ..crate::browser_state::SessionMaterial::default()
                },
            )]),
        );
        assert_eq!(
            config
                .session_cookies
                .get("www.dlsite.com")
                .map(String::as_str),
            Some("sessionid=abc")
        );
        assert_eq!(
            config
                .session_user_agents
                .get("www.dlsite.com")
                .map(String::as_str),
            Some("Agent/1"),
            "a site that binds its cookie to the client that created it needs the agent"
        );

        // Both stay inside Rust: no result document carries either of them.
        let catalogue = crate::resource_search::sources_json(&config).to_string();
        assert!(!catalogue.contains("sessionid=abc"), "{catalogue}");
        assert!(!catalogue.contains("Agent/1"), "{catalogue}");
    }

    #[test]
    fn only_a_session_mutation_moves_the_search_generation() {
        assert!(changes_browser_session("session.update"));
        assert!(changes_browser_session("session.clear"));
        assert!(
            !changes_browser_session("session.status"),
            "reading the session must not invalidate the cache"
        );
        for untouched in ["history.upsert", "cache.put", "state.snapshot"] {
            assert!(!changes_browser_session(untouched), "{untouched}");
        }

        // A mutation that reached the engine moves the generation on, so a job that
        // swept the sites under the previous credentials is never replayed.
        let before = resource_search_settings::generation();
        assert!(resource_search_settings::bump_generation() > before);
    }

    #[test]
    fn a_stored_credential_round_trips_and_is_never_echoed() {
        let root = temp_root("settings");

        // A root that holds no document yet reports nothing configured.
        let value = response(&rooted(&root, "search.config.read", json!({})));
        assert_eq!(value["ok"].as_bool(), Some(true), "{value}");
        assert_eq!(value["result"]["configured"]["touchgalToken"], json!(false));
        assert!(value["result"]["charlotteBaseUrl"].is_null(), "{value}");

        // Without a root there is no document to read or write.
        let value = response(r#"{"method":"search.config.read","arguments":{}}"#);
        assert_eq!(
            value["error"]["code"].as_str(),
            Some(error_codes::MISSING_STORAGE_ROOT)
        );

        let value = response(&rooted(
            &root,
            "search.config.update",
            json!({
                "touchgalToken": " tgal_live_x ",
                "charlotteBaseUrl": "https://charlotte.example",
                "charlotteApiKey": "key-1",
                "jiuliacgBaseUrl": "https://jiuli.example",
                "jiuliacgApiKey": "jiuli-key-1",
            }),
        ));
        assert_eq!(value["ok"].as_bool(), Some(true), "{value}");
        assert_eq!(value["result"]["configured"]["touchgalToken"], json!(true));
        let rendered = value.to_string();
        assert!(!rendered.contains("tgal_live_x"), "{rendered}");
        assert!(!rendered.contains("key-1"), "{rendered}");
        assert!(!rendered.contains("jiuli-key-1"), "{rendered}");
        assert_eq!(
            resource_search_settings::load(&root)
                .expect("the document reads back")
                .touchgal_token
                .as_deref(),
            Some("tgal_live_x")
        );

        // A later update names one field, so the others keep their value.
        let value = response(&rooted(
            &root,
            "search.config.update",
            json!({ "charlotteApiKey": null }),
        ));
        assert_eq!(
            value["result"]["configured"]["charlotteApiKey"],
            json!(false),
            "{value}"
        );
        assert_eq!(
            value["result"]["configured"]["touchgalToken"],
            json!(true),
            "{value}"
        );
        assert_eq!(
            value["result"]["charlotteBaseUrl"],
            json!("https://charlotte.example"),
            "{value}"
        );
        assert_eq!(
            value["result"]["jiuliacgBaseUrl"],
            json!("https://jiuli.example"),
            "{value}"
        );

        let value = response(&rooted(
            &root,
            "search.config.update",
            json!({ "touchgalToken": 7 }),
        ));
        assert_eq!(
            value["error"]["code"].as_str(),
            Some(error_codes::INVALID_REQUEST),
            "{value}"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_search_uses_the_stored_credential_unless_the_request_carries_one() {
        let root = temp_root("merge");
        resource_search_settings::save(
            &root,
            &SearchSettings {
                touchgal_token: Some("stored-token".to_string()),
                charlotte_base_url: Some("https://charlotte.example".to_string()),
                charlotte_api_key: Some("stored-key".to_string()),
                jiuliacg_base_url: Some("https://jiuli.example".to_string()),
                jiuliacg_api_key: Some("stored-jiuli-key".to_string()),
                ..SearchSettings::default()
            },
        )
        .expect("the document is written");
        let session = ResourceSession::new(Some(root.clone()));

        let request = ResourceRequest::from_envelope(RequestEnvelope {
            method: "search.sources".to_string(),
            arguments: json!({}),
            storage_root: Some(root.to_string_lossy().into_owned()),
        })
        .expect("the request decodes");
        let config = search_config(&request, &session).expect("the configuration builds");
        assert_eq!(config.touchgal_api_token.as_deref(), Some("stored-token"));
        assert_eq!(
            config.charlotte_base_url.as_deref(),
            Some("https://charlotte.example")
        );
        assert_eq!(config.charlotte_api_key.as_deref(), Some("stored-key"));
        assert_eq!(
            config.jiuliacg_base_url.as_deref(),
            Some("https://jiuli.example")
        );
        assert_eq!(
            config.jiuliacg_api_key.as_deref(),
            Some("stored-jiuli-key")
        );
        assert_eq!(
            config.local_index_dirs,
            vec![root.join(LOCAL_INDEX_DIRECTORY)],
            "the settings do not replace the default index directory"
        );

        let request = ResourceRequest::from_envelope(RequestEnvelope {
            method: "search.sources".to_string(),
            arguments: json!({ "touchgalToken": "request-token" }),
            storage_root: Some(root.to_string_lossy().into_owned()),
        })
        .expect("the request decodes");
        let config = search_config(&request, &session).expect("the configuration builds");
        assert_eq!(config.touchgal_api_token.as_deref(), Some("request-token"));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn malformed_requests_are_rejected_with_a_machine_code() {
        for (request, code) in [
            ("not json", error_codes::INVALID_JSON),
            ("{}", error_codes::INVALID_JSON),
            (r#"{"method":"search"}"#, error_codes::INVALID_REQUEST),
            (
                r#"{"method":"search.query","arguments":[]}"#,
                error_codes::INVALID_REQUEST,
            ),
            (
                r#"{"method":"search.nope"}"#,
                error_codes::UNSUPPORTED_METHOD,
            ),
        ] {
            let value = response(request);
            assert_eq!(value["error"]["code"].as_str(), Some(code), "{request}");
        }
    }

    #[test]
    fn a_search_without_a_query_names_the_missing_argument() {
        let value = response(r#"{"method":"search.query","arguments":{}}"#);
        assert_eq!(
            value["error"]["code"].as_str(),
            Some(error_codes::INVALID_REQUEST)
        );
        assert!(
            value["error"]["message"]
                .as_str()
                .is_some_and(|message| message.contains("query")),
            "{value}"
        );
    }

    #[test]
    fn the_source_catalog_answers_without_a_storage_root() {
        let value = response(r#"{"method":"search.sources","arguments":{}}"#);
        assert_eq!(value["ok"].as_bool(), Some(true));
        assert!(value["result"]["sources"].is_array(), "{value}");
    }

    #[test]
    fn the_catalogue_lists_providers_and_reports_argument_failures() {
        let value = response(r#"{"method":"catalog.providers"}"#);
        assert_eq!(value["ok"].as_bool(), Some(true));
        assert_eq!(
            value["result"]["schema"].as_str(),
            Some(crate::resource_catalog::types::CATALOG_SCHEMA)
        );
        assert_eq!(
            value["result"]["providers"][0]["id"].as_str(),
            Some("vndb"),
            "{value}"
        );

        let value = response(r#"{"method":"catalog.list","arguments":{}}"#);
        assert_eq!(value["ok"].as_bool(), Some(false));
        assert_eq!(
            value["error"]["code"].as_str(),
            Some(crate::resource_catalog::types::codes::INVALID_ARGUMENT)
        );

        let value = response(r#"{"method":"catalog.detail","arguments":{}}"#);
        assert_eq!(value["ok"].as_bool(), Some(false));
    }

    #[test]
    fn probe_answers_a_catalogue_request() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let code = probe_main(
            &["--method".to_string(), "catalog.providers".to_string()],
            &mut stdout,
            &mut stderr,
        );
        assert_eq!(code, PROBE_OK, "{}", String::from_utf8_lossy(&stderr));
        let printed: Value = serde_json::from_slice(&stdout).expect("probe prints JSON");
        assert_eq!(
            printed["result"]["providers"].as_array().map(Vec::len),
            Some(3)
        );
    }

    #[test]
    fn probe_reports_usage_and_runs_a_real_request() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        assert_eq!(
            probe_main(&["--nope".to_string()], &mut stdout, &mut stderr),
            PROBE_USAGE
        );
        assert!(String::from_utf8_lossy(&stderr).contains("--method"));

        let mut stdout = Vec::new();
        let code = probe_main(&["--methods".to_string()], &mut stdout, &mut stderr);
        assert_eq!(code, PROBE_OK);
        let printed: Value = serde_json::from_slice(&stdout).expect("probe prints JSON");
        assert_eq!(printed["ok"].as_bool(), Some(true));
        assert_eq!(
            printed["result"]["schema"].as_str(),
            Some(RESOURCES_DISPATCH_SCHEMA)
        );
    }

    #[test]
    fn the_abi_hands_back_one_owned_buffer() {
        let request = CString::new(r#"{"method":"resources.capabilities"}"#).expect("request");
        unsafe {
            let pointer = gamelaucher_resources_request_json(request.as_ptr());
            assert!(!pointer.is_null());
            let text = CStr::from_ptr(pointer).to_str().expect("utf-8 response");
            assert_eq!(
                serde_json::from_str::<Value>(text).expect("json")["ok"].as_bool(),
                Some(true)
            );
            gamelaucher_resources_free_json(pointer);
        }
    }

    #[test]
    fn probe_runs_one_source_at_a_time() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let code = probe_main(
            &[
                "--method".to_string(),
                "search.source".to_string(),
                "--source-id".to_string(),
                "searchgal.definitely-not-a-source".to_string(),
                "--query".to_string(),
                "sakura".to_string(),
            ],
            &mut stdout,
            &mut stderr,
        );
        assert_eq!(code, PROBE_OK, "{}", String::from_utf8_lossy(&stderr));
        let printed: Value = serde_json::from_slice(&stdout).expect("probe prints JSON");
        assert_eq!(printed["result"]["source_id"].as_str(), Some("unknown"));
        assert_eq!(
            printed["result"]["error_code"].as_str(),
            Some("unknown_source")
        );
    }

    #[test]
    fn probe_reads_a_request_file_without_echoing_it() {
        let path = std::env::temp_dir().join(format!(
            "gamelaucher-resources-probe-{}.json",
            std::process::id()
        ));
        let document =
            r#"{"method":"resources.capabilities","arguments":{"cookie":"probe-secret-cookie"}}"#;
        std::fs::write(&path, document).expect("request file is writable");
        let path_text = path.to_string_lossy().into_owned();

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let code = probe_main(
            &["--request-file".to_string(), path_text.clone()],
            &mut stdout,
            &mut stderr,
        );
        let printed = String::from_utf8_lossy(&stdout).into_owned();
        assert_eq!(code, PROBE_OK, "{printed}");
        assert_eq!(
            serde_json::from_str::<Value>(&printed).expect("json")["ok"].as_bool(),
            Some(true)
        );
        assert!(
            !printed.contains("probe-secret-cookie"),
            "the probe must not echo the request document"
        );

        let mut stdout = Vec::new();
        assert_eq!(
            probe_main(
                &[
                    "--request-file".to_string(),
                    path_text,
                    "--method".to_string(),
                    "search.query".to_string(),
                ],
                &mut stdout,
                &mut stderr,
            ),
            PROBE_USAGE
        );
        std::fs::remove_file(&path).expect("request file is removable");
    }

    #[test]
    fn search_download_enqueues_and_completes_file_download_through_browser_queue() {
        let _lock = crate::browser_state::tests::exclusive();
        use crate::resource_search::sources::{
            dynamic::unregister, register_dynamic_source, DynamicSource, DynamicSourceDescriptor,
        };
        use crate::resource_search::types::{SourceKind, SourceProtocol, SourceState};
        use std::io::{BufRead, BufReader, Read, Write};
        use std::net::TcpListener;
        use std::sync::Arc;
        use std::time::{Duration, Instant};

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local tcp listener");
        let port = listener.local_addr().unwrap().port();
        let payload = b"Hello OpenList Download Test Bytes!";

        let server_handle = std::thread::spawn(move || {
            for _ in 0..2 {
                if let Ok((mut stream, _)) = listener.accept() {
                    // Read the complete request before closing the response.
                    // Closing with unread POST bytes can reset the Windows TCP
                    // connection instead of delivering the fixture response.
                    let req = {
                        let mut reader = BufReader::new(&mut stream);
                        let mut request = String::new();
                        reader.read_line(&mut request).unwrap();
                        let mut length = 0;
                        loop {
                            let mut header = String::new();
                            reader.read_line(&mut header).unwrap();
                            if header == "\r\n" {
                                break;
                            }
                            if let Some(value) =
                                header.to_ascii_lowercase().strip_prefix("content-length:")
                            {
                                length = value.trim().parse::<usize>().unwrap();
                            }
                        }
                        reader.read_exact(&mut vec![0; length]).unwrap();
                        request
                    };
                    if req.starts_with("POST /openlist/api/fs/get") {
                        let body = format!(
                            "{{\"code\":200,\"data\":{{\"name\":\"test_game.7z\",\"is_dir\":false,\"size\":{},\"raw_url\":\"https://download.invalid/file/test_game.7z\",\"sign\":\"fixture-sign\"}}}}",
                            payload.len()
                        );
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    } else if req
                        .starts_with("GET /openlist/d/Games/test_game.7z?sign=fixture-sign ")
                    {
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            payload.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.write_all(payload);
                    }
                }
            }
        });

        let source_id = format!("test.openlist-download-{}", port);
        let home = format!("http://127.0.0.1:{}/openlist", port);
        register_dynamic_source(DynamicSource {
            descriptor: DynamicSourceDescriptor {
                id: source_id.clone(),
                name: "Test OpenList Download".into(),
                home: home.clone(),
                upstream_id: "test-download".into(),
                color: "blue".into(),
                tags: vec![],
                magic: false,
                kind: SourceKind::Remote,
                protocol: SourceProtocol::OpenListFs,
                state: SourceState::Enabled,
                state_reason: None,
                requires_config: false,
            },
            search: Arc::new(|_, _| unreachable!("search not called in download test")),
        })
        .unwrap();

        let root = temp_root("openlist-download-e2e");
        let dl_resp = response(&rooted(
            &root,
            "search.download",
            json!({
                "sourceId": source_id,
                "url": format!("{}/Games/test_game.7z", home),
                "importTitle": "Test Game",
            }),
        ));

        assert_eq!(
            dl_resp["ok"].as_bool(),
            Some(true),
            "search.download must succeed: {:?}",
            dl_resp
        );
        let task_id = dl_resp["result"]["id"].as_str().expect("task id exists");
        assert_eq!(
            dl_resp["result"]["importTitle"].as_str(),
            Some("Test Game"),
            "the site title must stay separate from the archive name"
        );

        let deadline = Instant::now() + Duration::from_secs(10);
        let mut finished_status = None;
        while Instant::now() < deadline {
            let status_resp = response(&rooted(
                &root,
                "browser.download.status",
                json!({ "id": task_id }),
            ));
            assert_eq!(status_resp["ok"].as_bool(), Some(true), "status must be ok");
            let state = status_resp["result"]["state"].as_str().unwrap_or("");
            if state == "succeeded" {
                finished_status = Some(status_resp);
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }

        let status_resp = finished_status.expect("download task should succeed within 10s");
        let file_path = status_resp["result"]["targetPath"]
            .as_str()
            .expect("targetPath exists in snapshot");
        let downloaded_file = std::path::Path::new(file_path);
        assert!(
            downloaded_file.exists(),
            "target downloaded file must exist at {:?}",
            downloaded_file
        );
        let content = std::fs::read(downloaded_file).expect("read downloaded file");
        assert_eq!(content, payload, "downloaded content must match payload");

        unregister(&source_id);
        server_handle
            .join()
            .expect("server thread terminates cleanly");
        crate::browser_state::shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }
}
