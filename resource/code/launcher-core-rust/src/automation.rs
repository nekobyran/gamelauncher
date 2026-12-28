//! Machine-readable automation transport for the GameLauncher AI CLI and the
//! Ainavol plugin worker.
//!
//! The CLI never launches a game itself. It only forwards one typed command
//! envelope to the real local [`LauncherAutomationService`] HTTP endpoint owned
//! by the running GameLauncher application, so the CLI, the UI, the
//! Compatibility Lab and the Ainavol plugin share exactly one launch path.
//!
//! [`LauncherAutomationService`]: https://github.com/nekobyran/gamelaucher

use std::io::{self, Read, Write};
use std::net::{IpAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use serde_json::{Map, Value};

mod mcp;

pub use mcp::{MCP_PROTOCOL_VERSION, MCP_SUPPORTED_PROTOCOL_VERSIONS, TOOL_PREFIX};

pub const API_VERSION: &str = "v1";
pub const PROTOCOL_VERSION: u32 = 1;

/// Default loopback port of the in-app automation server.
pub const DEFAULT_PORT: u16 = 47615;
pub const DEFAULT_HOST: &str = "127.0.0.1";
pub const DEFAULT_TIMEOUT_MS: u64 = 30_000;

/// Environment overrides used when the Ainavol host spawns the worker without
/// arguments. Explicit CLI flags always win; a non-loopback host is ignored.
pub const ENV_PORT: &str = "GAMELAUNCHER_AUTOMATION_PORT";
pub const ENV_HOST: &str = "GAMELAUNCHER_AUTOMATION_HOST";
pub const MAX_REQUEST_BYTES: usize = 1024 * 1024;
pub const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_WORKER_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;

pub const COMMAND_PATH: &str = "/v1/command";
pub const HEALTH_PATH: &str = "/v1/health";
pub const CAPABILITIES_PATH: &str = "/v1/capabilities";

/// Exit code contract. `0` ok, `1` transport/protocol failure, `2` usage.
pub const EXIT_OK: i32 = 0;
pub const EXIT_TRANSPORT: i32 = 1;
pub const EXIT_USAGE: i32 = 2;

/// The exact v1 action set. Mirrors `LauncherAutomationService.actions`.
pub const ACTIONS: &[&str] = &[
    "capabilities",
    "list",
    "scan",
    "game-details",
    "prepare-runtime",
    "install",
    "update",
    "search",
    "download-game",
    "download-tasks",
    "pause-download",
    "resume-download",
    "cancel-download",
    "import-download",
    "status",
    "launch",
    "session",
    "logs",
    "stop",
    "diagnostics",
    "resource-catalog",
    "resource-detail",
    "resource-guides",
    "resource-sources",
    "resource-search",
    "resource-search-status",
    "resource-search-cancel",
    "resource-download",
    "resource-downloads",
    "resource-download-control",
    "resource-import",
    "package-game",
    "package-status",
];

/// Maps a machine-readable server error code to the documented CLI exit code.
pub fn exit_code_for_error_code(code: &str) -> i32 {
    match code {
        "invalid_argument" | "invalid_json" | "method_not_allowed" | "payload_too_large" => 3,
        "not_found" => 4,
        "conflict" => 5,
        "permission_denied" | "cross_origin_rejected" => 6,
        "deadline_exceeded" => 7,
        "unavailable" => 8,
        "internal" => 9,
        "unsupported" => 10,
        _ => EXIT_TRANSPORT,
    }
}

/// True when the host is a loopback literal or `localhost`.
pub fn is_loopback_host(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<IpAddr>()
        .map(|address| address.is_loopback())
        .unwrap_or(false)
}

// ---------------------------------------------------------------------- errors

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageError {
    pub message: String,
}

impl UsageError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for UsageError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    Timeout(String),
    Io(String),
    Protocol(String),
}

impl TransportError {
    pub fn message(&self) -> &str {
        match self {
            TransportError::Timeout(message)
            | TransportError::Io(message)
            | TransportError::Protocol(message) => message,
        }
    }
}

impl std::fmt::Display for TransportError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.message())
    }
}

// ------------------------------------------------------------------- cli model

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliMode {
    /// Offline help; never contacts the server.
    Help,
    Version,
    /// One command envelope posted to the local server.
    Command,
    /// Ainavol binary RPC framing on stdin/stdout.
    AinavolWorker,
    /// MCP JSON-RPC 2.0 line protocol on stdin/stdout.
    Mcp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliOptions {
    pub mode: CliMode,
    pub host: String,
    pub port: u16,
    pub timeout: Duration,
    pub action: Option<String>,
    pub arguments: Map<String, Value>,
    pub request_id: Option<String>,
    /// Print only the raw server envelope on stdout.
    pub raw_json: bool,
}

impl Default for CliOptions {
    fn default() -> Self {
        Self {
            mode: CliMode::Help,
            host: DEFAULT_HOST.to_string(),
            port: DEFAULT_PORT,
            timeout: Duration::from_millis(DEFAULT_TIMEOUT_MS),
            action: None,
            arguments: Map::new(),
            request_id: None,
            raw_json: false,
        }
    }
}

/// Parses CLI arguments.
///
/// `stdin_is_terminal` is used only for worker auto-detection: the Ainavol host
/// spawns workers with no arguments and a pipe on stdin, while a bare
/// interactive invocation prints offline help.
pub fn parse_cli(args: &[String], stdin_is_terminal: bool) -> Result<CliOptions, UsageError> {
    let mut options = CliOptions::default();
    if args.is_empty() {
        options.mode = if stdin_is_terminal {
            CliMode::Help
        } else {
            CliMode::AinavolWorker
        };
        return Ok(options);
    }

    let mut index = 0;
    let mut positional: Vec<String> = Vec::new();
    let mut explicit_mode: Option<CliMode> = None;

    while index < args.len() {
        let argument = args[index].as_str();
        match argument {
            "--help" | "-h" => explicit_mode = Some(CliMode::Help),
            "--version" | "-V" => explicit_mode = Some(CliMode::Version),
            "--ainavol-worker" => explicit_mode = Some(CliMode::AinavolWorker),
            "--mcp" => explicit_mode = Some(CliMode::Mcp),
            "--json-output" | "--raw" => options.raw_json = true,
            "--host" => {
                options.host = take_value(args, &mut index, "--host")?;
            }
            "--port" => {
                let value = take_value(args, &mut index, "--port")?;
                options.port = value.parse::<u16>().map_err(|_| {
                    UsageError::new(format!("--port must be 0..65535, got {value}"))
                })?;
            }
            "--timeout-ms" => {
                let value = take_value(args, &mut index, "--timeout-ms")?;
                let millis = value.parse::<u64>().map_err(|_| {
                    UsageError::new(format!(
                        "--timeout-ms must be a positive integer, got {value}"
                    ))
                })?;
                if millis == 0 {
                    return Err(UsageError::new("--timeout-ms must be greater than zero"));
                }
                options.timeout = Duration::from_millis(millis);
            }
            "--arg" => {
                let value = take_value(args, &mut index, "--arg")?;
                let (key, raw) = value.split_once('=').ok_or_else(|| {
                    UsageError::new(format!("--arg expects key=value, got {value}"))
                })?;
                if key.trim().is_empty() {
                    return Err(UsageError::new("--arg key must not be empty"));
                }
                options
                    .arguments
                    .insert(key.trim().to_string(), parse_argument_value(raw));
            }
            "--json" => {
                let value = take_value(args, &mut index, "--json")?;
                let parsed: Value = serde_json::from_str(&value).map_err(|error| {
                    UsageError::new(format!("--json must be a JSON object: {error}"))
                })?;
                let object = parsed
                    .as_object()
                    .ok_or_else(|| UsageError::new("--json must be a JSON object"))?;
                for (key, value) in object {
                    options.arguments.insert(key.clone(), value.clone());
                }
            }
            "--request-id" => {
                options.request_id = Some(take_value(args, &mut index, "--request-id")?);
            }
            other if other.starts_with("--") => {
                return Err(UsageError::new(format!("unknown option {other}")));
            }
            other => positional.push(other.to_string()),
        }
        index += 1;
    }

    if !is_loopback_host(&options.host) {
        return Err(UsageError::new(format!(
            "--host must be a loopback address (127.0.0.1, ::1 or localhost), got {}",
            options.host
        )));
    }

    if let Some(mode) = explicit_mode {
        options.mode = mode;
        if mode != CliMode::Command && !positional.is_empty() {
            return Err(UsageError::new(
                "an action cannot be combined with --help/--version/--ainavol-worker/--mcp",
            ));
        }
        return Ok(options);
    }

    let action = positional
        .first()
        .ok_or_else(|| UsageError::new("missing action; run gamelauncher --help"))?
        .clone();
    if positional.len() > 1 {
        return Err(UsageError::new(format!(
            "unexpected extra argument {}",
            positional[1]
        )));
    }
    if !ACTIONS.contains(&action.as_str()) {
        return Err(UsageError::new(format!(
            "unknown action {action}; supported actions: {}",
            ACTIONS.join(", ")
        )));
    }
    options.mode = CliMode::Command;
    options.action = Some(action);
    Ok(options)
}

/// Applies [`ENV_HOST`] / [`ENV_PORT`] as defaults. Explicit CLI flags already
/// set on `options` are kept, and a non-loopback environment host is ignored so
/// the CLI can never be pointed at a remote endpoint.
pub fn apply_environment_defaults(
    options: &mut CliOptions,
    lookup: impl Fn(&str) -> Option<String>,
) {
    if options.host == DEFAULT_HOST {
        if let Some(host) = lookup(ENV_HOST) {
            let host = host.trim();
            if !host.is_empty() && is_loopback_host(host) {
                options.host = host.to_string();
            }
        }
    }
    if options.port == DEFAULT_PORT {
        if let Some(port) = lookup(ENV_PORT) {
            if let Ok(port) = port.trim().parse::<u16>() {
                if port > 0 {
                    options.port = port;
                }
            }
        }
    }
}

fn take_value(args: &[String], index: &mut usize, flag: &str) -> Result<String, UsageError> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| UsageError::new(format!("{flag} requires a value")))
}

/// Bare values are kept as strings; JSON literals are typed.
fn parse_argument_value(raw: &str) -> Value {
    serde_json::from_str::<Value>(raw).unwrap_or_else(|_| Value::String(raw.to_string()))
}

// ------------------------------------------------------------------ envelopes

/// Builds the request envelope posted to `POST /v1/command`.
pub fn build_command_json(
    action: &str,
    arguments: &Map<String, Value>,
    request_id: Option<&str>,
) -> String {
    let mut envelope = Map::new();
    envelope.insert("action".to_string(), Value::String(action.to_string()));
    if !arguments.is_empty() {
        envelope.insert("arguments".to_string(), Value::Object(arguments.clone()));
    }
    if let Some(request_id) = request_id {
        envelope.insert(
            "requestId".to_string(),
            Value::String(request_id.to_string()),
        );
    }
    Value::Object(envelope).to_string()
}

/// The `ok` flag of a server envelope, when it can be read.
pub fn envelope_is_ok(body: &str) -> Option<bool> {
    serde_json::from_str::<Value>(body)
        .ok()?
        .as_object()?
        .get("ok")?
        .as_bool()
}

/// The `error.code` of a server envelope, when present.
pub fn envelope_error_code(body: &str) -> Option<String> {
    let parsed: Value = serde_json::from_str(body).ok()?;
    parsed
        .get("error")?
        .get("code")?
        .as_str()
        .map(|code| code.to_string())
}

/// The `error.message` of a server envelope, when present.
pub fn envelope_error_message(body: &str) -> Option<String> {
    let parsed: Value = serde_json::from_str(body).ok()?;
    parsed
        .get("error")?
        .get("message")?
        .as_str()
        .map(|message| message.to_string())
}

/// Documented exit code for one server response.
pub fn exit_code_for_response(status: u16, body: &str) -> i32 {
    if status == 200 && envelope_is_ok(body) == Some(true) {
        return EXIT_OK;
    }
    match envelope_error_code(body) {
        Some(code) => exit_code_for_error_code(&code),
        // A response without the documented envelope is a protocol failure.
        None => EXIT_TRANSPORT,
    }
}

// --------------------------------------------------------------- http transport

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

pub fn build_http_request(
    method: &str,
    host: &str,
    port: u16,
    path: &str,
    body: Option<&str>,
) -> String {
    let authority = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let mut request = String::new();
    request.push_str(&format!("{method} {path} HTTP/1.1\r\n"));
    request.push_str(&format!("Host: {authority}\r\n"));
    request.push_str("Accept: application/json\r\n");
    request.push_str("Connection: close\r\n");
    if let Some(body) = body {
        request.push_str("Content-Type: application/json\r\n");
        request.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    request.push_str("\r\n");
    if let Some(body) = body {
        request.push_str(body);
    }
    request
}

/// Sends one request to the loopback automation server and reads the full
/// response under a real deadline.
pub fn send_http(
    options: &CliOptions,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<HttpResponse, TransportError> {
    if !is_loopback_host(&options.host) {
        return Err(TransportError::Protocol(format!(
            "refusing to contact non-loopback host {}",
            options.host
        )));
    }
    if let Some(body) = body {
        if body.len() > MAX_REQUEST_BYTES {
            return Err(TransportError::Protocol(format!(
                "request body of {} bytes exceeds the {MAX_REQUEST_BYTES} byte limit",
                body.len()
            )));
        }
    }

    let authority = if options.host.contains(':') {
        format!("[{}]:{}", options.host, options.port)
    } else {
        format!("{}:{}", options.host, options.port)
    };
    let mut addresses = authority
        .to_socket_addrs()
        .map_err(|error| TransportError::Io(format!("cannot resolve {authority}: {error}")))?;
    let address = addresses
        .next()
        .ok_or_else(|| TransportError::Io(format!("cannot resolve {authority}")))?;

    let mut stream = TcpStream::connect_timeout(&address, options.timeout)
        .map_err(|error| TransportError::Io(format!("cannot reach {authority}: {error}")))?;
    stream
        .set_write_timeout(Some(options.timeout))
        .map_err(|error| TransportError::Io(error.to_string()))?;

    let request = build_http_request(method, &options.host, options.port, path, body);
    stream
        .write_all(request.as_bytes())
        .map_err(|error| TransportError::Io(format!("cannot send request: {error}")))?;
    stream
        .flush()
        .map_err(|error| TransportError::Io(format!("cannot flush request: {error}")))?;

    let raw = read_with_deadline(&mut stream, options.timeout)?;
    parse_http_response(&raw)
}

fn read_with_deadline(
    stream: &mut TcpStream,
    timeout: Duration,
) -> Result<Vec<u8>, TransportError> {
    let deadline = Instant::now() + timeout;
    let mut raw: Vec<u8> = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(TransportError::Timeout(format!(
                "no response within {}ms",
                timeout.as_millis()
            )));
        }
        stream
            .set_read_timeout(Some(remaining))
            .map_err(|error| TransportError::Io(error.to_string()))?;
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                raw.extend_from_slice(&buffer[..read]);
                if raw.len() > MAX_RESPONSE_BYTES {
                    return Err(TransportError::Protocol(
                        "server response exceeds the supported size".to_string(),
                    ));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock
                    || error.kind() == io::ErrorKind::TimedOut =>
            {
                return Err(TransportError::Timeout(format!(
                    "no response within {}ms",
                    timeout.as_millis()
                )))
            }
            Err(error) => return Err(TransportError::Io(format!("cannot read response: {error}"))),
        }
    }
    Ok(raw)
}

/// Parses an HTTP/1.1 response, supporting `Content-Length` and chunked bodies.
pub fn parse_http_response(raw: &[u8]) -> Result<HttpResponse, TransportError> {
    let separator = find_subslice(raw, b"\r\n\r\n").ok_or_else(|| {
        TransportError::Protocol("server response has no HTTP header terminator".to_string())
    })?;
    let head = String::from_utf8_lossy(&raw[..separator]);
    let mut lines = head.split("\r\n");
    let status_line = lines.next().ok_or_else(|| {
        TransportError::Protocol("server response has no status line".to_string())
    })?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|value| value.parse::<u16>().ok())
        .ok_or_else(|| {
            TransportError::Protocol(format!("cannot parse status line {status_line:?}"))
        })?;

    let mut content_length: Option<usize> = None;
    let mut chunked = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim();
        match name.as_str() {
            "content-length" => content_length = value.parse::<usize>().ok(),
            "transfer-encoding" if value.to_ascii_lowercase().contains("chunked") => chunked = true,
            _ => {}
        }
    }

    let body_bytes = &raw[separator + 4..];
    let decoded = if chunked {
        decode_chunked(body_bytes)?
    } else {
        match content_length {
            Some(length) if length < body_bytes.len() => body_bytes[..length].to_vec(),
            _ => body_bytes.to_vec(),
        }
    };

    Ok(HttpResponse {
        status,
        body: String::from_utf8_lossy(&decoded).into_owned(),
    })
}

fn decode_chunked(bytes: &[u8]) -> Result<Vec<u8>, TransportError> {
    let mut decoded = Vec::new();
    let mut position = 0usize;
    loop {
        let line_end = find_subslice(&bytes[position..], b"\r\n")
            .map(|offset| position + offset)
            .ok_or_else(|| TransportError::Protocol("truncated chunked response".to_string()))?;
        let header = String::from_utf8_lossy(&bytes[position..line_end]);
        let size_text = header.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_text, 16)
            .map_err(|_| TransportError::Protocol(format!("invalid chunk size {size_text:?}")))?;
        position = line_end + 2;
        if size == 0 {
            break;
        }
        if position + size > bytes.len() {
            return Err(TransportError::Protocol(
                "truncated chunked response body".to_string(),
            ));
        }
        decoded.extend_from_slice(&bytes[position..position + size]);
        position += size;
        if bytes.len() >= position + 2 && &bytes[position..position + 2] == b"\r\n" {
            position += 2;
        }
    }
    Ok(decoded)
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

// --------------------------------------------------------------- ainavol worker

/// Ainavol plugin RPC ABI implemented by the host worker protocol.
pub const AINAVOL_PLUGIN_PROTOCOL_ABI: u16 = 1;
/// `AVNP` magic from `ainavol/plugin/protocol.h`.
pub const AINAVOL_PLUGIN_RPC_MAGIC: u32 = 0x4156_4E50;

pub const AINAVOL_RPC_MOUNT: u16 = 1;
pub const AINAVOL_RPC_DISPOSE: u16 = 2;
pub const AINAVOL_RPC_HEALTH: u16 = 3;
pub const AINAVOL_RPC_HEARTBEAT: u16 = 4;
pub const AINAVOL_RPC_STATE_EXPORT: u16 = 5;
pub const AINAVOL_RPC_STATE_IMPORT: u16 = 6;
pub const AINAVOL_RPC_SERVICE_CALL: u16 = 12;
pub const AINAVOL_RPC_ACK: u16 = 80;
pub const AINAVOL_RPC_ERROR: u16 = 81;

pub const AINAVOL_WORKER_EXIT_FRAMING: i32 = 64;
pub const AINAVOL_WORKER_EXIT_PAYLOAD: i32 = 65;
pub const AINAVOL_WORKER_EXIT_TRUNCATED: i32 = 66;
pub const AINAVOL_WORKER_EXIT_WRITE: i32 = 67;
pub const AINAVOL_WORKER_EXIT_SERVICE: i32 = 68;

/// Packed, little-endian mirror of `AinavolRpcHeader`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AinavolRpcHeader {
    pub magic: u32,
    pub protocol_major: u16,
    pub protocol_minor: u16,
    pub message_type: u16,
    pub flags: u16,
    pub request_id: u64,
    pub deadline_ms: u64,
    pub cancellation_token: u64,
    pub payload_size: u32,
    pub reserved: u32,
}

impl AinavolRpcHeader {
    pub const ENCODED_LEN: usize = 44;

    pub fn request(message_type: u16, request_id: u64, payload_size: u32) -> Self {
        Self {
            magic: AINAVOL_PLUGIN_RPC_MAGIC,
            protocol_major: AINAVOL_PLUGIN_PROTOCOL_ABI,
            protocol_minor: 0,
            message_type,
            flags: 0,
            request_id,
            deadline_ms: 0,
            cancellation_token: 0,
            payload_size,
            reserved: 0,
        }
    }

    pub fn response(request: &AinavolRpcHeader, message_type: u16, payload_size: u32) -> Self {
        Self {
            magic: AINAVOL_PLUGIN_RPC_MAGIC,
            protocol_major: AINAVOL_PLUGIN_PROTOCOL_ABI,
            protocol_minor: 0,
            message_type,
            flags: 0,
            request_id: request.request_id,
            deadline_ms: 0,
            cancellation_token: 0,
            payload_size,
            reserved: 0,
        }
    }

    pub fn encode(&self) -> [u8; Self::ENCODED_LEN] {
        let mut bytes = [0u8; Self::ENCODED_LEN];
        bytes[0..4].copy_from_slice(&self.magic.to_le_bytes());
        bytes[4..6].copy_from_slice(&self.protocol_major.to_le_bytes());
        bytes[6..8].copy_from_slice(&self.protocol_minor.to_le_bytes());
        bytes[8..10].copy_from_slice(&self.message_type.to_le_bytes());
        bytes[10..12].copy_from_slice(&self.flags.to_le_bytes());
        bytes[12..20].copy_from_slice(&self.request_id.to_le_bytes());
        bytes[20..28].copy_from_slice(&self.deadline_ms.to_le_bytes());
        bytes[28..36].copy_from_slice(&self.cancellation_token.to_le_bytes());
        bytes[36..40].copy_from_slice(&self.payload_size.to_le_bytes());
        bytes[40..44].copy_from_slice(&self.reserved.to_le_bytes());
        bytes
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::ENCODED_LEN {
            return None;
        }
        Some(Self {
            magic: u32::from_le_bytes(bytes[0..4].try_into().ok()?),
            protocol_major: u16::from_le_bytes(bytes[4..6].try_into().ok()?),
            protocol_minor: u16::from_le_bytes(bytes[6..8].try_into().ok()?),
            message_type: u16::from_le_bytes(bytes[8..10].try_into().ok()?),
            flags: u16::from_le_bytes(bytes[10..12].try_into().ok()?),
            request_id: u64::from_le_bytes(bytes[12..20].try_into().ok()?),
            deadline_ms: u64::from_le_bytes(bytes[20..28].try_into().ok()?),
            cancellation_token: u64::from_le_bytes(bytes[28..36].try_into().ok()?),
            payload_size: u32::from_le_bytes(bytes[36..40].try_into().ok()?),
            reserved: u32::from_le_bytes(bytes[40..44].try_into().ok()?),
        })
    }
}

/// Maps an Ainavol `SERVICE_CALL` payload (`{"method":..., "payload":{...}}`) to
/// a command envelope for the same local server.
pub fn service_call_to_command(payload: &str) -> Result<String, String> {
    let parsed: Value = serde_json::from_str(payload)
        .map_err(|error| format!("invalid ServiceCall JSON: {error}"))?;
    let object = parsed
        .as_object()
        .ok_or_else(|| "ServiceCall payload must be a JSON object".to_string())?;
    let method = object
        .get("method")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|method| !method.is_empty())
        .ok_or_else(|| "ServiceCall payload requires a non-empty \"method\"".to_string())?;
    let action = method.rsplit('.').next().unwrap_or(method);
    if !ACTIONS.contains(&action) {
        return Err(format!(
            "unsupported ServiceCall method {method:?}; supported actions: {}",
            ACTIONS.join(", ")
        ));
    }

    let mut arguments = Map::new();
    let mut request_id: Option<String> = None;
    if let Some(payload_value) = object.get("payload") {
        if !payload_value.is_null() {
            let payload_object = payload_value
                .as_object()
                .ok_or_else(|| "ServiceCall \"payload\" must be a JSON object".to_string())?;
            for (key, value) in payload_object {
                if key == "requestId" {
                    request_id = value.as_str().map(|value| value.to_string());
                    continue;
                }
                arguments.insert(key.clone(), value.clone());
            }
        }
    }
    if request_id.is_none() {
        request_id = object
            .get("requestId")
            .and_then(Value::as_str)
            .map(|value| value.to_string());
    }

    Ok(build_command_json(
        action,
        &arguments,
        request_id.as_deref(),
    ))
}

fn write_rpc_message<W: Write + ?Sized>(
    output: &mut W,
    request: &AinavolRpcHeader,
    message_type: u16,
    payload: &str,
) -> io::Result<()> {
    let header = AinavolRpcHeader::response(request, message_type, payload.len() as u32);
    output.write_all(&header.encode())?;
    if !payload.is_empty() {
        output.write_all(payload.as_bytes())?;
    }
    output.flush()
}

fn read_exact_or_eof<R: Read + ?Sized>(input: &mut R, buffer: &mut [u8]) -> io::Result<bool> {
    let mut filled = 0usize;
    while filled < buffer.len() {
        match input.read(&mut buffer[filled..]) {
            Ok(0) => return Ok(false),
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(true)
}

/// Serves the Ainavol binary RPC framing on stdin/stdout, forwarding every
/// `SERVICE_CALL` to the same local automation server as the CLI.
pub fn run_ainavol_worker<R: Read + ?Sized, W: Write + ?Sized>(
    options: &CliOptions,
    input: &mut R,
    output: &mut W,
) -> i32 {
    let mut header_bytes = [0u8; AinavolRpcHeader::ENCODED_LEN];
    loop {
        match read_exact_or_eof(input, &mut header_bytes) {
            Ok(false) => return EXIT_OK,
            Ok(true) => {}
            Err(_) => return AINAVOL_WORKER_EXIT_TRUNCATED,
        }
        let Some(header) = AinavolRpcHeader::decode(&header_bytes) else {
            return AINAVOL_WORKER_EXIT_FRAMING;
        };
        if header.magic != AINAVOL_PLUGIN_RPC_MAGIC
            || header.protocol_major != AINAVOL_PLUGIN_PROTOCOL_ABI
        {
            return AINAVOL_WORKER_EXIT_FRAMING;
        }
        if header.payload_size as usize > MAX_WORKER_PAYLOAD_BYTES {
            return AINAVOL_WORKER_EXIT_PAYLOAD;
        }
        let mut payload = vec![0u8; header.payload_size as usize];
        if !payload.is_empty() {
            match read_exact_or_eof(input, &mut payload) {
                Ok(true) => {}
                _ => return AINAVOL_WORKER_EXIT_TRUNCATED,
            }
        }
        let payload_text = String::from_utf8_lossy(&payload).into_owned();

        let write_result = match header.message_type {
            AINAVOL_RPC_MOUNT | AINAVOL_RPC_HEARTBEAT | AINAVOL_RPC_STATE_IMPORT => {
                write_rpc_message(output, &header, AINAVOL_RPC_ACK, "healthy")
            }
            AINAVOL_RPC_HEALTH => match send_http(options, "GET", HEALTH_PATH, None) {
                Ok(response) if response.status == 200 => {
                    write_rpc_message(output, &header, AINAVOL_RPC_ACK, &response.body)
                }
                Ok(response) => write_rpc_message(
                    output,
                    &header,
                    AINAVOL_RPC_ERROR,
                    &format!("automation server health returned HTTP {}", response.status),
                ),
                Err(error) => {
                    write_rpc_message(output, &header, AINAVOL_RPC_ERROR, &error.to_string())
                }
            },
            AINAVOL_RPC_STATE_EXPORT => {
                let state = serde_json::json!({
                    "apiVersion": API_VERSION,
                    "protocolVersion": PROTOCOL_VERSION,
                    "endpoint": format!("http://{}:{}", options.host, options.port),
                    "actions": ACTIONS,
                })
                .to_string();
                write_rpc_message(output, &header, AINAVOL_RPC_ACK, &state)
            }
            AINAVOL_RPC_SERVICE_CALL => match service_call_to_command(&payload_text) {
                Ok(command) => match send_http(options, "POST", COMMAND_PATH, Some(&command)) {
                    Ok(response) => {
                        let message_type = if response.status == 200 {
                            AINAVOL_RPC_ACK
                        } else {
                            AINAVOL_RPC_ERROR
                        };
                        write_rpc_message(output, &header, message_type, &response.body)
                    }
                    Err(error) => {
                        write_rpc_message(output, &header, AINAVOL_RPC_ERROR, &error.to_string())
                    }
                },
                Err(error) => write_rpc_message(output, &header, AINAVOL_RPC_ERROR, &error),
            },
            AINAVOL_RPC_DISPOSE => {
                let _ = write_rpc_message(output, &header, AINAVOL_RPC_ACK, "");
                return EXIT_OK;
            }
            _ => write_rpc_message(output, &header, AINAVOL_RPC_ERROR, "unsupported request"),
        };
        if write_result.is_err() {
            return AINAVOL_WORKER_EXIT_WRITE;
        }
    }
}

// ---------------------------------------------------------------------- help

/// Offline help. Never contacts the server.
pub fn render_help() -> String {
    let mut help = String::new();
    help.push_str("gamelauncher - GameLauncher AI CLI (machine-readable automation client)\n\n");
    help.push_str("USAGE\n");
    help.push_str("  gamelauncher <action> [--arg key=value ...] [options]\n");
    help.push_str("  gamelauncher --help | --version\n");
    help.push_str("  gamelauncher --ainavol-worker\n");
    help.push_str("  gamelauncher --mcp [--port <port>]\n\n");
    help.push_str("ACTIONS\n");
    for action in ACTIONS {
        help.push_str(&format!("  {action}\n"));
    }
    help.push_str("\nOPTIONS\n");
    help.push_str("  --arg key=value      action argument; JSON literals are typed\n");
    help.push_str("  --json <object>      merge a JSON object into the arguments\n");
    help.push_str(&format!(
        "  --host <host>        loopback host only (default {DEFAULT_HOST})\n"
    ));
    help.push_str(&format!(
        "  --port <port>        automation server port (default {DEFAULT_PORT})\n"
    ));
    help.push_str(&format!(
        "  --timeout-ms <ms>    request deadline (default {DEFAULT_TIMEOUT_MS})\n"
    ));
    help.push_str("  --request-id <id>    opaque request id echoed by the server\n");
    help.push_str("  --json-output        print only the raw server envelope on stdout\n");
    help.push_str("  --ainavol-worker     speak the Ainavol binary RPC framing on stdin/stdout\n");
    help.push_str(
        "  --mcp                serve MCP JSON-RPC 2.0 over stdio (one message per line)\n",
    );
    help.push_str("  --help, -h           print this help without contacting the server\n");
    help.push_str("  --version, -V        print the client protocol version\n\n");
    help.push_str("MCP\n");
    help.push_str("  --mcp serves initialize, notifications/initialized, ping, tools/list and\n");
    help.push_str("  tools/call. stdout carries only JSON-RPC lines; diagnostics go to stderr.\n");
    help.push_str("  One tool per action is named gamelauncher_<action>; gamelauncher_call runs\n");
    help.push_str("  any action with its arguments object. Every tool forwards to the same\n");
    help.push_str("  loopback automation server, so the app must be running.\n\n");
    help.push_str("EXAMPLES\n");
    help.push_str("  gamelauncher list --json-output\n");
    help.push_str("  gamelauncher launch --arg gameId=\"D:/Games/Example\"\n");
    help.push_str("  gamelauncher resource-search --arg query=\"Example\" --arg maxParallel=8\n");
    help.push_str("  gamelauncher --mcp --port 47615\n\n");
    help.push_str("OUTPUT\n");
    help.push_str("  stdout: the server envelope as JSON (machine-readable)\n");
    help.push_str("  stderr: a one-line human summary, unless --json-output is used\n\n");
    help.push_str("EXIT CODES\n");
    help.push_str("  0   ok\n");
    help.push_str("  1   transport or protocol failure (server unreachable, bad envelope)\n");
    help.push_str("  2   usage error\n");
    help.push_str(
        "  3   invalid_argument | invalid_json | method_not_allowed | payload_too_large\n",
    );
    help.push_str("  4   not_found\n");
    help.push_str("  5   conflict\n");
    help.push_str("  6   permission_denied | cross_origin_rejected\n");
    help.push_str("  7   deadline_exceeded (server deadline or client timeout)\n");
    help.push_str("  8   unavailable\n");
    help.push_str("  9   internal\n");
    help.push_str("  10  unsupported\n\n");
    help.push_str("NOTES\n");
    help.push_str("  The CLI never launches a game itself. Every action is forwarded to the\n");
    help.push_str(
        "  running GameLauncher application, which uses the same launch path as the UI.\n",
    );
    help.push_str("  dispatchAccepted is never proof that a game rendered.\n");
    help
}

pub fn render_version() -> String {
    format!("gamelauncher {API_VERSION} (protocol {PROTOCOL_VERSION})\n")
}

// ----------------------------------------------------------------------- entry

/// Runs the CLI. Returns the process exit code; never panics on user input.
pub fn run(
    args: Vec<String>,
    stdin_is_terminal: bool,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> i32 {
    let options = match parse_cli(&args, stdin_is_terminal) {
        Ok(options) => options,
        Err(error) => {
            let _ = writeln!(stderr, "gamelauncher: {error}");
            let _ = writeln!(stderr, "run gamelauncher --help for usage");
            return EXIT_USAGE;
        }
    };
    let mut options = options;
    apply_environment_defaults(&mut options, |name| std::env::var(name).ok());
    if !is_loopback_host(&options.host) {
        let _ = writeln!(
            stderr,
            "gamelauncher: refusing non-loopback endpoint {}",
            options.host
        );
        return EXIT_USAGE;
    }

    match options.mode {
        CliMode::Help => {
            let _ = write!(stdout, "{}", render_help());
            let _ = stdout.flush();
            EXIT_OK
        }
        CliMode::Version => {
            let _ = write!(stdout, "{}", render_version());
            let _ = stdout.flush();
            EXIT_OK
        }
        CliMode::AinavolWorker => run_ainavol_worker(&options, stdin, stdout),
        CliMode::Mcp => mcp::run_mcp(&options, stdin, stdout, stderr),
        CliMode::Command => {
            let action = options.action.clone().unwrap_or_default();
            let body =
                build_command_json(&action, &options.arguments, options.request_id.as_deref());
            match send_http(&options, "POST", COMMAND_PATH, Some(&body)) {
                Ok(response) => {
                    let code = exit_code_for_response(response.status, &response.body);
                    let _ = writeln!(stdout, "{}", response.body);
                    let _ = stdout.flush();
                    if !options.raw_json {
                        if code == EXIT_OK {
                            let _ = writeln!(stderr, "gamelauncher: {action} ok");
                        } else {
                            let message = envelope_error_message(&response.body)
                                .unwrap_or_else(|| format!("HTTP {}", response.status));
                            let error_code = envelope_error_code(&response.body)
                                .unwrap_or_else(|| "protocol_error".to_string());
                            let _ = writeln!(
                                stderr,
                                "gamelauncher: {action} failed [{error_code}]: {message}"
                            );
                        }
                    }
                    code
                }
                Err(error) => {
                    let code = match error {
                        TransportError::Timeout(_) => exit_code_for_error_code("deadline_exceeded"),
                        _ => EXIT_TRANSPORT,
                    };
                    if !options.raw_json {
                        let _ = writeln!(stderr, "gamelauncher: transport failure: {error}");
                    }
                    code
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(host: &str, port: u16) -> CliOptions {
        CliOptions {
            host: host.to_string(),
            port,
            ..CliOptions::default()
        }
    }

    #[test]
    fn test_parse_cli_bare_terminal_prints_help() {
        let parsed = parse_cli(&[], true).expect("bare terminal invocation parses");
        assert_eq!(parsed.mode, CliMode::Help);
    }

    #[test]
    fn test_parse_cli_bare_pipe_enters_worker_mode() {
        let parsed = parse_cli(&[], false).expect("piped invocation parses");
        assert_eq!(parsed.mode, CliMode::AinavolWorker);
    }

    #[test]
    fn test_parse_cli_mcp_mode_is_explicit_and_never_auto_detected() {
        let args = vec![
            "--mcp".to_string(),
            "--port".to_string(),
            "1234".to_string(),
        ];
        let parsed = parse_cli(&args, false).expect("mcp parses on a pipe");
        assert_eq!(parsed.mode, CliMode::Mcp);
        assert_eq!(parsed.port, 1234);
        assert_eq!(
            parse_cli(&[], false).expect("bare pipe").mode,
            CliMode::AinavolWorker
        );
        assert!(parse_cli(&["--mcp".to_string(), "list".to_string()], true).is_err());
    }

    #[test]
    fn test_parse_cli_action_with_typed_arguments() {
        let args = vec![
            "launch".to_string(),
            "--arg".to_string(),
            "gameId=/games/demo".to_string(),
            "--arg".to_string(),
            "allowDownload=true".to_string(),
            "--port".to_string(),
            "1234".to_string(),
            "--timeout-ms".to_string(),
            "500".to_string(),
        ];
        let parsed = parse_cli(&args, true).expect("arguments parse");
        assert_eq!(parsed.mode, CliMode::Command);
        assert_eq!(parsed.action.as_deref(), Some("launch"));
        assert_eq!(parsed.port, 1234);
        assert_eq!(parsed.timeout, Duration::from_millis(500));
        assert_eq!(
            parsed.arguments.get("gameId"),
            Some(&Value::String("/games/demo".to_string()))
        );
        assert_eq!(
            parsed.arguments.get("allowDownload"),
            Some(&Value::Bool(true))
        );
    }

    #[test]
    fn test_parse_cli_json_object_merges_into_arguments() {
        let args = vec![
            "scan".to_string(),
            "--json".to_string(),
            r#"{"path":"/games","addToLibrary":false}"#.to_string(),
        ];
        let parsed = parse_cli(&args, true).expect("json object parses");
        assert_eq!(
            parsed.arguments.get("path"),
            Some(&Value::String("/games".to_string()))
        );
        assert_eq!(
            parsed.arguments.get("addToLibrary"),
            Some(&Value::Bool(false))
        );
    }

    #[test]
    fn test_parse_cli_rejects_non_loopback_host() {
        let args = vec![
            "list".to_string(),
            "--host".to_string(),
            "0.0.0.0".to_string(),
        ];
        let error = parse_cli(&args, true).expect_err("non-loopback host is rejected");
        assert!(error.message.contains("loopback"));
    }

    #[test]
    fn test_parse_cli_rejects_unknown_action_and_option() {
        assert!(parse_cli(&["explode".to_string()], true).is_err());
        assert!(parse_cli(&["list".to_string(), "--nope".to_string()], true).is_err());
    }

    #[test]
    fn test_parse_cli_rejects_zero_timeout_and_bad_port() {
        let zero = vec![
            "list".to_string(),
            "--timeout-ms".to_string(),
            "0".to_string(),
        ];
        assert!(parse_cli(&zero, true).is_err());
        let port = vec![
            "list".to_string(),
            "--port".to_string(),
            "99999".to_string(),
        ];
        assert!(parse_cli(&port, true).is_err());
    }

    #[test]
    fn test_apply_environment_defaults_respects_explicit_flags() {
        let mut defaults = CliOptions::default();
        apply_environment_defaults(&mut defaults, |name| match name {
            ENV_HOST => Some("localhost".to_string()),
            ENV_PORT => Some("12345".to_string()),
            _ => None,
        });
        assert_eq!(defaults.host, "localhost");
        assert_eq!(defaults.port, 12345);

        let mut explicit = CliOptions {
            host: "127.0.0.1".to_string(),
            port: 9999,
            ..CliOptions::default()
        };
        apply_environment_defaults(&mut explicit, |name| match name {
            ENV_HOST => Some("localhost".to_string()),
            ENV_PORT => Some("12345".to_string()),
            _ => None,
        });
        assert_eq!(explicit.port, 9999);
    }

    #[test]
    fn test_apply_environment_defaults_ignores_remote_host_and_bad_port() {
        let mut options = CliOptions::default();
        apply_environment_defaults(&mut options, |name| match name {
            ENV_HOST => Some("10.0.0.9".to_string()),
            ENV_PORT => Some("not-a-port".to_string()),
            _ => None,
        });
        assert_eq!(options.host, DEFAULT_HOST);
        assert_eq!(options.port, DEFAULT_PORT);
    }

    #[test]
    fn test_build_command_json_shape() {
        let mut arguments = Map::new();
        arguments.insert("gameId".to_string(), Value::String("/g".to_string()));
        let json = build_command_json("launch", &arguments, Some("req-1"));
        let parsed: Value = serde_json::from_str(&json).expect("envelope is JSON");
        assert_eq!(parsed["action"], Value::String("launch".to_string()));
        assert_eq!(parsed["requestId"], Value::String("req-1".to_string()));
        assert_eq!(
            parsed["arguments"]["gameId"],
            Value::String("/g".to_string())
        );
    }

    #[test]
    fn test_build_command_json_omits_empty_arguments() {
        let json = build_command_json("list", &Map::new(), None);
        assert!(!json.contains("arguments"));
        assert!(!json.contains("requestId"));
    }

    #[test]
    fn test_exit_code_mapping_matches_contract() {
        assert_eq!(exit_code_for_error_code("invalid_argument"), 3);
        assert_eq!(exit_code_for_error_code("invalid_json"), 3);
        assert_eq!(exit_code_for_error_code("method_not_allowed"), 3);
        assert_eq!(exit_code_for_error_code("payload_too_large"), 3);
        assert_eq!(exit_code_for_error_code("not_found"), 4);
        assert_eq!(exit_code_for_error_code("conflict"), 5);
        assert_eq!(exit_code_for_error_code("permission_denied"), 6);
        assert_eq!(exit_code_for_error_code("cross_origin_rejected"), 6);
        assert_eq!(exit_code_for_error_code("deadline_exceeded"), 7);
        assert_eq!(exit_code_for_error_code("unavailable"), 8);
        assert_eq!(exit_code_for_error_code("internal"), 9);
        assert_eq!(exit_code_for_error_code("unsupported"), 10);
        assert_eq!(exit_code_for_error_code("something_new"), EXIT_TRANSPORT);
    }

    #[test]
    fn test_exit_code_for_response_prefers_error_code() {
        let ok = r#"{"ok":true,"action":"list","result":{},"error":null}"#;
        assert_eq!(exit_code_for_response(200, ok), EXIT_OK);
        let missing = r#"{"ok":false,"action":"list","result":null,"error":{"code":"not_found","message":"gone","details":{},"retryable":false}}"#;
        assert_eq!(exit_code_for_response(404, missing), 4);
        let unsupported = r#"{"ok":false,"error":{"code":"unsupported","message":"nope"}}"#;
        assert_eq!(exit_code_for_response(501, unsupported), 10);
        assert_eq!(
            exit_code_for_response(200, "<html>nope</html>"),
            EXIT_TRANSPORT
        );
    }

    #[test]
    fn test_is_loopback_host() {
        assert!(is_loopback_host("127.0.0.1"));
        assert!(is_loopback_host("localhost"));
        assert!(is_loopback_host("::1"));
        assert!(!is_loopback_host("192.168.1.10"));
        assert!(!is_loopback_host("evil.example"));
    }

    #[test]
    fn test_build_http_request_has_required_headers() {
        let request = build_http_request(
            "POST",
            "127.0.0.1",
            47615,
            COMMAND_PATH,
            Some("{\"action\":\"list\"}"),
        );
        assert!(request.starts_with("POST /v1/command HTTP/1.1\r\n"));
        assert!(request.contains("Host: 127.0.0.1:47615\r\n"));
        assert!(request.contains("Content-Type: application/json\r\n"));
        assert!(request.contains("Content-Length: 17\r\n"));
        assert!(request.ends_with("{\"action\":\"list\"}"));
    }

    #[test]
    fn test_build_http_request_without_body_has_no_content_headers() {
        let request = build_http_request("GET", "::1", 80, HEALTH_PATH, None);
        assert!(request.contains("Host: [::1]:80\r\n"));
        assert!(!request.contains("Content-Length"));
        assert!(!request.contains("Content-Type"));
    }

    #[test]
    fn test_parse_http_response_content_length() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 7\r\n\r\n{\"a\":1}";
        let response = parse_http_response(raw).expect("response parses");
        assert_eq!(response.status, 200);
        assert_eq!(response.body, "{\"a\":1}");
    }

    #[test]
    fn test_parse_http_response_chunked() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
        let response = parse_http_response(raw).expect("chunked response parses");
        assert_eq!(response.status, 200);
        assert_eq!(response.body, "hello world");
    }

    #[test]
    fn test_parse_http_response_rejects_garbage() {
        assert!(parse_http_response(b"not http").is_err());
        assert!(parse_http_response(b"HTTP/1.1\r\n\r\n").is_err());
    }

    #[test]
    fn test_send_http_refuses_non_loopback_host() {
        let error = send_http(&options("10.0.0.5", 1), "GET", HEALTH_PATH, None)
            .expect_err("non-loopback host is refused");
        assert!(matches!(error, TransportError::Protocol(_)));
    }

    #[test]
    fn test_send_http_reports_unreachable_port() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        drop(listener);
        let error = send_http(&options("127.0.0.1", port), "GET", HEALTH_PATH, None)
            .expect_err("closed port fails");
        assert!(matches!(error, TransportError::Io(_)));
    }

    #[test]
    fn test_ainavol_header_roundtrip() {
        let header = AinavolRpcHeader::request(AINAVOL_RPC_SERVICE_CALL, 42, 128);
        let encoded = header.encode();
        assert_eq!(encoded.len(), AinavolRpcHeader::ENCODED_LEN);
        assert_eq!(encoded[0..4], AINAVOL_PLUGIN_RPC_MAGIC.to_le_bytes());
        let decoded = AinavolRpcHeader::decode(&encoded).expect("decode");
        assert_eq!(decoded, header);
        assert!(AinavolRpcHeader::decode(&encoded[..10]).is_none());
    }

    #[test]
    fn test_service_call_maps_action_and_payload() {
        let command = service_call_to_command(
            r#"{"method":"launch","payload":{"gameId":"/games/demo","requestId":"r1"}}"#,
        )
        .expect("service call maps");
        let parsed: Value = serde_json::from_str(&command).expect("command json");
        assert_eq!(parsed["action"], Value::String("launch".to_string()));
        assert_eq!(
            parsed["arguments"]["gameId"],
            Value::String("/games/demo".to_string())
        );
        assert_eq!(parsed["requestId"], Value::String("r1".to_string()));
        assert!(parsed["arguments"].get("requestId").is_none());
    }

    #[test]
    fn test_service_call_accepts_dotted_method() {
        let command =
            service_call_to_command(r#"{"method":"gamelauncher.capabilities","payload":{}}"#)
                .expect("dotted method maps");
        let parsed: Value = serde_json::from_str(&command).expect("command json");
        assert_eq!(parsed["action"], Value::String("capabilities".to_string()));
    }

    #[test]
    fn test_service_call_rejects_unknown_method() {
        assert!(service_call_to_command(r#"{"method":"explode"}"#).is_err());
        assert!(service_call_to_command("not json").is_err());
        assert!(service_call_to_command(r#"{"payload":{}}"#).is_err());
        assert!(service_call_to_command(r#"{"method":"list","payload":5}"#).is_err());
    }

    #[test]
    fn test_render_help_is_offline_and_lists_actions_and_exit_codes() {
        let help = render_help();
        for action in ACTIONS {
            assert!(help.contains(action), "help must list {action}");
        }
        assert!(help.contains("EXIT CODES"));
        assert!(help.contains("10  unsupported"));
        assert!(help.contains("never launches a game itself"));
    }

    #[test]
    fn test_run_rejects_usage_with_exit_two() {
        let mut stdin = io::empty();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let code = run(
            vec!["--nope".to_string()],
            true,
            &mut stdin,
            &mut stdout,
            &mut stderr,
        );
        assert_eq!(code, EXIT_USAGE);
        assert!(stdout.is_empty());
        assert!(String::from_utf8_lossy(&stderr).contains("unknown option"));
    }

    #[test]
    fn test_run_help_exits_zero_without_network() {
        let mut stdin = io::empty();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let code = run(
            vec!["--help".to_string()],
            true,
            &mut stdin,
            &mut stdout,
            &mut stderr,
        );
        assert_eq!(code, EXIT_OK);
        assert!(String::from_utf8_lossy(&stdout).contains("ACTIONS"));
        assert!(stderr.is_empty());
    }

    #[test]
    fn test_run_worker_reports_transport_failure_for_service_call() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        drop(listener);

        let payload = br#"{"method":"list","payload":{}}"#;
        let mut input = Vec::new();
        input.extend_from_slice(
            &AinavolRpcHeader::request(AINAVOL_RPC_SERVICE_CALL, 7, payload.len() as u32).encode(),
        );
        input.extend_from_slice(payload);
        let mut cursor = io::Cursor::new(input);
        let mut output = Vec::new();
        let worker_options = CliOptions {
            host: "127.0.0.1".to_string(),
            port,
            timeout: Duration::from_millis(200),
            ..CliOptions::default()
        };
        let code = run_ainavol_worker(&worker_options, &mut cursor, &mut output);
        assert_eq!(code, EXIT_OK);
        let header = AinavolRpcHeader::decode(&output).expect("response header");
        assert_eq!(header.message_type, AINAVOL_RPC_ERROR);
        assert_eq!(header.request_id, 7);
    }

    #[test]
    fn test_run_worker_dispose_exits_zero() {
        let mut input = Vec::new();
        input.extend_from_slice(&AinavolRpcHeader::request(AINAVOL_RPC_DISPOSE, 1, 0).encode());
        let mut cursor = io::Cursor::new(input);
        let mut output = Vec::new();
        let code = run_ainavol_worker(&CliOptions::default(), &mut cursor, &mut output);
        assert_eq!(code, EXIT_OK);
        let header = AinavolRpcHeader::decode(&output).expect("response header");
        assert_eq!(header.message_type, AINAVOL_RPC_ACK);
    }

    #[test]
    fn test_run_worker_rejects_bad_magic() {
        let mut input = vec![0u8; AinavolRpcHeader::ENCODED_LEN];
        input[0..4].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
        let mut cursor = io::Cursor::new(input);
        let mut output = Vec::new();
        let code = run_ainavol_worker(&CliOptions::default(), &mut cursor, &mut output);
        assert_eq!(code, AINAVOL_WORKER_EXIT_FRAMING);
    }
}
