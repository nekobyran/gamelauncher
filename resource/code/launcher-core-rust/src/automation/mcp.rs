//! MCP (Model Context Protocol) stdio gateway for the GameLauncher CLI.
//!
//! The gateway is a thin JSON-RPC 2.0 line server: every tool call becomes one
//! `POST /v1/command` on the same loopback automation endpoint the CLI and the
//! Ainavol worker already use. It never implements a second launch path and
//! never contacts a non-loopback host.
//!
//! Protocol: MCP stdio transport with newline-delimited JSON-RPC messages,
//! `initialize` / `notifications/initialized` / `ping` / `tools/list` /
//! `tools/call`. See the public specification
//! <https://modelcontextprotocol.io/specification/2025-11-25> and the official
//! Rust SDK <https://github.com/modelcontextprotocol/rust-sdk>. No SDK crate is
//! linked: this module only needs `serde_json` and the existing `send_http`.

use std::io::{BufRead, BufReader, Read, Write};

use serde_json::{json, Map, Value};

use super::MAX_REQUEST_BYTES;
use super::{
    send_http, CliOptions, TransportError, ACTIONS, COMMAND_PATH, EXIT_OK, EXIT_TRANSPORT,
};

/// Latest MCP revision implemented by this server.
pub const MCP_PROTOCOL_VERSION: &str = "2025-11-25";

/// Revisions this server can answer. `initialize` echoes the client's revision
/// when it is one of these and otherwise answers [`MCP_PROTOCOL_VERSION`].
pub const MCP_SUPPORTED_PROTOCOL_VERSIONS: &[&str] =
    &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// Namespace prefix of every per-action tool.
pub const TOOL_PREFIX: &str = "gamelauncher_";

/// Generic escape hatch tool, mirroring `gamelauncher <action> --arg key=value`.
pub const CALL_TOOL: &str = "gamelauncher_call";

struct Param {
    name: &'static str,
    kind: &'static str,
    required: bool,
    description: &'static str,
}

struct ToolDef {
    action: &'static str,
    title: &'static str,
    description: &'static str,
    params: &'static [Param],
}

const fn param(
    name: &'static str,
    kind: &'static str,
    required: bool,
    description: &'static str,
) -> Param {
    Param {
        name,
        kind,
        required,
        description,
    }
}

/// One tool per v1 action, in the same order as [`ACTIONS`], plus the generic
/// [`CALL_TOOL`]. Names stay stable: `gamelauncher_<action>`.
const TOOLS: &[ToolDef] = &[
    ToolDef {
        action: "capabilities",
        title: "Launcher capabilities",
        description: "Report API version, host platform, attached callbacks and per-action support. Call this first: unsupported actions state their reason.",
        params: &[],
    },
    ToolDef {
        action: "list",
        title: "List library games",
        description: "List games in the launcher library. gameId is the game root path.",
        params: &[],
    },
    ToolDef {
        action: "scan",
        title: "Scan for games",
        description: "Scan a directory for launchable games. The library is only written when addToLibrary is true.",
        params: &[
            param("path", "string", false, "Directory to scan. Omit to use the host default."),
            param("addToLibrary", "boolean", false, "Write discovered games into the library. Default false."),
        ],
    },
    ToolDef {
        action: "game-details",
        title: "Game details",
        description: "Inspect one game: library record, resolved launch/runtime paths, scanner launch evidence, best start candidate and offline runtime state.",
        params: &[
            param("gameId", "string", false, "Library game id (game root path)."),
            param("path", "string", false, "Game directory when no gameId is known."),
            param("engine", "string", false, "Engine id to resolve instead of the stored one."),
        ],
    },
    ToolDef {
        action: "prepare-runtime",
        title: "Prepare runtime",
        description: "Check or prepare the runtime component for a game or component. Reports none/installed/download-required. allowDownload defaults to false.",
        params: &[
            param("gameId", "string", false, "Library game id."),
            param("path", "string", false, "Game directory."),
            param("componentId", "string", false, "Runtime component id instead of a game."),
            param("engine", "string", false, "Engine id override."),
            param("source", "string", false, "project (default), official or custom."),
            param("manifestUri", "string", false, "Manifest URI for official/custom sources."),
            param("allowDownload", "boolean", false, "Allow a real download. Default false."),
        ],
    },
    ToolDef {
        action: "install",
        title: "Install runtime",
        description: "Install one runtime component through the real RuntimeComponentManager and return its install state.",
        params: &[
            param("componentId", "string", true, "Runtime component id."),
            param("source", "string", false, "project (default), official or custom."),
            param("manifestUri", "string", false, "Manifest URI for official/custom sources."),
            param("allowDownload", "boolean", false, "Allow a real download. Default true."),
        ],
    },
    ToolDef {
        action: "update",
        title: "Update runtime",
        description: "Update one runtime component and report updateAvailable plus previous/installed versions.",
        params: &[
            param("componentId", "string", true, "Runtime component id."),
            param("source", "string", false, "project (default), official or custom."),
            param("manifestUri", "string", false, "Manifest URI for official/custom sources."),
        ],
    },
    ToolDef {
        action: "search",
        title: "Search official catalog",
        description: "Search the configured official game catalog. An empty query returns every configured source with its assets.",
        params: &[
            param("query", "string", false, "Catalog query. Empty lists every configured source."),
            param("refresh", "boolean", false, "Refresh cached catalog data. Default false."),
        ],
    },
    ToolDef {
        action: "download-game",
        title: "Download catalog asset",
        description: "Queue one usable official catalog asset through the host download service. usable:false assets are refused with their reason.",
        params: &[
            param("sourceId", "string", true, "Official catalog source id."),
            param("assetName", "string", true, "Asset name from the search result."),
        ],
    },
    ToolDef {
        action: "download-tasks",
        title: "List catalog download tasks",
        description: "List official game download tasks with their current state.",
        params: &[],
    },
    ToolDef {
        action: "pause-download",
        title: "Pause catalog download",
        description: "Pause one official game download task.",
        params: &[param("taskId", "string", true, "Official download task id.")],
    },
    ToolDef {
        action: "resume-download",
        title: "Resume catalog download",
        description: "Resume one paused official game download task.",
        params: &[param("taskId", "string", true, "Official download task id.")],
    },
    ToolDef {
        action: "cancel-download",
        title: "Cancel catalog download",
        description: "Cancel one official game download task.",
        params: &[param("taskId", "string", true, "Official download task id.")],
    },
    ToolDef {
        action: "import-download",
        title: "Import catalog download",
        description: "Import a completed official download into the library. The imported game stays not_verified until it is really launched.",
        params: &[param("taskId", "string", true, "Official download task id.")],
    },
    ToolDef {
        action: "status",
        title: "Launcher status",
        description: "Launcher identity, per-component offline runtime install state and live automation sessions.",
        params: &[],
    },
    ToolDef {
        action: "launch",
        title: "Launch game",
        description: "Ask the running app to launch a library game through the same path as the UI. dispatchAccepted is not render evidence; gameRendered stays false.",
        params: &[
            param("gameId", "string", false, "Library game id (game root path)."),
            param("path", "string", false, "Game directory when no gameId is known."),
            param("engine", "string", false, "Engine id override."),
            param("requireRuntimeReady", "boolean", false, "Fail fast unless the host runtime probe succeeded."),
            param("requireRenderEvidence", "boolean", false, "Request first-frame evidence. Currently answers unsupported."),
        ],
    },
    ToolDef {
        action: "session",
        title: "Session detail",
        description: "Read one automation session record and its ordered phase timeline.",
        params: &[param("sessionId", "string", true, "Session id returned by launch.")],
    },
    ToolDef {
        action: "logs",
        title: "Session logs",
        description: "Read the ordered log entries of one automation session.",
        params: &[
            param("sessionId", "string", true, "Session id returned by launch."),
            param("limit", "integer", false, "Entry count 1..500. Default 100."),
        ],
    },
    ToolDef {
        action: "stop",
        title: "Stop game",
        description: "Stop a game session by sessionId or gameId through the host stop path.",
        params: &[
            param("sessionId", "string", false, "Session id to stop."),
            param("gameId", "string", false, "Game id whose session should stop."),
        ],
    },
    ToolDef {
        action: "diagnostics",
        title: "Diagnostics",
        description: "Platform, runtime, engine and scanner diagnostics with explicit unverified markers.",
        params: &[],
    },
    ToolDef {
        action: "resource-catalog",
        title: "Resource catalog",
        description: "Browse the merged resource catalog. providers defaults to every configured provider (VNDB, DLsite, NextMoe); pages sets a per-provider page; the result carries nextPages.",
        params: &[
            param("query", "string", false, "Free-text catalog filter."),
            param("providers", "string[]", false, "Provider ids to merge. Omit for all configured providers."),
            param("page", "integer", false, "One-based page number applied to every provider."),
            param("pages", "object", false, "Per-provider page numbers, for example {\"dlsite\": 2}."),
            param("limit", "integer", false, "Items per provider, 1..100. Default 20."),
            param("tagId", "string", false, "Provider tag filter."),
            param("site", "string", false, "Provider site selector for providers that expose one."),
        ],
    },
    ToolDef {
        action: "resource-detail",
        title: "Resource detail",
        description: "Read one resource record from a catalog provider.",
        params: &[
            param("provider", "string", true, "Provider id."),
            param("id", "string", true, "Provider resource id."),
            param("site", "string", false, "Provider site selector for providers that expose one."),
        ],
    },
    ToolDef {
        action: "resource-guides",
        title: "Resource guides",
        description: "id reads one guide, workId lists the guides of one work, and neither lists walkthrough works filtered by query. cursor continues the directory.",
        params: &[
            param("id", "string", false, "Guide id whose detail is wanted."),
            param("workId", "string", false, "Resource id whose guide list is wanted."),
            param("query", "string", false, "Free-text filter for the walkthrough work directory."),
            param("cursor", "string", false, "Opaque cursor from the previous directory page."),
            param("limit", "integer", false, "Guides per work page, 1..100. Default 30."),
        ],
    },
    ToolDef {
        action: "resource-sources",
        title: "Resource sources",
        description: "List the resource providers configured in the app.",
        params: &[],
    },
    ToolDef {
        action: "resource-search",
        title: "Start resource search",
        description: "Start a resource search job and return jobId. With no sources it sweeps every configured source and the SearchGal main mirror; non-empty sources are exact. Poll with resource-search-status.",
        params: &[
            param("query", "string", true, "Main search title."),
            param("aliases", "string[]", false, "Alternate titles; every alias is swept once."),
            param("sources", "string[]", false, "Exact source ids. Omit or leave empty for the full default sweep."),
            param("maxParallel", "integer", false, "Parallel sources 1..64. Omit to use the configured default."),
        ],
    },
    ToolDef {
        action: "resource-search-status",
        title: "Resource search status",
        description: "Poll a resource search job. Finished sources are reported as they answer.",
        params: &[param("jobId", "integer", true, "Numeric jobId from resource-search.")],
    },
    ToolDef {
        action: "resource-search-cancel",
        title: "Cancel resource search",
        description: "Cancel a resource search job, and by default release its terminal state so the id can be reclaimed.",
        params: &[
            param("jobId", "integer", true, "Numeric jobId from resource-search."),
            param("release", "boolean", false, "Release the job after cancelling. Default true."),
        ],
    },
    ToolDef {
        action: "resource-download",
        title: "Start resource download",
        description: "Queue a resource download from a provider URL. Returns the download id and initial state.",
        params: &[
            param("sourceId", "string", true, "Resource provider or source id."),
            param("url", "string", true, "Download URL from the resource search result."),
            param("title", "string", false, "Display title for the download."),
        ],
    },
    ToolDef {
        action: "resource-downloads",
        title: "Resource downloads",
        description: "List resource downloads, or read one download when id (dN) is present.",
        params: &[param("id", "string", false, "Download id such as d1. Omit to list every download.")],
    },
    ToolDef {
        action: "resource-download-control",
        title: "Control resource download",
        description: "Pause, resume, retry or cancel one resource download.",
        params: &[
            param("id", "string", true, "Download id such as d1."),
            param("operation", "download-operation", true, "One of pause, resume, retry or cancel."),
        ],
    },
    ToolDef {
        action: "resource-import",
        title: "Import resource download",
        description: "Import a completed resource download into the game library.",
        params: &[
            param("id", "string", true, "Download id such as d1."),
            param("engine", "string", false, "Engine id override."),
            param("title", "string", false, "Library title override."),
        ],
    },
    ToolDef {
        action: "package-game",
        title: "Package game",
        description: "Queue an Android APK build from a local game file or directory and return its string jobId. Poll with package-status. Packaging success is not launch evidence.",
        params: &[
            param("path", "string", false, "Local game file or directory. Required unless gameId is given."),
            param("gameId", "string", false, "Alias for path; if both are sent they must be identical."),
            param("title", "string", false, "Package title override."),
            param("engine", "string", false, "Engine id override."),
            param("abi", "string", false, "One Android ABI. Default arm64-v8a."),
            param("entryPath", "string", false, "Entry executable relative to the game root."),
            param("outputDirectory", "string", false, "Directory that receives the package."),
            param("virtualControlProfile", "object", false, "Optional virtual control profile using the existing GameLauncher key-mapping JSON."),
        ],
    },
    ToolDef {
        action: "package-status",
        title: "Packaging status",
        description: "Read Android APK packaging job progress, artifact path and error.",
        params: &[param("jobId", "string", true, "String jobId returned by package-game.")],
    },
];

fn type_schema(kind: &str) -> Value {
    match kind {
        "string[]" => json!({"type": "array", "items": {"type": "string"}}),
        "download-operation" => {
            json!({"type": "string", "enum": ["pause", "resume", "retry", "cancel"]})
        }
        other => json!({"type": other}),
    }
}

fn tool_name(def: &ToolDef) -> String {
    format!("{TOOL_PREFIX}{}", def.action)
}

fn tool_json(def: &ToolDef) -> Value {
    let mut properties = Map::new();
    let mut required: Vec<Value> = Vec::new();
    for parameter in def.params {
        let mut schema = type_schema(parameter.kind);
        if let Some(object) = schema.as_object_mut() {
            object.insert(
                "description".to_string(),
                Value::String(parameter.description.to_string()),
            );
        }
        properties.insert(parameter.name.to_string(), schema);
        if parameter.required {
            required.push(Value::String(parameter.name.to_string()));
        }
    }
    json!({
        "name": tool_name(def),
        "title": def.title,
        "description": def.description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        }
    })
}

/// Every advertised tool: one per action plus the generic escape hatch.
pub fn tools_json() -> Value {
    let mut tools: Vec<Value> = TOOLS.iter().map(tool_json).collect();
    tools.push(json!({
        "name": CALL_TOOL,
        "title": "Run any action",
        "description": "Escape hatch equivalent to `gamelauncher <action> --arg key=value`: run any v1 action by name. Prefer the dedicated gamelauncher_<action> tools.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "description": format!("One v1 action: {}", ACTIONS.join(", ")),
                },
                "arguments": {
                    "type": "object",
                    "description": "Action arguments, identical to the CLI --arg key=value map.",
                }
            },
            "required": ["action"],
            "additionalProperties": false,
        }
    }));
    Value::Array(tools)
}

fn initialize_result(params: Option<&Value>) -> Value {
    let requested = params
        .and_then(|params| params.get("protocolVersion"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let negotiated = if MCP_SUPPORTED_PROTOCOL_VERSIONS.contains(&requested) {
        requested
    } else {
        MCP_PROTOCOL_VERSION
    };
    json!({
        "protocolVersion": negotiated,
        "capabilities": {"tools": {"listChanged": false}},
        "serverInfo": {
            "name": "gamelauncher",
            "title": "GameLauncher automation",
            "version": env!("CARGO_PKG_VERSION"),
        },
        "instructions": "All tools forward to the running GameLauncher application over loopback HTTP. Do not call launch expecting render proof: dispatchAccepted only means the command was accepted. Call gamelauncher_capabilities first to see which actions the running host supports."
    })
}

/// One JSON-RPC response line. `id` is echoed exactly as received.
fn send_result(output: &mut dyn Write, id: &Value, result: Value) -> std::io::Result<()> {
    let line = json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string();
    writeln!(output, "{line}")?;
    output.flush()
}

fn send_error(output: &mut dyn Write, id: &Value, code: i64, message: &str) -> std::io::Result<()> {
    let line = json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message},
    })
    .to_string();
    writeln!(output, "{line}")?;
    output.flush()
}

fn tool_result(action: &str, body: &str, status: u16) -> Value {
    let envelope: Value = serde_json::from_str(body).unwrap_or_else(|error| {
        json!({
            "ok": false,
            "action": action,
            "result": Value::Null,
            "error": {
                "code": "protocol_error",
                "message": format!("HTTP {status} response was not a JSON envelope: {error}"),
                "details": {},
                "retryable": false,
            }
        })
    });
    let ok = status == 200 && envelope.get("ok").and_then(Value::as_bool) == Some(true);
    let text = if ok {
        envelope
            .get("result")
            .map(|result| result.to_string())
            .unwrap_or_else(|| envelope.to_string())
    } else {
        let code = envelope
            .get("error")
            .and_then(|error| error.get("code"))
            .and_then(Value::as_str)
            .unwrap_or("protocol_error");
        let message = envelope
            .get("error")
            .and_then(|error| error.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("the automation server returned no error message");
        format!("{action} failed [{code}]: {message}")
    };
    json!({
        "content": [{"type": "text", "text": text}],
        "structuredContent": envelope,
        "isError": !ok,
    })
}

fn transport_tool_result(action: &str, error: &TransportError) -> Value {
    json!({
        "content": [{
            "type": "text",
            "text": format!(
                "{action} transport failure: {error}. Is GameLauncher running with its automation server enabled on this loopback port?"
            ),
        }],
        "structuredContent": {
            "ok": false,
            "action": action,
            "result": Value::Null,
            "error": {
                "code": "transport_failure",
                "message": error.to_string(),
                "details": {},
                "retryable": true,
            }
        },
        "isError": true,
    })
}

fn is_supported_action(action: &str) -> bool {
    ACTIONS.contains(&action)
}

/// Executes one `tools/call`. Protocol-level problems return `Err`, tool
/// failures return an `isError: true` result with the real server envelope.
fn call_tool(options: &CliOptions, params: &Value) -> Result<Value, (i64, String)> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or((-32602, "tools/call requires a string \"name\"".to_string()))?;
    let arguments = match params.get("arguments") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(object)) => object.clone(),
        Some(_) => {
            return Err((
                -32602,
                "tools/call \"arguments\" must be a JSON object".to_string(),
            ))
        }
    };

    let (action, arguments) = if name == CALL_TOOL {
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|action| !action.is_empty())
            .ok_or((-32602, format!("{CALL_TOOL} requires a string \"action\"")))?
            .to_string();
        if !is_supported_action(&action) {
            return Err((
                -32602,
                format!(
                    "unknown action {action}; supported actions: {}",
                    ACTIONS.join(", ")
                ),
            ));
        }
        let mut forwarded = Map::new();
        if let Some(Value::Object(inner)) = arguments.get("arguments") {
            forwarded = inner.clone();
        } else if arguments.contains_key("arguments") {
            return Err((
                -32602,
                format!("{CALL_TOOL} \"arguments\" must be a JSON object"),
            ));
        }
        (action, forwarded)
    } else {
        let def = TOOLS
            .iter()
            .find(|def| tool_name(def) == name)
            .ok_or((-32602, format!("unknown tool {name}")))?;
        (def.action.to_string(), arguments)
    };

    let body = super::build_command_json(&action, &arguments, None);
    match send_http(options, "POST", COMMAND_PATH, Some(&body)) {
        Ok(response) => Ok(tool_result(&action, &response.body, response.status)),
        Err(error) => Ok(transport_tool_result(&action, &error)),
    }
}

/// Serves the MCP stdio transport until stdin reaches EOF.
pub fn run_mcp(
    options: &CliOptions,
    input: &mut dyn Read,
    output: &mut dyn Write,
    stderr: &mut dyn Write,
) -> i32 {
    let mut reader = BufReader::new(input);
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => return EXIT_OK,
            Ok(_) => {}
            Err(error) => {
                let _ = writeln!(stderr, "gamelauncher mcp: cannot read stdin: {error}");
                return EXIT_TRANSPORT;
            }
        }
        let text = line.trim();
        if text.is_empty() {
            continue;
        }
        let message: Value = match serde_json::from_str(text) {
            Ok(message) => message,
            Err(error) => {
                if send_error(
                    output,
                    &Value::Null,
                    -32700,
                    &format!("parse error: {error}"),
                )
                .is_err()
                {
                    return EXIT_TRANSPORT;
                }
                continue;
            }
        };
        if text.len() > MAX_REQUEST_BYTES {
            if send_error(
                output,
                message.get("id").unwrap_or(&Value::Null),
                -32600,
                "JSON-RPC message exceeds the 1 MiB limit",
            )
            .is_err()
            {
                return EXIT_TRANSPORT;
            }
            continue;
        }

        let id = message.get("id").cloned();
        let Some(id) = id else {
            // Notifications never get a response. `notifications/initialized`
            // and `notifications/cancelled` need no server state.
            continue;
        };
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            if send_error(output, &id, -32600, "request requires a string \"method\"").is_err() {
                return EXIT_TRANSPORT;
            }
            continue;
        };
        let params = message.get("params");
        let write_result = match method {
            "initialize" => send_result(output, &id, initialize_result(params)),
            "ping" => send_result(output, &id, json!({})),
            "tools/list" => send_result(output, &id, json!({"tools": tools_json()})),
            "tools/call" => match params {
                Some(params) => match call_tool(options, params) {
                    Ok(result) => send_result(output, &id, result),
                    Err((code, message)) => send_error(output, &id, code, &message),
                },
                None => send_error(output, &id, -32602, "tools/call requires params"),
            },
            other => send_error(output, &id, -32601, &format!("method not found: {other}")),
        };
        if write_result.is_err() {
            let _ = writeln!(stderr, "gamelauncher mcp: cannot write stdout");
            return EXIT_TRANSPORT;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_every_action_has_exactly_one_stable_tool() {
        assert_eq!(TOOLS.len(), ACTIONS.len());
        for action in ACTIONS {
            let matching = TOOLS.iter().filter(|def| def.action == *action).count();
            assert_eq!(matching, 1, "action {action} needs exactly one tool");
        }
        let tools = tools_json();
        let tools = tools.as_array().expect("tools array");
        let names: Vec<&str> = tools
            .iter()
            .map(|tool| tool["name"].as_str().expect("tool name"))
            .collect();
        assert!(names.contains(&"gamelauncher_resource-search"));
        assert!(names.contains(&"gamelauncher_package-game"));
        for def in TOOLS {
            let name = tool_name(def);
            assert_eq!(
                names
                    .iter()
                    .filter(|candidate| **candidate == name.as_str())
                    .count(),
                1,
                "tool {name} must be advertised exactly once"
            );
        }
        assert_eq!(
            names.iter().filter(|name| **name == CALL_TOOL).count(),
            1,
            "generic escape hatch must be advertised exactly once"
        );
        assert_eq!(
            names.len(),
            TOOLS.len() + 1
        );
    }

    #[test]
    fn test_initialize_negotiates_supported_versions() {
        let known = json!({"protocolVersion": "2024-11-05"});
        assert_eq!(
            initialize_result(Some(&known))["protocolVersion"],
            Value::String("2024-11-05".to_string())
        );
        let unknown = json!({"protocolVersion": "1999-01-01"});
        assert_eq!(
            initialize_result(Some(&unknown))["protocolVersion"],
            Value::String(MCP_PROTOCOL_VERSION.to_string())
        );
        assert!(initialize_result(None)["capabilities"]["tools"].is_object());
    }

    #[test]
    fn test_resource_and_package_schemas_follow_the_dart_contract() {
        let tools = tools_json();
        let tools = tools.as_array().expect("tools array");
        let find = |name: &str| {
            tools
                .iter()
                .find(|tool| tool["name"] == name)
                .unwrap_or_else(|| panic!("missing {name}"))
        };

        let catalog = find("gamelauncher_resource-catalog");
        assert_eq!(
            catalog["inputSchema"]["properties"]["providers"]["type"],
            "array"
        );
        assert_eq!(
            catalog["inputSchema"]["properties"]["pages"]["type"],
            "object"
        );
        assert!(catalog["inputSchema"]["properties"].get("cursor").is_none());

        let guides = find("gamelauncher_resource-guides");
        assert!(guides["inputSchema"]["properties"].get("workId").is_some());

        let cancel = find("gamelauncher_resource-search-cancel");
        assert_eq!(
            cancel["inputSchema"]["properties"]["release"]["type"],
            "boolean"
        );

        let control = find("gamelauncher_resource-download-control");
        assert_eq!(
            control["inputSchema"]["properties"]["operation"]["enum"],
            json!(["pause", "resume", "retry", "cancel"])
        );

        let status = find("gamelauncher_package-status");
        assert_eq!(
            status["inputSchema"]["properties"]["jobId"]["type"],
            "string"
        );
        assert_eq!(status["inputSchema"]["required"], json!(["jobId"]));
    }
}
