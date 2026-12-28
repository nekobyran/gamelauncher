//! Shared execution helpers for the remote source adapters.

use crate::resource_search::context::SearchContext;
use crate::resource_search::transport::{HttpRequest, HttpResponse, TransportError};
use crate::resource_search::types::{
    codes, SearchItem, SourceDescriptor, SourceKind, SourceProtocol, SourceSearchResult,
    SourceState,
};
use std::time::Instant;

#[allow(clippy::too_many_arguments)]
pub const fn remote(
    id: &'static str,
    upstream_id: &'static str,
    name: &'static str,
    color: &'static str,
    tags: &'static [&'static str],
    magic: bool,
    protocol: SourceProtocol,
    state: SourceState,
    state_reason: Option<&'static str>,
    home: &'static str,
) -> SourceDescriptor {
    SourceDescriptor {
        id,
        upstream_id,
        name,
        color,
        tags,
        magic,
        kind: SourceKind::Remote,
        protocol,
        state,
        state_reason,
        home,
        requires_config: false,
        explicit_only: false,
    }
}

/// Keep a source out of the default fan-out; callers must name its id.
pub const fn opt_in(mut descriptor: SourceDescriptor) -> SourceDescriptor {
    descriptor.explicit_only = true;
    descriptor
}

/// Mark a source as needing a token or site address before it can answer.
pub const fn needs_user_config(mut descriptor: SourceDescriptor) -> SourceDescriptor {
    descriptor.requires_config = true;
    descriptor
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceError {
    pub code: &'static str,
    pub message: String,
}

impl SourceError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

pub type SourceOutcome<T> = Result<T, SourceError>;

pub fn bad_status(status: u16) -> SourceError {
    SourceError::new(
        codes::BAD_STATUS,
        format!("源站接口 响应异常状态码 {status}"),
    )
}

pub fn shape(message: impl Into<String>) -> SourceError {
    SourceError::new(codes::SHAPE, message)
}

pub fn parse(message: impl Into<String>) -> SourceError {
    SourceError::new(codes::PARSE, message)
}

pub fn needs_config(message: impl Into<String>) -> SourceError {
    SourceError::new(codes::NEEDS_CONFIG, message)
}

/// Send one adapter request through the shared transport, attaching the browser
/// session cookie the host holds for the request's host when there is one.
///
/// Every adapter goes through here, so a site that needs a login keeps working
/// without turning the Rust host into a second credential store: the cookie comes
/// from `SearchConfig::session_cookies` and is never persisted.
pub fn send(context: &SearchContext<'_>, request: HttpRequest) -> SourceOutcome<HttpResponse> {
    let request = context.with_session(request);
    context
        .transport
        .send(&request)
        .map_err(|error| SourceError::new(error.code.as_code(), error.message))
}

pub fn ensure_ok(response: &HttpResponse) -> SourceOutcome<()> {
    if response.is_ok() {
        return Ok(());
    }
    Err(bad_status(response.status))
}

/// Body of an HTML search page, rejecting anti-bot interstitials the same way
/// upstream does.
pub fn html_body(response: &HttpResponse) -> SourceOutcome<String> {
    crate::resource_search::html::assert_search_page(&response.body)
        .map_err(|message| SourceError::new(codes::CHALLENGE, message))?;
    Ok(response.body.clone())
}

pub fn json_body(response: &HttpResponse) -> SourceOutcome<serde_json::Value> {
    serde_json::from_str(&response.body)
        .map_err(|error| shape(format!("源站接口 返回非 JSON：{error}")))
}

/// Convert a transport failure into the per-source error shape.
pub fn from_transport(error: TransportError) -> SourceError {
    SourceError::new(error.code.as_code(), error.message)
}

/// Build the public result from a search outcome while keeping the elapsed time.
pub fn finish(
    descriptor: SourceDescriptor,
    outcome: SourceOutcome<Vec<SearchItem>>,
    elapsed_ms: u64,
) -> SourceSearchResult {
    match outcome {
        Ok(items) => SourceSearchResult::ok(descriptor, items, elapsed_ms),
        Err(SourceError { code, message }) => {
            SourceSearchResult::failed(descriptor, code, message, elapsed_ms)
        }
    }
}

/// Run one adapter body and report its elapsed time.
pub fn timed(
    descriptor: SourceDescriptor,
    body: impl FnOnce() -> SourceOutcome<Vec<SearchItem>>,
) -> SourceSearchResult {
    let started = Instant::now();
    let outcome = body();
    finish(descriptor, outcome, started.elapsed().as_millis() as u64)
}

/// Trim one of the upstream site-name suffixes some titles carry.
pub fn trim_suffix(name: &str, suffixes: &[&str]) -> String {
    let mut name = name.trim().to_string();
    for suffix in suffixes {
        if let Some(stripped) = name.strip_suffix(suffix) {
            name = stripped.trim().to_string();
        }
    }
    name
}
