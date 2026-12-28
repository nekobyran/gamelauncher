//! Range aware HTTP client for the browser download engine.
//!
//! The engine talks to the network through this one module. It is deliberately
//! narrow: one request in, one response head plus a streaming body reader out.
//! Resumption is only ever claimed when the server really answered a byte range,
//! so every field that proves that (`Content-Range`, `ETag`, `Last-Modified`,
//! `Accept-Ranges`) is read here and validated by the caller.
//!
//! Secrets: [`RequestSpec`] carries the cookie, referrer and user agent the
//! browser page pushed into the private session store. Nothing in this module
//! writes them anywhere, and no error message includes a header value.

use std::io::Read;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// Connect budget for one transfer request.
pub const CONNECT_TIMEOUT_SECONDS: u64 = 30;

/// Per-read budget. A whole-file budget would kill a large legitimate download,
/// so the engine bounds each socket read instead of the transfer itself.
pub const READ_TIMEOUT_SECONDS: u64 = 60;

/// Declared when the browser page has not pushed a user agent yet.
pub const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) \
AppleWebKit/537.36 (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36 \
GamelaucherBrowser/1.0";

/// Why a transfer request did not produce a response head.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TransportError {
    /// The URL is not an HTTP(S) URL this engine can fetch.
    InvalidUrl(String),
    /// The socket read or connect budget expired.
    Timeout(String),
    /// TLS negotiation failed.
    Tls(String),
    /// Any other transport level failure.
    Network(String),
}

impl TransportError {
    /// Stable machine code handed to Dart.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidUrl(_) => "invalid_url",
            Self::Timeout(_) => "timeout",
            Self::Tls(_) => "tls",
            Self::Network(_) => "network",
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::InvalidUrl(message)
            | Self::Timeout(message)
            | Self::Tls(message)
            | Self::Network(message) => message.clone(),
        }
    }

    /// Whether re-running the same request can plausibly succeed.
    pub fn retryable(&self) -> bool {
        match self {
            Self::InvalidUrl(_) => false,
            Self::Timeout(_) | Self::Tls(_) | Self::Network(_) => true,
        }
    }
}

/// One transfer request.
///
/// `range_from` is only set when the engine already holds committed bytes; the
/// matching `if_range` validator is sent so a changed resource answers `200`
/// instead of a spliced range.
#[derive(Clone, Debug, Default)]
pub struct RequestSpec {
    pub url: String,
    pub user_agent: Option<String>,
    pub cookie: Option<String>,
    pub referrer: Option<String>,
    pub headers: Vec<(String, String)>,
    pub range_from: Option<u64>,
    pub if_range: Option<String>,
}

impl RequestSpec {
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            ..Self::default()
        }
    }
}

/// Response head of one transfer request.
#[derive(Clone, Debug, Default)]
pub struct ResponseHead {
    pub status: u16,
    pub content_type: Option<String>,
    pub content_disposition: Option<String>,
    /// Full resource size when the server declared it.
    pub total_bytes: Option<u64>,
    /// First byte of a `206` body, read from `Content-Range`.
    pub range_start: Option<u64>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    /// The server declared it understands `Range`.
    pub accepts_ranges: bool,
}

impl ResponseHead {
    /// Whether the server answered with a byte range starting where asked.
    ///
    /// `206` alone is not enough: the engine also compares `range_start` with
    /// the byte it asked for, so a wrong offset restarts instead of splicing.
    pub fn is_usable_range(&self, requested_from: u64) -> bool {
        self.status == 206 && self.range_start == Some(requested_from)
    }
}

/// A response head plus a streaming body.
pub struct TransferResponse {
    pub head: ResponseHead,
    pub body: Box<dyn Read + Send>,
}

/// Rejects anything that is not an HTTP(S) URL with a host.
pub fn validate_url(url: &str) -> Result<(), TransportError> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(TransportError::InvalidUrl(
            "the download URL is empty".to_string(),
        ));
    }
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return Err(TransportError::InvalidUrl(format!(
            "{trimmed} is not an http or https URL this engine can fetch"
        )));
    }
    if url_host(trimmed).is_empty() {
        return Err(TransportError::InvalidUrl(format!(
            "{trimmed} carries no host"
        )));
    }
    Ok(())
}

/// Host part of a URL, used for display and for grouping.
pub fn url_host(url: &str) -> String {
    let after_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("");
    authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Sends one request and returns its head plus a streaming body.
pub fn send(spec: &RequestSpec) -> Result<TransferResponse, TransportError> {
    validate_url(&spec.url)?;
    let custom_agent = spec
        .user_agent
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty() && *value != DEFAULT_USER_AGENT);
    let agent = match custom_agent {
        Some(user_agent) => build_agent(user_agent),
        None => default_agent(),
    };

    let mut builder = agent.get(&spec.url);
    // The engine stores what it receives, so it never advertises a compressed
    // encoding it would have to decode to keep a resumed offset meaningful.
    builder = builder.set("Accept-Encoding", "identity");
    if let Some(range_from) = spec.range_from {
        builder = builder.set("Range", &format!("bytes={range_from}-"));
    }
    if let Some(validator) = spec
        .if_range
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        builder = builder.set("If-Range", validator);
    }
    if let Some(referrer) = spec
        .referrer
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        builder = builder.set("Referer", referrer);
    }
    if let Some(cookie) = spec
        .cookie
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        builder = builder.set("Cookie", cookie);
    }
    for (name, value) in &spec.headers {
        if ["Range", "If-Range", "Accept-Encoding"]
            .iter()
            .any(|reserved| name.eq_ignore_ascii_case(reserved))
        {
            continue;
        }
        if name.trim().is_empty() || value.trim().is_empty() {
            continue;
        }
        builder = builder.set(name, value);
    }

    let outcome = builder.call();
    let response = match outcome {
        Ok(response) => response,
        Err(ureq::Error::Status(_, response)) => response,
        Err(ureq::Error::Transport(transport)) => return Err(classify(&transport)),
    };

    let head = read_head(&response);
    Ok(TransferResponse {
        head,
        body: response.into_reader(),
    })
}

/// The client every build of this core speaks HTTP with.
pub const TRANSPORT_ID: &str = "ureq";

fn build_agent(user_agent: &str) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(CONNECT_TIMEOUT_SECONDS))
        .timeout_read(Duration::from_secs(READ_TIMEOUT_SECONDS))
        .timeout_write(Duration::from_secs(READ_TIMEOUT_SECONDS))
        .redirects(10)
        .user_agent(user_agent)
        .tls_config(shared_tls_config())
        .build()
}

/// The one TLS configuration of this crate, resolved once.
///
/// The resource search transport and this engine talk to the same sites, so both
/// verify against [`crate::resource_search::transport::tls_config`]: the bundled
/// Mozilla roots, the chain-completion roots the crate ships, and the platform
/// trust store. Verification stays on. A per-request configuration would re-read
/// the platform store for every download that carries a session user agent.
fn shared_tls_config() -> Arc<rustls::ClientConfig> {
    static CONFIG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    Arc::clone(CONFIG.get_or_init(|| Arc::new(crate::resource_search::transport::tls_config())))
}

fn default_agent() -> ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT
        .get_or_init(|| build_agent(DEFAULT_USER_AGENT))
        .clone()
}

fn classify(error: &ureq::Transport) -> TransportError {
    let message = error.to_string();
    let lowered = message.to_ascii_lowercase();
    if lowered.contains("timed out") || lowered.contains("timeout") {
        TransportError::Timeout(message)
    } else if lowered.contains("certificate") || lowered.contains("tls") || lowered.contains("ssl")
    {
        TransportError::Tls(message)
    } else {
        TransportError::Network(message)
    }
}

fn read_head(response: &ureq::Response) -> ResponseHead {
    let header = |name: &str| {
        response
            .header(name)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    let content_range = header("Content-Range");
    let parsed_range = content_range.as_deref().and_then(parse_content_range);
    let content_length = header("Content-Length").and_then(|value| value.parse::<u64>().ok());
    let total_bytes = match parsed_range {
        Some((_, Some(total))) => Some(total),
        _ => content_length,
    };
    ResponseHead {
        status: response.status(),
        content_type: header("Content-Type"),
        content_disposition: header("Content-Disposition"),
        total_bytes,
        range_start: parsed_range.and_then(|(start, _)| start),
        etag: header("ETag"),
        last_modified: header("Last-Modified"),
        accepts_ranges: header("Accept-Ranges")
            .is_some_and(|value| value.to_ascii_lowercase().contains("bytes")),
    }
}

/// Parses a `Content-Range` header.
///
/// `bytes 100-199/2000` yields `(Some(100), Some(2000))`; `bytes */2000` yields
/// `(None, Some(2000))`, which is what a `416` carries.
pub fn parse_content_range(value: &str) -> Option<(Option<u64>, Option<u64>)> {
    let value = value.trim();
    let rest = value.strip_prefix("bytes")?.trim();
    let (range_part, total_part) = rest.split_once('/')?;
    let total = match total_part.trim() {
        "*" => None,
        other => Some(other.parse::<u64>().ok()?),
    };
    let range_part = range_part.trim();
    if range_part == "*" {
        return Some((None, total));
    }
    let (start, _end) = range_part.split_once('-')?;
    Some((Some(start.trim().parse::<u64>().ok()?), total))
}

/// Reads a file name out of a `Content-Disposition` header.
///
/// `filename*=UTF-8''…` wins over `filename="…"` because it is the only form
/// that survives non-ASCII names.
pub fn filename_from_disposition(value: &str) -> Option<String> {
    let mut fallback: Option<String> = None;
    for part in value.split(';') {
        let part = part.trim();
        let Some((name, raw)) = part.split_once('=') else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        let raw = raw.trim();
        if name == "filename*" {
            if let Some(decoded) = decode_extended_filename(raw) {
                return Some(decoded);
            }
        } else if name == "filename" {
            let candidate = raw.trim_matches('"').trim_matches('\'').trim();
            if !candidate.is_empty() {
                fallback = Some(candidate.to_string());
            }
        }
    }
    fallback.filter(|value| !value.is_empty())
}

fn decode_extended_filename(raw: &str) -> Option<String> {
    let value = raw.trim();
    let (charset, encoded) = value.split_once("''")?;
    if !charset.is_empty() && !charset.eq_ignore_ascii_case("utf-8") {
        return None;
    }
    let decoded = percent_decode(encoded);
    if decoded.is_empty() {
        None
    } else {
        Some(decoded)
    }
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = (bytes[index + 1] as char).to_digit(16);
            let low = (bytes[index + 2] as char).to_digit(16);
            if let (Some(high), Some(low)) = (high, low) {
                out.push((high * 16 + low) as u8);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
