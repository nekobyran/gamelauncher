//! Data model for the resource index aggregation search.
//!
//! The shape of these structures is the public JSON contract of the Rust search
//! host. Names and result-colour tags mirror the upstream project
//! `Moe-Sakura/SearchGal` so that the launcher UI can present every remote
//! source exactly the way the upstream frontend does.

use serde::Serialize;

pub const RESOURCE_SEARCH_SCHEMA: &str = "gamelaucher.resource-search/v0.1";
pub const LOCAL_INDEX_SCHEMA: &str = "gamelaucher.local-resource-index/v0.1";

/// Upstream project every remote source definition is derived from.
pub const UPSTREAM_SEARCHGAL: &str = "Moe-Sakura/SearchGal";
pub const UPSTREAM_SEARCHGAL_LICENSE: &str = "AGPL-3.0";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// Remote galgame index reached over HTTP.
    Remote,
    /// Local JSON index shipped with or installed next to the launcher.
    Local,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SourceProtocol {
    /// Site search page parsed with the upstream regular expression.
    HtmlRegex,
    /// WordPress `?s=` search page parsed through the shared post-heading parser.
    WordPress,
    /// Static `search.xml` index downloaded once and filtered locally.
    XmlIndex,
    /// Structured JSON search API.
    JsonApi,
    /// OpenList / Alist `/api/fs/search` file listing.
    OpenListFs,
    /// Single static JSON index downloaded once and filtered locally.
    StaticIndex,
    /// Charlotte `/api/integration/search` endpoint, needs a site URL and key.
    CharlotteApi,
    /// TouChGal developer metadata API, needs a `tgal_live_` token.
    TouchGalApi,
    /// Local multi-view JSON index.
    LocalJsonIndex,
}

/// Whether the source is registered for searching.
///
/// Upstream disables a source when the site itself makes server side search
/// impossible. The Rust host keeps the full upstream catalogue, implements the
/// parse path for every entry, and reports the upstream reason instead of
/// silently dropping the source.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceState {
    Enabled,
    Disabled,
}

/// Static description of one search source.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct SourceDescriptor {
    /// Stable launcher id, `searchgal.<upstream id>` for remote sources.
    pub id: &'static str,
    /// File name of the upstream source implementation.
    pub upstream_id: &'static str,
    /// Display name, unchanged from upstream.
    pub name: &'static str,
    /// Result colour used by the upstream frontend.
    pub color: &'static str,
    /// Capability tags used by the upstream frontend.
    pub tags: &'static [&'static str],
    /// Upstream hint that the site needs a proxy/region change to open.
    pub magic: bool,
    pub kind: SourceKind,
    pub protocol: SourceProtocol,
    pub state: SourceState,
    /// Upstream's own reason when the source is disabled.
    pub state_reason: Option<&'static str>,
    /// Site root, used by the UI and by link checks.
    pub home: &'static str,
    /// True when the source needs a user supplied token or site URL.
    pub requires_config: bool,
    /// Source stays out of the default fan-out and only runs when the caller
    /// names its id explicitly.
    pub explicit_only: bool,
}

impl SourceDescriptor {
    pub const fn is_enabled(self) -> bool {
        matches!(self.state, SourceState::Enabled)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SearchItem {
    pub name: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_directory: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

impl SearchItem {
    pub fn new(name: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            url: url.into(),
            is_directory: None,
            tags: Vec::new(),
        }
    }

    pub fn with_tags(name: impl Into<String>, url: impl Into<String>, tags: Vec<String>) -> Self {
        Self {
            name: name.into(),
            url: url.into(),
            is_directory: None,
            tags,
        }
    }

    pub fn with_directory(mut self, is_directory: bool) -> Self {
        self.is_directory = Some(is_directory);
        self
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceOutcome {
    /// At least one item was returned.
    Ok,
    /// The site answered, but the query has no match.
    Empty,
    /// The request or the parse failed; see `error`.
    Error,
    /// The source is disabled upstream or not configured on this host.
    Skipped,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SourceSearchResult {
    pub source_id: String,
    pub name: String,
    pub outcome: SourceOutcome,
    pub count: usize,
    pub items: Vec<SearchItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Stable machine code, `None` when the search succeeded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<&'static str>,
    pub elapsed_ms: u64,
}

impl SourceSearchResult {
    pub fn ok(descriptor: SourceDescriptor, items: Vec<SearchItem>, elapsed_ms: u64) -> Self {
        let outcome = if items.is_empty() {
            SourceOutcome::Empty
        } else {
            SourceOutcome::Ok
        };
        Self {
            source_id: descriptor.id.to_string(),
            name: descriptor.name.to_string(),
            outcome,
            count: items.len(),
            items,
            error: None,
            error_code: None,
            elapsed_ms,
        }
    }

    pub fn failed(
        descriptor: SourceDescriptor,
        code: &'static str,
        error: impl Into<String>,
        elapsed_ms: u64,
    ) -> Self {
        Self {
            source_id: descriptor.id.to_string(),
            name: descriptor.name.to_string(),
            outcome: SourceOutcome::Error,
            count: 0,
            items: Vec::new(),
            error: Some(error.into()),
            error_code: Some(code),
            elapsed_ms,
        }
    }

    pub fn skipped(
        descriptor: SourceDescriptor,
        code: &'static str,
        reason: impl Into<String>,
        elapsed_ms: u64,
    ) -> Self {
        Self {
            source_id: descriptor.id.to_string(),
            name: descriptor.name.to_string(),
            outcome: SourceOutcome::Skipped,
            count: 0,
            items: Vec::new(),
            error: Some(reason.into()),
            error_code: Some(code),
            elapsed_ms,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SearchReport {
    pub schema: &'static str,
    pub query: String,
    pub total: usize,
    pub completed: usize,
    pub elapsed_ms: u64,
    pub results: Vec<SourceSearchResult>,
}

/// Machine readable error codes shared by every source implementation.
pub mod codes {
    pub const TIMEOUT: &str = "transport_timeout";
    pub const NETWORK: &str = "transport_network";
    pub const TLS: &str = "transport_tls";
    pub const BAD_STATUS: &str = "upstream_status";
    pub const CHALLENGE: &str = "upstream_challenge";
    pub const PARSE: &str = "parse_failed";
    pub const SHAPE: &str = "unexpected_payload";
    pub const DISABLED_UPSTREAM: &str = "disabled_upstream";
    pub const NEEDS_CONFIG: &str = "needs_config";
    pub const EMPTY_QUERY: &str = "empty_query";
    pub const UNKNOWN_SOURCE: &str = "unknown_source";
    pub const LOCAL_INDEX: &str = "local_index_invalid";
}
