//! Native business layer for the AI workbench.
//!
//! The module owns configuration, DPAPI-protected credentials, a bounded
//! OpenAI-compatible tool-calling client, and a review-first project workspace.
//! It only reports operations that really ran: a staged change exists after it
//! is persisted, and an applied change exists after its target file was backed
//! up and replaced. This layer does not claim to activate launcher runtime
//! features that have not been integrated by the host application.

use std::{
    collections::HashSet,
    fmt,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use crate::state::app_data_dir;

pub const DEFAULT_ENDPOINT: &str = "https://api.deepseek.com";
pub const DEFAULT_MODEL: &str = "deepseek-chat";
pub const DEFAULT_TEMPERATURE: f64 = 0.2;
pub const DEFAULT_MAX_TOOL_ROUNDS: u32 = 6;
pub const CONFIG_FILE_NAME: &str = "ai-workbench.json";
pub const SECRET_FILE_NAME: &str = "ai-workbench-secret.json";
pub const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_CREDENTIAL_BYTES: usize = 2048;

const MAX_CONFIG_BYTES: usize = 64 * 1024;
const MAX_REQUEST_BYTES: usize = 4 * 1024 * 1024;
const MAX_TEXT_FILE_BYTES: usize = 2 * 1024 * 1024;
const MAX_STAGED_TEXT_BYTES: usize = 4 * 1024 * 1024;
const MAX_STAGED_STATE_BYTES: usize = 8 * 1024 * 1024;
const MAX_STAGED_CHANGES: usize = 128;
const MAX_BACKUP_BYTES: usize = 8 * 1024 * 1024;
const MAX_INSPECT_FILES: usize = 80;
const MAX_INSPECT_SCAN_ENTRIES: usize = 20_000;
const MAX_TRANSLATION_REPLACEMENTS: usize = 200;
const MAX_CONTROLS: usize = 48;
const MAX_TOOL_CALLS_PER_ROUND: usize = 12;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
const METADATA_DIR: &str = ".gamelaucher";
const STAGED_STATE_FILE: &str = ".gamelaucher/ai-workbench-staged.json";
const VIRTUAL_CONTROLS_FILE: &str = ".gamelaucher/virtual-controls.json";
const PROJECT_MANIFEST_FILE: &str = ".gamelaucher/ai-project.json";
const STAGED_SCHEMA: &str = "gamelaucher.ai-workbench.staged.v1";
const SECRET_SCHEMA: &str = "gamelaucher.ai-workbench.secret.v1";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AiWorkbenchError {
    pub code: String,
    pub message: String,
}

impl AiWorkbenchError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    fn tool_value(&self) -> Value {
        json!({
            "status": "error",
            "code": self.code,
            "message": self.message,
        })
    }
}

impl fmt::Display for AiWorkbenchError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for AiWorkbenchError {}

pub type AiWorkbenchResult<T> = Result<T, AiWorkbenchError>;

fn error(code: &str, message: impl Into<String>) -> AiWorkbenchError {
    AiWorkbenchError::new(code, message)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AiWorkbenchConfig {
    pub endpoint: String,
    pub model: String,
    pub temperature: f64,
    pub max_tool_rounds: u32,
}

impl Default for AiWorkbenchConfig {
    fn default() -> Self {
        Self {
            endpoint: DEFAULT_ENDPOINT.to_owned(),
            model: DEFAULT_MODEL.to_owned(),
            temperature: DEFAULT_TEMPERATURE,
            max_tool_rounds: DEFAULT_MAX_TOOL_ROUNDS,
        }
    }
}

impl AiWorkbenchConfig {
    pub fn default_path() -> PathBuf {
        app_data_dir().join(CONFIG_FILE_NAME)
    }

    pub fn normalized(&self) -> Self {
        let endpoint = self.endpoint.trim();
        let model = self.model.trim();
        let temperature = if self.temperature.is_finite() {
            self.temperature.clamp(0.0, 2.0)
        } else {
            DEFAULT_TEMPERATURE
        };
        Self {
            endpoint: if endpoint.is_empty() {
                DEFAULT_ENDPOINT.to_owned()
            } else {
                endpoint.to_owned()
            },
            model: if model.is_empty() {
                DEFAULT_MODEL.to_owned()
            } else {
                model.to_owned()
            },
            temperature,
            max_tool_rounds: self.max_tool_rounds.clamp(1, 12),
        }
    }

    pub fn validate(&self) -> AiWorkbenchResult<()> {
        let endpoint = self.endpoint.trim();
        if endpoint.is_empty() {
            return Err(error("config_endpoint_invalid", "API 地址不能为空。"));
        }
        let model = self.model.trim();
        if model.is_empty() {
            return Err(error("config_model_invalid", "模型名称不能为空。"));
        }
        if model.chars().count() > 200 || model.chars().any(|character| character.is_control()) {
            return Err(error("config_model_invalid", "模型名称格式无效。"));
        }
        if !self.temperature.is_finite() || !(0.0..=2.0).contains(&self.temperature) {
            return Err(error(
                "config_temperature_invalid",
                "temperature 必须在 0 到 2 之间。",
            ));
        }
        if !(1..=12).contains(&self.max_tool_rounds) {
            return Err(error(
                "config_tool_rounds_invalid",
                "maxToolRounds 必须在 1 到 12 之间。",
            ));
        }
        resolve_chat_completions_url(endpoint)?;
        Ok(())
    }

    pub fn chat_completions_url(&self) -> AiWorkbenchResult<Url> {
        resolve_chat_completions_url(&self.endpoint)
    }

    pub fn load_default() -> AiWorkbenchResult<Self> {
        Self::load(&Self::default_path())
    }

    pub fn load(path: &Path) -> AiWorkbenchResult<Self> {
        let bytes = match read_file_bounded(path, MAX_CONFIG_BYTES, "config_too_large") {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Ok(Self::default()),
            Err(caught) => {
                return Err(error(
                    "config_read_failed",
                    format!("无法读取 AI 配置：{}", caught.message),
                ));
            }
        };
        let parsed: Self = serde_json::from_slice(&bytes)
            .map_err(|_| error("config_invalid", "AI 配置文件格式无效。"))?;
        let normalized = parsed.normalized();
        normalized.validate().map_err(|caught| {
            error("config_invalid", format!("AI 配置无效：{}", caught.message))
        })?;
        Ok(normalized)
    }

    pub fn save_default(&self) -> AiWorkbenchResult<()> {
        self.save(&Self::default_path())
    }

    pub fn save(&self, path: &Path) -> AiWorkbenchResult<()> {
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(&self.normalized())
            .map_err(|_| error("config_encode_failed", "无法编码 AI 配置。"))?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|caught| {
                error(
                    "config_write_failed",
                    format!("无法创建 AI 配置目录：{caught}"),
                )
            })?;
        }
        atomic_write(path, &bytes)
            .map_err(|caught| error("config_write_failed", format!("无法保存 AI 配置：{caught}")))
    }
}

pub fn resolve_chat_completions_url(raw: &str) -> AiWorkbenchResult<Url> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(error("endpoint_invalid", "API 地址不能为空。"));
    }
    let mut url =
        Url::parse(trimmed).map_err(|_| error("endpoint_invalid", "API 地址格式无效。"))?;
    if url.host_str().is_none() {
        return Err(error("endpoint_invalid", "API 地址缺少主机名。"));
    }
    if url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(error(
            "endpoint_invalid",
            "API 地址不能包含查询参数、片段或用户信息。",
        ));
    }
    let scheme = url.scheme().to_ascii_lowercase();
    let host = url
        .host_str()
        .unwrap_or_default()
        .trim_matches(['[', ']'])
        .to_ascii_lowercase();
    let loopback = matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1");
    if scheme != "https" && !(scheme == "http" && loopback) {
        return Err(error(
            "endpoint_insecure",
            "远程 API 必须使用 HTTPS，HTTP 仅允许本机回环地址。",
        ));
    }
    let current_path = url.path().trim_end_matches('/');
    let next_path = if current_path.ends_with("/chat/completions") {
        current_path.to_owned()
    } else if current_path.ends_with("/v1") {
        format!("{current_path}/chat/completions")
    } else {
        format!("{current_path}/v1/chat/completions")
    };
    url.set_path(&next_path);
    Ok(url)
}

fn redacted_endpoint(raw: &str) -> String {
    let Ok(mut url) = Url::parse(raw.trim()) else {
        return "configured".to_owned();
    };
    url.set_query(None);
    url.set_fragment(None);
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.to_string().trim_end_matches('/').to_owned()
}

#[derive(Debug)]
pub struct AiWorkbenchSecretStore {
    path: PathBuf,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SecretFile {
    schema: String,
    ciphertext: String,
}

impl AiWorkbenchSecretStore {
    pub fn default_store() -> Self {
        Self::at(app_data_dir().join(SECRET_FILE_NAME))
    }

    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn read_api_key(&self) -> AiWorkbenchResult<Option<String>> {
        let bytes = match read_file_bounded(&self.path, 32 * 1024, "secret_file_too_large") {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Ok(None),
            Err(_) => {
                return Err(error("secret_read_failed", "读取 API 凭据失败。"));
            }
        };
        let file: SecretFile = serde_json::from_slice(&bytes)
            .map_err(|_| error("secret_invalid", "已保存的 API 凭据格式无效。"))?;
        if file.schema != SECRET_SCHEMA {
            return Err(error("secret_invalid", "已保存的 API 凭据版本无效。"));
        }
        let encrypted = decode_hex(&file.ciphertext)
            .map_err(|_| error("secret_invalid", "已保存的 API 凭据格式无效。"))?;
        let plain = unprotect(&encrypted)
            .map_err(|_| error("secret_unprotect_failed", "读取 API 凭据失败。"))?;
        if plain.len() > MAX_CREDENTIAL_BYTES {
            return Err(error("secret_invalid", "已保存的 API 凭据超过大小限制。"));
        }
        let value = String::from_utf8(plain)
            .map_err(|_| error("secret_invalid", "已保存的 API 凭据不是有效的 UTF-8。"))?;
        let trimmed = value.trim();
        if trimmed.is_empty() {
            Ok(None)
        } else {
            Ok(Some(trimmed.to_owned()))
        }
    }

    pub fn write_api_key(&self, credential: &str) -> AiWorkbenchResult<()> {
        let normalized = credential.trim();
        if normalized.is_empty() {
            return Ok(());
        }
        if normalized.len() > MAX_CREDENTIAL_BYTES {
            return Err(error("secret_too_large", "API 凭据不能超过 2048 字节。"));
        }
        let encrypted = protect(normalized.as_bytes())
            .map_err(|_| error("secret_protect_failed", "保存 API 凭据失败。"))?;
        let file = SecretFile {
            schema: SECRET_SCHEMA.to_owned(),
            ciphertext: encode_hex(&encrypted),
        };
        let bytes = serde_json::to_vec_pretty(&file)
            .map_err(|_| error("secret_encode_failed", "无法编码 API 凭据文件。"))?;
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)
                .map_err(|_| error("secret_write_failed", "无法创建凭据目录。"))?;
        }
        atomic_write(&self.path, &bytes)
            .map_err(|_| error("secret_write_failed", "保存 API 凭据失败。"))
    }

    pub fn delete_api_key(&self) -> AiWorkbenchResult<()> {
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(caught) if caught.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(error("secret_delete_failed", "删除 API 凭据失败。")),
        }
    }
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(text, "{byte:02x}");
    }
    text
}

fn decode_hex(text: &str) -> Result<Vec<u8>, ()> {
    if !text.len().is_multiple_of(2) || text.len() > 128 * 1024 {
        return Err(());
    }
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).map_err(|_| ()))
        .collect()
}

#[cfg(target_os = "windows")]
fn protect(plain: &[u8]) -> Result<Vec<u8>, ()> {
    dpapi(plain, true)
}

#[cfg(target_os = "windows")]
fn unprotect(encrypted: &[u8]) -> Result<Vec<u8>, ()> {
    dpapi(encrypted, false)
}

#[cfg(not(target_os = "windows"))]
fn protect(_plain: &[u8]) -> Result<Vec<u8>, ()> {
    Err(())
}

#[cfg(not(target_os = "windows"))]
fn unprotect(_encrypted: &[u8]) -> Result<Vec<u8>, ()> {
    Err(())
}

#[cfg(target_os = "windows")]
fn dpapi(input: &[u8], encrypt: bool) -> Result<Vec<u8>, ()> {
    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }
    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(
            data_in: *const DataBlob,
            description: *const u16,
            optional_entropy: *const DataBlob,
            reserved: *mut core::ffi::c_void,
            prompt: *const core::ffi::c_void,
            flags: u32,
            data_out: *mut DataBlob,
        ) -> i32;
        fn CryptUnprotectData(
            data_in: *const DataBlob,
            description: *mut *mut u16,
            optional_entropy: *const DataBlob,
            reserved: *mut core::ffi::c_void,
            prompt: *const core::ffi::c_void,
            flags: u32,
            data_out: *mut DataBlob,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(memory: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    }
    let input_blob = DataBlob {
        cb_data: u32::try_from(input.len()).map_err(|_| ())?,
        pb_data: input.as_ptr().cast_mut(),
    };
    let mut output = DataBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    let ok = unsafe {
        if encrypt {
            CryptProtectData(
                &input_blob,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null(),
                0x1,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input_blob,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null(),
                0x1,
                &mut output,
            )
        }
    };
    if ok == 0 || output.pb_data.is_null() {
        return Err(());
    }
    let bytes =
        unsafe { std::slice::from_raw_parts(output.pb_data, output.cb_data as usize).to_vec() };
    unsafe {
        LocalFree(output.pb_data.cast());
    }
    Ok(bytes)
}

fn read_file_bounded(
    path: &Path,
    max_bytes: usize,
    too_large_code: &str,
) -> AiWorkbenchResult<Option<Vec<u8>>> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(caught) if caught.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(caught) => {
            return Err(error(
                "file_read_failed",
                format!("无法读取文件元数据：{caught}"),
            ));
        }
    };
    if !metadata.is_file() {
        return Err(error("path_invalid", "目标不是普通文件。"));
    }
    if metadata.len() > max_bytes as u64 {
        return Err(error(too_large_code, "文件超过允许的大小上限。"));
    }
    let file = File::open(path)
        .map_err(|caught| error("file_read_failed", format!("无法打开文件：{caught}")))?;
    let mut bytes = Vec::new();
    file.take(max_bytes as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|caught| error("file_read_failed", format!("无法读取文件：{caught}")))?;
    if bytes.len() > max_bytes {
        return Err(error(too_large_code, "文件超过允许的大小上限。"));
    }
    Ok(Some(bytes))
}

fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "target has no parent")
    })?;
    let sequence = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temporary = parent.join(format!(
        ".aiwb-{}-{}-{sequence}.tmp",
        std::process::id(),
        now_millis()
    ));
    let write_result = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        replace_file(&temporary, path)
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    write_result
}

#[cfg(target_os = "windows")]
fn replace_file(temporary: &Path, destination: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(existing: *const u16, replacement: *const u16, flags: u32) -> i32;
    }
    let source: Vec<u16> = temporary.as_os_str().encode_wide().chain(Some(0)).collect();
    let target: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    let ok = unsafe {
        MoveFileExW(
            source.as_ptr(),
            target.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(target_os = "windows"))]
fn replace_file(temporary: &Path, destination: &Path) -> std::io::Result<()> {
    fs::rename(temporary, destination)
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

fn utc_now_iso() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let days = seconds.div_euclid(86_400);
    let within_day = seconds.rem_euclid(86_400);
    let hour = within_day / 3_600;
    let minute = (within_day % 3_600) / 60;
    let second = within_day % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn civil_from_days(days_since_epoch: i64) -> (i64, i64, i64) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    (year, month, day)
}

pub struct AiWorkbenchToolCatalog;

impl AiWorkbenchToolCatalog {
    pub const NAMES: [&'static str; 4] = [
        "inspect_game_project",
        "stage_virtual_controls",
        "stage_translation",
        "save_game_project",
    ];

    pub fn names() -> &'static [&'static str] {
        &Self::NAMES
    }

    pub fn chat_completions_tools() -> Value {
        json!([
            {
                "type": "function",
                "function": {
                    "name": "inspect_game_project",
                    "description": "Inspect bounded text files inside the selected launcher game project. Use this before proposing key mappings or translations.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "max_files": {
                                "type": "integer",
                                "description": "Maximum file entries to return, from 1 to 80."
                            },
                            "extensions": {
                                "type": "array",
                                "description": "Lowercase file extensions to inspect.",
                                "items": {"type": "string"}
                            }
                        },
                        "required": ["max_files", "extensions"],
                        "additionalProperties": false
                    }
                }
            },
            {
                "type": "function",
                "function": {
                    "name": "stage_virtual_controls",
                    "description": "Stage a launcher virtual-control profile for the selected game. The user reviews staged changes before they are applied.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "profile_name": {"type": "string"},
                            "controls": {
                                "type": "array",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "label": {"type": "string"},
                                        "type": {
                                            "type": "string",
                                            "enum": [
                                                "button",
                                                "joystick",
                                                "touchpad",
                                                "dpad",
                                                "group"
                                            ]
                                        },
                                        "action": {"type": "string"},
                                        "x": {"type": "number"},
                                        "y": {"type": "number"},
                                        "width": {"type": "number"},
                                        "height": {"type": "number"}
                                    },
                                    "required": [
                                        "label",
                                        "type",
                                        "action",
                                        "x",
                                        "y",
                                        "width",
                                        "height"
                                    ],
                                    "additionalProperties": false
                                }
                            }
                        },
                        "required": ["profile_name", "controls"],
                        "additionalProperties": false
                    }
                }
            },
            {
                "type": "function",
                "function": {
                    "name": "stage_translation",
                    "description": "Stage exact source-to-target text replacements in one UTF-8 game file. Paths are relative to the selected game root.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "relative_path": {"type": "string"},
                            "replacements": {
                                "type": "array",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "source": {"type": "string"},
                                        "target": {"type": "string"}
                                    },
                                    "required": ["source", "target"],
                                    "additionalProperties": false
                                }
                            }
                        },
                        "required": ["relative_path", "replacements"],
                        "additionalProperties": false
                    }
                }
            },
            {
                "type": "function",
                "function": {
                    "name": "save_game_project",
                    "description": "Stage GameLauncher AI project metadata for the selected game.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "notes": {"type": "string"}
                        },
                        "required": ["notes"],
                        "additionalProperties": false
                    }
                }
            }
        ])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiWorkbenchGame {
    pub title: String,
    pub root: PathBuf,
    pub engine: String,
    pub launch_target: Option<String>,
}

impl AiWorkbenchGame {
    pub fn new(
        root: impl Into<PathBuf>,
        title: impl Into<String>,
        engine: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            root: root.into(),
            engine: engine.into(),
            launch_target: None,
        }
    }

    pub fn with_launch_target(mut self, launch_target: Option<String>) -> Self {
        self.launch_target = launch_target
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        self
    }

    pub fn display_title(&self) -> String {
        let title = self.title.trim();
        if !title.is_empty() {
            return title.to_owned();
        }
        self.root
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or("未命名游戏")
            .to_owned()
    }

    pub fn engine_id(&self) -> &str {
        let engine = self.engine.trim();
        if engine.is_empty() { "unknown" } else { engine }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StagedChangeKind {
    VirtualControls,
    Translation,
    ProjectMetadata,
}

impl StagedChangeKind {
    fn label(self) -> &'static str {
        match self {
            Self::VirtualControls => "virtualControls",
            Self::Translation => "translation",
            Self::ProjectMetadata => "projectMetadata",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StagedPatch {
    pub id: String,
    pub kind: StagedChangeKind,
    pub summary: String,
    pub relative_path: String,
    pub preview: String,
    pub payload: Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedChange {
    pub id: String,
    pub kind: StagedChangeKind,
    pub path: String,
    pub summary: String,
    pub backup_path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiWorkbenchApplyReport {
    pub applied_count: usize,
    pub applied: Vec<AppliedChange>,
    pub project_manifest_path: String,
    pub backup_directory: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiWorkbenchTurnResult {
    pub answer: String,
    pub tool_events: Vec<String>,
    pub rounds: usize,
}

#[derive(Serialize, Deserialize)]
struct StagedFile {
    schema: String,
    changes: Vec<StagedPatch>,
}

pub struct AiWorkbenchWorkspace {
    game: AiWorkbenchGame,
    root: PathBuf,
    staged: Vec<StagedPatch>,
    next_id: u64,
}

impl AiWorkbenchWorkspace {
    pub fn open(game: AiWorkbenchGame) -> AiWorkbenchResult<Self> {
        let root = canonical_game_root(&game.root)?;
        let mut canonical_game = game;
        canonical_game.root = root.clone();
        let staged = load_staged_changes(&root)?;
        let next_id = (staged.len() as u64).saturating_add(1);
        Ok(Self {
            game: canonical_game,
            root,
            staged,
            next_id,
        })
    }

    pub fn new(game: AiWorkbenchGame) -> AiWorkbenchResult<Self> {
        Self::open(game)
    }

    pub fn game(&self) -> &AiWorkbenchGame {
        &self.game
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn staged_changes(&self) -> &[StagedPatch] {
        &self.staged
    }

    pub fn execute_tool(&mut self, name: &str, arguments: &Value) -> AiWorkbenchResult<Value> {
        match name {
            "inspect_game_project" => self.inspect_project(arguments),
            "stage_virtual_controls" => self.stage_virtual_controls(arguments),
            "stage_translation" => self.stage_translation(arguments),
            "save_game_project" => self.save_game_project(arguments),
            _ => Err(error("unknown_tool", format!("未知的 AI 工具：{name}"))),
        }
    }

    pub fn inspect_project(&self, arguments: &Value) -> AiWorkbenchResult<Value> {
        let map = arguments_object(arguments, "inspect_game_project")?;
        let max_files = match map.get("max_files") {
            None | Some(Value::Null) => 30,
            Some(Value::Number(number)) => number
                .as_u64()
                .unwrap_or(1)
                .clamp(1, MAX_INSPECT_FILES as u64)
                as usize,
            Some(_) => {
                return Err(error("arguments_invalid", "max_files 必须是整数。"));
            }
        };
        let default_extensions = editable_extensions();
        let extensions = match map.get("extensions") {
            None | Some(Value::Null) => default_extensions.clone(),
            Some(Value::Array(items)) => {
                let mut selected = HashSet::new();
                for item in items {
                    let Some(raw) = item.as_str() else {
                        continue;
                    };
                    let trimmed = raw.trim().to_ascii_lowercase();
                    let with_dot = if trimmed.starts_with('.') {
                        trimmed
                    } else {
                        format!(".{trimmed}")
                    };
                    if default_extensions.contains(&with_dot) {
                        selected.insert(with_dot);
                    }
                }
                if selected.is_empty() {
                    default_extensions
                } else {
                    selected
                }
            }
            Some(_) => {
                return Err(error("arguments_invalid", "extensions 必须是字符串数组。"));
            }
        };

        let mut queue = std::collections::VecDeque::from([self.root.clone()]);
        let mut files = Vec::new();
        let mut scanned = 0usize;
        let mut truncated = false;
        'scan: while let Some(directory) = queue.pop_front() {
            let entries = match fs::read_dir(&directory) {
                Ok(entries) => entries,
                Err(_) => continue,
            };
            let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
            entries.sort_by_key(|entry| entry.file_name());
            for entry in entries {
                scanned += 1;
                if scanned > MAX_INSPECT_SCAN_ENTRIES {
                    truncated = true;
                    break 'scan;
                }
                let path = entry.path();
                let file_type = match entry.file_type() {
                    Ok(file_type) => file_type,
                    Err(_) => continue,
                };
                if file_type.is_symlink() {
                    continue;
                }
                if file_type.is_dir() {
                    let Ok(canonical) = fs::canonicalize(&path) else {
                        continue;
                    };
                    if !canonical.starts_with(&self.root) {
                        continue;
                    }
                    let relative = path
                        .strip_prefix(&self.root)
                        .ok()
                        .and_then(|value| value.to_str())
                        .map(|value| value.replace('\\', "/"));
                    if relative.as_deref() == Some(METADATA_DIR) {
                        continue;
                    }
                    queue.push_back(path);
                    continue;
                }
                if !file_type.is_file() {
                    continue;
                }
                let Some(relative) = path
                    .strip_prefix(&self.root)
                    .ok()
                    .and_then(|value| value.to_str())
                else {
                    continue;
                };
                let relative = relative.replace('\\', "/");
                let extension = Path::new(&relative)
                    .extension()
                    .and_then(|value| value.to_str())
                    .map(|value| format!(".{}", value.to_ascii_lowercase()))
                    .unwrap_or_default();
                if !extensions.contains(&extension) {
                    continue;
                }
                let Ok(metadata) = entry.metadata() else {
                    continue;
                };
                if metadata.len() > MAX_TEXT_FILE_BYTES as u64 {
                    continue;
                }
                if files.len() >= max_files {
                    truncated = true;
                    break 'scan;
                }
                files.push(json!({
                    "relative_path": relative,
                    "bytes": metadata.len(),
                }));
            }
        }

        Ok(json!({
            "game": self.game.display_title(),
            "engine": self.game.engine_id(),
            "root": ".",
            "files": files,
            "truncated": truncated,
        }))
    }

    pub fn discard_change(&mut self, id: &str) -> AiWorkbenchResult<bool> {
        if !self.staged.iter().any(|patch| patch.id == id) {
            return Ok(false);
        }
        let next: Vec<_> = self
            .staged
            .iter()
            .filter(|patch| patch.id != id)
            .cloned()
            .collect();
        self.replace_staged(next)?;
        Ok(true)
    }

    pub fn discard_all(&mut self) -> AiWorkbenchResult<usize> {
        let count = self.staged.len();
        if count == 0 {
            return Ok(0);
        }
        self.replace_staged(Vec::new())?;
        Ok(count)
    }

    pub fn apply_change(
        &mut self,
        id: &str,
        config: &AiWorkbenchConfig,
    ) -> AiWorkbenchResult<AiWorkbenchApplyReport> {
        let selected: Vec<_> = self
            .staged
            .iter()
            .filter(|patch| patch.id == id)
            .cloned()
            .collect();
        if selected.is_empty() {
            return Err(error("change_not_found", "没有找到待应用的 AI 修改。"));
        }
        self.apply_selected(selected, config)
    }

    pub fn apply_all(
        &mut self,
        config: &AiWorkbenchConfig,
    ) -> AiWorkbenchResult<AiWorkbenchApplyReport> {
        if self.staged.is_empty() {
            return Err(error("no_changes", "没有待应用的 AI 修改。"));
        }
        self.apply_selected(self.staged.clone(), config)
    }

    fn save_game_project(&mut self, arguments: &Value) -> AiWorkbenchResult<Value> {
        let map = arguments_object(arguments, "save_game_project")?;
        let notes = map
            .get("notes")
            .and_then(Value::as_str)
            .ok_or_else(|| error("arguments_invalid", "notes 必须是字符串。"))?
            .trim()
            .to_owned();
        if notes.len() > 64 * 1024 {
            return Err(error("notes_too_large", "工程说明不能超过 64 KiB。"));
        }
        let id = self.new_change_id("project");
        let preview = if notes.is_empty() {
            "保存当前工具变更记录".to_owned()
        } else {
            truncate_chars(&notes, 400)
        };
        let patch = StagedPatch {
            id: id.clone(),
            kind: StagedChangeKind::ProjectMetadata,
            summary: "保存 AI 工程说明".to_owned(),
            relative_path: PROJECT_MANIFEST_FILE.to_owned(),
            preview,
            payload: json!({"notes": notes}),
        };
        self.stage_replacement(patch, None)?;
        Ok(json!({
            "status": "staged",
            "change_id": id,
            "requires_user_apply": true,
        }))
    }

    fn stage_virtual_controls(&mut self, arguments: &Value) -> AiWorkbenchResult<Value> {
        let map = arguments_object(arguments, "stage_virtual_controls")?;
        let raw_name = map
            .get("profile_name")
            .and_then(Value::as_str)
            .ok_or_else(|| error("arguments_invalid", "profile_name 必须是字符串。"))?;
        let profile_name = raw_name.trim();
        if profile_name.chars().count() > 128 {
            return Err(error(
                "profile_name_invalid",
                "布局名称不能超过 128 个字符。",
            ));
        }
        let raw_controls = map
            .get("controls")
            .and_then(Value::as_array)
            .ok_or_else(|| error("controls_invalid", "controls 必须是数组。"))?;
        if raw_controls.is_empty() || raw_controls.len() > MAX_CONTROLS {
            return Err(error("controls_invalid", "键位数量必须在 1 到 48 之间。"));
        }
        let mut elements = Vec::with_capacity(raw_controls.len());
        for (index, raw) in raw_controls.iter().enumerate() {
            let object = raw
                .as_object()
                .ok_or_else(|| error("controls_invalid", "键位参数格式无效。"))?;
            let label = required_string(object, "label")?.trim();
            if label.is_empty() || label.chars().count() > 128 {
                return Err(error(
                    "controls_invalid",
                    "键位标签必须在 1 到 128 个字符之间。",
                ));
            }
            let control_type = required_string(object, "type")?.trim();
            if !matches!(
                control_type,
                "button" | "joystick" | "touchpad" | "dpad" | "group"
            ) {
                return Err(error(
                    "controls_invalid",
                    format!("键位类型不受支持：{control_type}"),
                ));
            }
            let action = required_string(object, "action")?
                .trim()
                .to_ascii_lowercase();
            if !is_virtual_control_action_valid(control_type, &action) {
                return Err(error(
                    "action_invalid",
                    format!("键位动作不受支持：{action}"),
                ));
            }
            let width = normalize_control_size(required_number(object, "width")?);
            let height = normalize_control_size(required_number(object, "height")?);
            let x = required_number(object, "x")?.clamp(0.0, 1.0 - width);
            let y = required_number(object, "y")?.clamp(0.0, 1.0 - height);
            elements.push(json!({
                "id": format!("ai_{}", index + 1),
                "type": control_type,
                "label": label,
                "action": action,
                "x": x,
                "y": y,
                "width": width,
                "height": height,
                "layer": 0,
                "opacity": 0.82,
                "cornerRadiusRatio": default_corner_radius(control_type),
                "iconId": null,
                "macro": null,
            }));
        }
        let identity_source = self.root.to_string_lossy();
        let identity = encode_hex(&Sha256::digest(identity_source.as_bytes()));
        let profile_name = if profile_name.is_empty() {
            format!("{} AI 键位", self.game.display_title())
        } else {
            profile_name.to_owned()
        };
        let profile = json!({
            "codec": "gamelaucher.virtual-control-profile.v2",
            "version": 2,
            "id": format!("ai_{}", &identity[..12]),
            "name": profile_name,
            "isApplied": false,
            "modifiedAtIso": utc_now_iso(),
            "reservedBottomFraction": 0.0,
            "alternateProfiles": [],
            "elements": elements,
        });
        let preview = serde_json::to_string_pretty(&profile).unwrap_or_default();
        let id = self.new_change_id("controls");
        let patch = StagedPatch {
            id: id.clone(),
            kind: StagedChangeKind::VirtualControls,
            summary: format!(
                "为 {} 添加 {} 个虚拟键位",
                self.game.display_title(),
                raw_controls.len()
            ),
            relative_path: VIRTUAL_CONTROLS_FILE.to_owned(),
            preview,
            payload: json!({"profile": profile}),
        };
        self.stage_replacement(patch, None)?;
        Ok(json!({
            "status": "staged",
            "change_id": id,
            "controls": raw_controls.len(),
            "requires_user_apply": true,
        }))
    }

    fn stage_translation(&mut self, arguments: &Value) -> AiWorkbenchResult<Value> {
        let map = arguments_object(arguments, "stage_translation")?;
        let raw_path = required_string(map, "relative_path")?;
        let relative_path = normalize_relative_path(raw_path)?;
        reject_metadata_translation(&relative_path)?;
        let extension = Path::new(&relative_path)
            .extension()
            .and_then(|value| value.to_str())
            .map(|value| format!(".{}", value.to_ascii_lowercase()))
            .unwrap_or_default();
        if !editable_extensions().contains(&extension) {
            return Err(error(
                "extension_not_editable",
                format!("该文件类型不在翻译写回白名单中：{extension}"),
            ));
        }
        let file = resolve_existing_file_inside(&self.root, &relative_path, true)?;
        let original_bytes = read_file_bounded(&file, MAX_TEXT_FILE_BYTES, "file_too_large")?
            .ok_or_else(|| error("file_missing", format!("游戏文件不存在：{relative_path}")))?;
        let original = String::from_utf8(original_bytes.clone())
            .map_err(|_| error("encoding_not_utf8", "当前版本仅写回 UTF-8 文本文件。"))?;
        let raw_replacements = map
            .get("replacements")
            .and_then(Value::as_array)
            .ok_or_else(|| error("replacements_invalid", "replacements 必须是数组。"))?;
        if raw_replacements.is_empty() || raw_replacements.len() > MAX_TRANSLATION_REPLACEMENTS {
            return Err(error(
                "replacements_invalid",
                "翻译替换数量必须在 1 到 200 之间。",
            ));
        }
        let mut translated = original.clone();
        let mut applied = 0usize;
        let mut preview_lines = Vec::new();
        for raw in raw_replacements {
            let replacement = raw
                .as_object()
                .ok_or_else(|| error("replacements_invalid", "翻译替换参数格式无效。"))?;
            let source = required_string(replacement, "source")?;
            let target = required_string(replacement, "target")?;
            if source.len() > 8 * 1024 || target.len() > 16 * 1024 {
                return Err(error("replacements_invalid", "单条翻译替换内容过长。"));
            }
            if source.is_empty() || source == target || !translated.contains(source) {
                continue;
            }
            let occurrences = translated.matches(source).count();
            let removed = occurrences
                .checked_mul(source.len())
                .ok_or_else(|| error("translation_too_large", "翻译结果过大。"))?;
            let added = occurrences
                .checked_mul(target.len())
                .ok_or_else(|| error("translation_too_large", "翻译结果过大。"))?;
            let next_len = translated
                .len()
                .checked_sub(removed)
                .and_then(|value| value.checked_add(added))
                .ok_or_else(|| error("translation_too_large", "翻译结果过大。"))?;
            if next_len > MAX_STAGED_TEXT_BYTES {
                return Err(error("translation_too_large", "翻译结果不能超过 4 MiB。"));
            }
            translated = translated.replace(source, target);
            applied += occurrences;
            if preview_lines.len() < 12 {
                preview_lines.push(format!(
                    "{} → {}",
                    truncate_chars(source, 200),
                    truncate_chars(target, 200)
                ));
            }
        }
        if applied == 0 {
            return Err(error(
                "translation_no_match",
                "没有找到可替换的原文，未生成修改。",
            ));
        }
        if extension == ".json" && serde_json::from_str::<Value>(&translated).is_err() {
            return Err(error(
                "translation_breaks_json",
                "翻译结果会破坏 JSON 结构。",
            ));
        }
        let original_sha256 = encode_hex(&Sha256::digest(&original_bytes));
        let id = self.new_change_id("translation");
        let patch = StagedPatch {
            id: id.clone(),
            kind: StagedChangeKind::Translation,
            summary: format!("翻译 {relative_path}（{applied} 处）"),
            relative_path: relative_path.clone(),
            preview: preview_lines.join("\n"),
            payload: json!({
                "relativePath": relative_path,
                "originalSha256": original_sha256,
                "content": translated,
                "replacementCount": applied,
            }),
        };
        self.stage_replacement(patch, Some(&relative_path))?;
        Ok(json!({
            "status": "staged",
            "change_id": id,
            "relative_path": relative_path,
            "replacement_count": applied,
            "requires_user_apply": true,
        }))
    }

    fn stage_replacement(
        &mut self,
        patch: StagedPatch,
        translation_path: Option<&str>,
    ) -> AiWorkbenchResult<()> {
        let mut next: Vec<_> = self
            .staged
            .iter()
            .filter(|current| match patch.kind {
                StagedChangeKind::Translation => {
                    !(current.kind == StagedChangeKind::Translation
                        && current.relative_path == translation_path.unwrap_or_default())
                }
                _ => current.kind != patch.kind,
            })
            .cloned()
            .collect();
        if next.len() >= MAX_STAGED_CHANGES {
            return Err(error(
                "staged_limit_reached",
                "待应用修改已达到上限，请先应用或放弃现有修改。",
            ));
        }
        next.push(patch);
        self.replace_staged(next)
    }

    fn replace_staged(&mut self, next: Vec<StagedPatch>) -> AiWorkbenchResult<()> {
        persist_staged_changes(&self.root, &next)?;
        self.staged = next;
        Ok(())
    }

    fn new_change_id(&mut self, prefix: &str) -> String {
        loop {
            let sequence = self.next_id;
            self.next_id = self.next_id.saturating_add(1);
            let candidate = format!("{prefix}_{:x}_{sequence:x}", now_millis());
            if !self.staged.iter().any(|patch| patch.id == candidate) {
                return candidate;
            }
        }
    }
}

struct RawWrite {
    relative_path: String,
    bytes: Vec<u8>,
    metadata_only: bool,
}

struct PlannedWrite {
    relative_path: String,
    target: PathBuf,
    bytes: Vec<u8>,
}

struct PreparedWrite {
    target: PathBuf,
    original: Option<Vec<u8>>,
    backup_path: Option<String>,
}

impl AiWorkbenchWorkspace {
    fn apply_selected(
        &mut self,
        selected: Vec<StagedPatch>,
        config: &AiWorkbenchConfig,
    ) -> AiWorkbenchResult<AiWorkbenchApplyReport> {
        config.validate()?;
        if selected.is_empty() {
            return Err(error("no_changes", "没有待应用的 AI 修改。"));
        }
        let selected_ids: HashSet<String> = selected.iter().map(|patch| patch.id.clone()).collect();
        if selected_ids.len() != selected.len() {
            return Err(error("staged_invalid", "待应用修改包含重复标识。"));
        }

        let remaining: Vec<_> = self
            .staged
            .iter()
            .filter(|patch| !selected_ids.contains(&patch.id))
            .cloned()
            .collect();
        let mut raw_writes = Vec::new();
        let mut report_backups = Vec::new();
        let mut notes = String::new();

        for patch in &selected {
            validate_staged_patch(patch)?;
            match patch.kind {
                StagedChangeKind::Translation => {
                    let relative = patch
                        .payload
                        .get("relativePath")
                        .and_then(Value::as_str)
                        .ok_or_else(|| error("staged_invalid", "翻译修改缺少相对路径。"))?;
                    let expected_hash = patch
                        .payload
                        .get("originalSha256")
                        .and_then(Value::as_str)
                        .ok_or_else(|| error("staged_invalid", "翻译修改缺少原文件摘要。"))?;
                    let content = patch
                        .payload
                        .get("content")
                        .and_then(Value::as_str)
                        .ok_or_else(|| error("staged_invalid", "翻译修改缺少目标内容。"))?;
                    let target = resolve_existing_file_inside(&self.root, relative, true)?;
                    let current =
                        read_file_bounded(&target, MAX_TEXT_FILE_BYTES, "file_too_large")?
                            .ok_or_else(|| {
                                error("file_missing", format!("游戏文件不存在：{relative}"))
                            })?;
                    let current_hash = encode_hex(&Sha256::digest(&current));
                    if current_hash != expected_hash {
                        return Err(error(
                            "source_changed",
                            format!("文件在预览后已变化，请重新生成翻译：{relative}"),
                        ));
                    }
                    if content.len() > MAX_STAGED_TEXT_BYTES {
                        return Err(error("staged_invalid", "翻译目标内容超过大小限制。"));
                    }
                    if relative.to_ascii_lowercase().ends_with(".json")
                        && serde_json::from_str::<Value>(content).is_err()
                    {
                        return Err(error(
                            "translation_breaks_json",
                            "翻译结果会破坏 JSON 结构。",
                        ));
                    }
                    raw_writes.push(RawWrite {
                        relative_path: relative.to_owned(),
                        bytes: content.as_bytes().to_vec(),
                        metadata_only: false,
                    });
                    report_backups.push((patch.id.clone(), relative.to_owned()));
                }
                StagedChangeKind::VirtualControls => {
                    let profile = patch
                        .payload
                        .get("profile")
                        .ok_or_else(|| error("staged_invalid", "虚拟键位修改缺少布局。"))?;
                    validate_virtual_profile(profile)?;
                    let bytes = serde_json::to_vec_pretty(profile)
                        .map_err(|_| error("staged_invalid", "无法编码虚拟键位布局。"))?;
                    raw_writes.push(RawWrite {
                        relative_path: VIRTUAL_CONTROLS_FILE.to_owned(),
                        bytes,
                        metadata_only: true,
                    });
                    report_backups.push((patch.id.clone(), VIRTUAL_CONTROLS_FILE.to_owned()));
                }
                StagedChangeKind::ProjectMetadata => {
                    let patch_notes = patch
                        .payload
                        .get("notes")
                        .and_then(Value::as_str)
                        .ok_or_else(|| error("staged_invalid", "工程记录修改缺少 notes。"))?;
                    if !notes.is_empty() && !patch_notes.is_empty() {
                        notes.push('\n');
                    }
                    notes.push_str(patch_notes);
                    report_backups.push((patch.id.clone(), PROJECT_MANIFEST_FILE.to_owned()));
                }
            }
        }

        let run_id = format!(
            "{}-{}-{}",
            now_millis(),
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let backup_relative = format!("{METADATA_DIR}/backups/{run_id}");
        let applied_records: Vec<_> = selected
            .iter()
            .map(|patch| {
                json!({
                    "id": patch.id,
                    "kind": patch.kind.label(),
                    "path": patch.relative_path,
                    "summary": patch.summary,
                })
            })
            .collect();
        let manifest = json!({
            "schema": "gamelaucher.ai-project/v1",
            "game": {
                "title": self.game.display_title(),
                "engine": self.game.engine_id(),
                "launchTarget": self.game.launch_target.clone().unwrap_or_default(),
            },
            "ai": {
                "endpoint": redacted_endpoint(&config.endpoint),
                "model": config.model.trim(),
            },
            "notes": notes,
            "savedAt": utc_now_iso(),
            "changes": applied_records,
            "backupDirectory": backup_relative,
        });
        raw_writes.push(RawWrite {
            relative_path: PROJECT_MANIFEST_FILE.to_owned(),
            bytes: serde_json::to_vec_pretty(&manifest)
                .map_err(|_| error("manifest_encode_failed", "无法编码 AI 工程记录。"))?,
            metadata_only: true,
        });
        let staged_file = StagedFile {
            schema: STAGED_SCHEMA.to_owned(),
            changes: remaining.clone(),
        };
        raw_writes.push(RawWrite {
            relative_path: STAGED_STATE_FILE.to_owned(),
            bytes: serde_json::to_vec_pretty(&staged_file)
                .map_err(|_| error("staged_encode_failed", "无法编码待应用修改。"))?,
            metadata_only: true,
        });

        let mut planned = Vec::with_capacity(raw_writes.len());
        let mut seen_targets = HashSet::new();
        for raw in raw_writes {
            let normalized = normalize_relative_path(&raw.relative_path)?;
            let target = if raw.metadata_only {
                prepare_metadata_target(&self.root, &normalized)?
            } else {
                resolve_existing_file_inside(&self.root, &normalized, true)?
            };
            let identity = if cfg!(windows) {
                target.to_string_lossy().to_ascii_lowercase()
            } else {
                target.to_string_lossy().into_owned()
            };
            if !seen_targets.insert(identity) {
                return Err(error(
                    "staged_conflict",
                    format!("多个待应用修改指向同一文件：{normalized}"),
                ));
            }
            planned.push(PlannedWrite {
                relative_path: normalized,
                target,
                bytes: raw.bytes,
            });
        }

        let backup_dir_relative = format!("{backup_relative}/files");
        let backup_dir = ensure_safe_directory(&self.root, &backup_dir_relative)?;
        let mut prepared = Vec::with_capacity(planned.len());
        for item in &planned {
            let original =
                match read_file_bounded(&item.target, MAX_BACKUP_BYTES, "backup_too_large") {
                    Ok(value) => value,
                    Err(caught) => return Err(caught),
                };
            let backup_path = if let Some(bytes) = &original {
                let backup_relative = format!("{backup_dir_relative}/{}", item.relative_path);
                let parent = Path::new(&backup_relative)
                    .parent()
                    .and_then(Path::to_str)
                    .unwrap_or(&backup_dir_relative);
                ensure_safe_directory(&self.root, parent)?;
                let backup_target = root_join_relative(&self.root, &backup_relative)?;
                atomic_write(&backup_target, bytes).map_err(|caught| {
                    error("backup_write_failed", format!("写入备份失败：{caught}"))
                })?;
                Some(backup_target.to_string_lossy().into_owned())
            } else {
                None
            };
            prepared.push(PreparedWrite {
                target: item.target.clone(),
                original,
                backup_path,
            });
        }

        let mut written = 0usize;
        for (index, item) in planned.iter().enumerate() {
            if let Err(caught) = atomic_write(&item.target, &item.bytes) {
                let rollback_ok = rollback_writes(&prepared[..written], &self.root);
                let message = if rollback_ok {
                    format!("写入目标文件失败：{caught}")
                } else {
                    format!("写入目标文件失败：{caught}；自动回滚未完全成功，请从备份目录恢复。")
                };
                return Err(error(
                    if rollback_ok {
                        "apply_write_failed"
                    } else {
                        "apply_rollback_failed"
                    },
                    message,
                ));
            }
            written = index + 1;
        }

        self.staged = remaining;
        let backup_lookup = |relative: &str| -> Option<String> {
            let index = planned
                .iter()
                .position(|item| item.relative_path == relative)?;
            prepared[index].backup_path.clone()
        };
        let applied = selected
            .iter()
            .map(|patch| {
                let backup_path = if patch.kind == StagedChangeKind::ProjectMetadata {
                    None
                } else {
                    backup_lookup(&patch.relative_path)
                };
                AppliedChange {
                    id: patch.id.clone(),
                    kind: patch.kind,
                    path: patch.relative_path.clone(),
                    summary: patch.summary.clone(),
                    backup_path,
                }
            })
            .collect::<Vec<_>>();
        let manifest_path = root_join_relative(&self.root, PROJECT_MANIFEST_FILE)?;
        Ok(AiWorkbenchApplyReport {
            applied_count: applied.len(),
            applied,
            project_manifest_path: manifest_path.to_string_lossy().into_owned(),
            backup_directory: backup_dir.to_string_lossy().into_owned(),
        })
    }
}

fn rollback_writes(entries: &[PreparedWrite], root: &Path) -> bool {
    let mut ok = true;
    for entry in entries.iter().rev() {
        if !entry.target.starts_with(root) {
            ok = false;
            continue;
        }
        match &entry.original {
            Some(bytes) => {
                if atomic_write(&entry.target, bytes).is_err() {
                    ok = false;
                }
            }
            None => match fs::remove_file(&entry.target) {
                Ok(()) => {}
                Err(caught) if caught.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => ok = false,
            },
        }
    }
    ok
}

fn canonical_game_root(raw: &Path) -> AiWorkbenchResult<PathBuf> {
    if raw.as_os_str().is_empty() {
        return Err(error("game_root_missing", "尚未选择游戏目录。"));
    }
    let canonical = fs::canonicalize(raw).map_err(|_| {
        error(
            "game_root_missing",
            "已添加游戏的工程目录不存在或当前不可访问。",
        )
    })?;
    if !canonical.is_dir() {
        return Err(error("game_root_missing", "所选游戏路径不是目录。"));
    }
    Ok(canonical)
}

fn normalize_relative_path(raw: &str) -> AiWorkbenchResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err(error("path_invalid", "必须提供游戏目录内的相对路径。"));
    }
    let replaced = trimmed.replace('\\', "/");
    let bytes = replaced.as_bytes();
    if replaced.starts_with('/')
        || replaced.starts_with("//")
        || (bytes.len() >= 2 && bytes[1] == b':')
    {
        return Err(error("path_invalid", "必须提供游戏目录内的相对路径。"));
    }
    let mut parts = Vec::new();
    for segment in replaced.split('/') {
        if segment == ".." {
            return Err(error("path_escape", "文件路径超出了游戏目录。"));
        }
        if segment.is_empty() || segment == "." {
            return Err(error("path_invalid", "文件路径格式无效。"));
        }
        if segment.ends_with([' ', '.'])
            || segment.contains(':')
            || segment.chars().any(|character| {
                character.is_control() || matches!(character, '<' | '>' | '"' | '|' | '?' | '*')
            })
            || is_windows_reserved_name(segment)
        {
            return Err(error("path_invalid", "文件路径包含不支持的字符或名称。"));
        }
        parts.push(segment);
    }
    if parts.is_empty() {
        return Err(error("path_invalid", "必须提供游戏目录内的相对路径。"));
    }
    Ok(parts.join("/"))
}

fn is_windows_reserved_name(segment: &str) -> bool {
    let stem = segment
        .split('.')
        .next()
        .unwrap_or(segment)
        .trim()
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn reject_metadata_translation(relative: &str) -> AiWorkbenchResult<()> {
    if relative
        .split('/')
        .next()
        .is_some_and(|segment| segment.eq_ignore_ascii_case(METADATA_DIR))
    {
        return Err(error(
            "path_forbidden",
            "不能通过翻译工具修改 GameLauncher 元数据目录。",
        ));
    }
    Ok(())
}

fn root_join_relative(root: &Path, relative: &str) -> AiWorkbenchResult<PathBuf> {
    let normalized = normalize_relative_path(relative)?;
    let mut path = root.to_path_buf();
    for segment in normalized.split('/') {
        path.push(segment);
    }
    Ok(path)
}

fn ensure_safe_directory(root: &Path, relative: &str) -> AiWorkbenchResult<PathBuf> {
    let normalized = normalize_relative_path(relative)?;
    let mut current = root.to_path_buf();
    for segment in normalized.split('/') {
        current.push(segment);
        match fs::symlink_metadata(&current) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    return Err(error("path_escape", "目录链接不能用于写入游戏工程。"));
                }
                let canonical = fs::canonicalize(&current)
                    .map_err(|_| error("path_escape", "无法验证游戏目录内的目标路径。"))?;
                if !canonical.starts_with(root) || !canonical.is_dir() {
                    return Err(error("path_escape", "目录解析后超出了已添加游戏目录。"));
                }
                current = canonical;
            }
            Err(caught) if caught.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&current).map_err(|error_value| {
                    error(
                        "directory_create_failed",
                        format!("无法创建工程元数据目录：{error_value}"),
                    )
                })?;
                let canonical = fs::canonicalize(&current)
                    .map_err(|_| error("path_escape", "无法验证新建目录的路径。"))?;
                if !canonical.starts_with(root) || !canonical.is_dir() {
                    return Err(error("path_escape", "新建目录超出了已添加游戏目录。"));
                }
                current = canonical;
            }
            Err(error_value) => {
                return Err(error(
                    "directory_access_failed",
                    format!("无法访问游戏目录：{error_value}"),
                ));
            }
        }
    }
    Ok(current)
}

fn prepare_metadata_target(root: &Path, relative: &str) -> AiWorkbenchResult<PathBuf> {
    let normalized = normalize_relative_path(relative)?;
    let first = normalized.split('/').next().unwrap_or_default();
    if !first.eq_ignore_ascii_case(METADATA_DIR) {
        return Err(error(
            "path_escape",
            "元数据写入目标必须位于 .gamelaucher 目录。",
        ));
    }
    let parent = Path::new(&normalized)
        .parent()
        .and_then(Path::to_str)
        .unwrap_or(METADATA_DIR);
    let parent_canonical = ensure_safe_directory(root, parent)?;
    let file_name = Path::new(&normalized)
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| error("path_invalid", "目标文件名无效。"))?;
    let candidate = parent_canonical.join(file_name);
    match fs::symlink_metadata(&candidate) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Err(error("path_escape", "元数据目标不能是链接或非普通文件。"));
            }
            let canonical = fs::canonicalize(&candidate)
                .map_err(|_| error("path_escape", "无法验证元数据写入目标。"))?;
            if !canonical.starts_with(root) {
                return Err(error("path_escape", "目标文件解析后超出了已添加游戏目录。"));
            }
            Ok(canonical)
        }
        Err(caught) if caught.kind() == std::io::ErrorKind::NotFound => Ok(candidate),
        Err(error_value) => Err(error(
            "file_access_failed",
            format!("无法访问目标文件：{error_value}"),
        )),
    }
}

fn resolve_existing_file_inside(
    root: &Path,
    relative: &str,
    allow_inside_symlink: bool,
) -> AiWorkbenchResult<PathBuf> {
    let normalized = normalize_relative_path(relative)?;
    let candidate = root_join_relative(root, &normalized)?;
    let metadata = fs::symlink_metadata(&candidate)
        .map_err(|_| error("file_missing", format!("游戏文件不存在：{normalized}")))?;
    if !allow_inside_symlink && metadata.file_type().is_symlink() {
        return Err(error("path_escape", "目标文件不能是符号链接。"));
    }
    let canonical =
        fs::canonicalize(&candidate).map_err(|_| error("path_escape", "无法验证游戏文件路径。"))?;
    if !canonical.starts_with(root) {
        return Err(error("path_escape", "游戏文件解析后超出了已添加游戏目录。"));
    }
    if !canonical.is_file() {
        return Err(error("path_invalid", "游戏文件路径不是普通文件。"));
    }
    Ok(canonical)
}

fn load_staged_changes(root: &Path) -> AiWorkbenchResult<Vec<StagedPatch>> {
    let metadata_dir = root.join(METADATA_DIR);
    let metadata = match fs::symlink_metadata(&metadata_dir) {
        Ok(metadata) => metadata,
        Err(caught) if caught.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error_value) => {
            return Err(error(
                "staged_read_failed",
                format!("无法读取待应用修改目录：{error_value}"),
            ));
        }
    };
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(error(
            "path_escape",
            "工程元数据目录不能是指向其他位置的链接。",
        ));
    }
    let canonical_metadata = fs::canonicalize(&metadata_dir)
        .map_err(|_| error("path_escape", "无法验证工程元数据目录。"))?;
    if !canonical_metadata.starts_with(root) {
        return Err(error("path_escape", "工程元数据目录超出了已添加游戏目录。"));
    }
    let state_path = canonical_metadata.join("ai-workbench-staged.json");
    let bytes = match read_file_bounded(
        &state_path,
        MAX_STAGED_STATE_BYTES,
        "staged_state_too_large",
    ) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Ok(Vec::new()),
        Err(caught) => {
            return Err(error(
                "staged_read_failed",
                format!("无法读取待应用修改：{}", caught.message),
            ));
        }
    };
    let file: StagedFile = serde_json::from_slice(&bytes)
        .map_err(|_| error("staged_invalid", "待应用修改文件格式无效。"))?;
    if file.schema != STAGED_SCHEMA {
        return Err(error("staged_invalid", "待应用修改文件版本无效。"));
    }
    if file.changes.len() > MAX_STAGED_CHANGES {
        return Err(error("staged_invalid", "待应用修改数量超过上限。"));
    }
    let mut ids = HashSet::new();
    let mut targets = HashSet::new();
    for patch in &file.changes {
        validate_staged_patch(patch)?;
        if patch.id.is_empty() || !ids.insert(patch.id.clone()) {
            return Err(error("staged_invalid", "待应用修改标识重复或为空。"));
        }
        let target_identity = if cfg!(windows) {
            format!(
                "{}:{}",
                patch.kind.label(),
                patch.relative_path.to_ascii_lowercase()
            )
        } else {
            format!("{}:{}", patch.kind.label(), patch.relative_path)
        };
        if !targets.insert(target_identity) {
            return Err(error("staged_invalid", "待应用修改指向重复目标。"));
        }
    }
    Ok(file.changes)
}

fn persist_staged_changes(root: &Path, changes: &[StagedPatch]) -> AiWorkbenchResult<()> {
    if changes.len() > MAX_STAGED_CHANGES {
        return Err(error("staged_limit_reached", "待应用修改数量超过上限。"));
    }
    let target = prepare_metadata_target(root, STAGED_STATE_FILE)?;
    let file = StagedFile {
        schema: STAGED_SCHEMA.to_owned(),
        changes: changes.to_vec(),
    };
    let bytes = serde_json::to_vec_pretty(&file)
        .map_err(|_| error("staged_encode_failed", "无法编码待应用修改。"))?;
    if bytes.len() > MAX_STAGED_STATE_BYTES {
        return Err(error("staged_too_large", "待应用修改总大小超过限制。"));
    }
    atomic_write(&target, &bytes).map_err(|caught| {
        error(
            "staged_write_failed",
            format!("无法保存待应用修改：{caught}"),
        )
    })
}

fn validate_staged_patch(patch: &StagedPatch) -> AiWorkbenchResult<()> {
    if patch.id.trim().is_empty() || patch.id.len() > 200 {
        return Err(error("staged_invalid", "待应用修改标识无效。"));
    }
    if patch.summary.len() > 8 * 1024 || patch.preview.len() > 256 * 1024 {
        return Err(error("staged_invalid", "待应用修改预览超过大小限制。"));
    }
    let normalized_path = normalize_relative_path(&patch.relative_path)?;
    if normalized_path != patch.relative_path {
        return Err(error("path_invalid", "待应用修改路径不是规范相对路径。"));
    }
    match patch.kind {
        StagedChangeKind::VirtualControls => {
            if patch.relative_path != VIRTUAL_CONTROLS_FILE {
                return Err(error("staged_invalid", "虚拟键位目标路径无效。"));
            }
            let profile = patch
                .payload
                .get("profile")
                .ok_or_else(|| error("staged_invalid", "虚拟键位修改缺少布局。"))?;
            validate_virtual_profile(profile)?;
        }
        StagedChangeKind::Translation => {
            reject_metadata_translation(&patch.relative_path)?;
            let extension = Path::new(&patch.relative_path)
                .extension()
                .and_then(|value| value.to_str())
                .map(|value| format!(".{}", value.to_ascii_lowercase()))
                .unwrap_or_default();
            if !editable_extensions().contains(&extension) {
                return Err(error(
                    "staged_invalid",
                    "翻译修改的目标文件类型不在白名单中。",
                ));
            }
            let payload = patch
                .payload
                .as_object()
                .ok_or_else(|| error("staged_invalid", "翻译修改载荷无效。"))?;
            let relative = payload
                .get("relativePath")
                .and_then(Value::as_str)
                .ok_or_else(|| error("staged_invalid", "翻译修改缺少相对路径。"))?;
            if normalize_relative_path(relative)? != patch.relative_path {
                return Err(error("path_invalid", "翻译修改路径不一致。"));
            }
            let digest = payload
                .get("originalSha256")
                .and_then(Value::as_str)
                .ok_or_else(|| error("staged_invalid", "翻译修改缺少原文件摘要。"))?;
            if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err(error("staged_invalid", "翻译修改的原文件摘要无效。"));
            }
            let content = payload
                .get("content")
                .and_then(Value::as_str)
                .ok_or_else(|| error("staged_invalid", "翻译修改缺少目标内容。"))?;
            if content.len() > MAX_STAGED_TEXT_BYTES {
                return Err(error("staged_invalid", "翻译修改内容超过大小限制。"));
            }
            if payload
                .get("replacementCount")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                == 0
            {
                return Err(error("staged_invalid", "翻译修改替换计数无效。"));
            }
        }
        StagedChangeKind::ProjectMetadata => {
            if patch.relative_path != PROJECT_MANIFEST_FILE {
                return Err(error("staged_invalid", "工程记录目标路径无效。"));
            }
            let notes = patch
                .payload
                .get("notes")
                .and_then(Value::as_str)
                .ok_or_else(|| error("staged_invalid", "工程记录修改缺少 notes。"))?;
            if notes.len() > 64 * 1024 {
                return Err(error("staged_invalid", "工程记录说明超过大小限制。"));
            }
        }
    }
    Ok(())
}

fn validate_virtual_profile(profile: &Value) -> AiWorkbenchResult<()> {
    let map = profile
        .as_object()
        .ok_or_else(|| error("staged_invalid", "虚拟键位布局必须是 JSON 对象。"))?;
    if map.get("codec").and_then(Value::as_str) != Some("gamelaucher.virtual-control-profile.v2")
        || map.get("version").and_then(Value::as_u64) != Some(2)
    {
        return Err(error("staged_invalid", "虚拟键位布局版本无效。"));
    }
    let id = map
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| error("staged_invalid", "虚拟键位布局缺少标识。"))?;
    let name = map
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| error("staged_invalid", "虚拟键位布局缺少名称。"))?;
    if id.trim().is_empty()
        || id.chars().count() > 128
        || name.trim().is_empty()
        || name.chars().count() > 128
    {
        return Err(error("staged_invalid", "虚拟键位布局标识或名称无效。"));
    }
    let elements = map
        .get("elements")
        .and_then(Value::as_array)
        .ok_or_else(|| error("staged_invalid", "虚拟键位布局缺少控件列表。"))?;
    if elements.is_empty() || elements.len() > MAX_CONTROLS {
        return Err(error("staged_invalid", "虚拟键位数量超过限制。"));
    }
    for element in elements {
        let object = element
            .as_object()
            .ok_or_else(|| error("staged_invalid", "虚拟键位控件格式无效。"))?;
        let control_type = required_string(object, "type")?;
        let action = required_string(object, "action")?
            .trim()
            .to_ascii_lowercase();
        if !matches!(
            control_type,
            "button" | "joystick" | "touchpad" | "dpad" | "group"
        ) || !is_virtual_control_action_valid(control_type, &action)
        {
            return Err(error("staged_invalid", "虚拟键位控件类型或动作无效。"));
        }
        for key in ["x", "y", "width", "height"] {
            let value = required_number(object, key)?;
            if !(0.0..=1.0).contains(&value) {
                return Err(error("staged_invalid", "虚拟键位坐标超出范围。"));
            }
        }
    }
    Ok(())
}

fn editable_extensions() -> HashSet<String> {
    [
        ".txt", ".json", ".csv", ".ks", ".tjs", ".rpy", ".yaml", ".yml", ".ini",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

fn arguments_object<'a>(
    arguments: &'a Value,
    tool: &str,
) -> AiWorkbenchResult<&'a Map<String, Value>> {
    arguments.as_object().ok_or_else(|| {
        error(
            "arguments_invalid",
            format!("工具 {tool} 的参数必须是 JSON 对象。"),
        )
    })
}

fn required_string<'a>(object: &'a Map<String, Value>, key: &str) -> AiWorkbenchResult<&'a str> {
    object
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| error("arguments_invalid", format!("参数 {key} 必须是字符串。")))
}

fn required_number(object: &Map<String, Value>, key: &str) -> AiWorkbenchResult<f64> {
    let value = object
        .get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| error("arguments_invalid", format!("参数 {key} 必须是数字。")))?;
    if !value.is_finite() {
        return Err(error(
            "arguments_invalid",
            format!("参数 {key} 必须是有限数字。"),
        ));
    }
    Ok(value)
}

fn normalize_control_size(value: f64) -> f64 {
    if value > 0.0 {
        value.clamp(0.0, 0.8)
    } else {
        0.06
    }
}

fn default_corner_radius(control_type: &str) -> f64 {
    match control_type {
        "touchpad" => 0.18,
        "dpad" => 0.28,
        "group" => 0.32,
        _ => 1.0,
    }
}

fn is_virtual_control_action_valid(control_type: &str, action: &str) -> bool {
    let trimmed = action.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 96 {
        return false;
    }
    let pointer = normalize_action_token(trimmed);
    let pointer_action = matches!(
        pointer.as_str(),
        "mouserelative"
            | "trackpad"
            | "mousehover"
            | "mouserelativenoclick"
            | "mousemoveonly"
            | "mouseleft"
            | "mouseleftbutton"
            | "mouseright"
            | "mouserightbutton"
            | "mousemiddle"
            | "mousemiddlebutton"
            | "mousescroll"
            | "scroll"
    );
    match control_type {
        "touchpad" => {
            return matches!(
                pointer.as_str(),
                "mouserelative"
                    | "trackpad"
                    | "mousehover"
                    | "mouserelativenoclick"
                    | "mousemoveonly"
                    | "mousescroll"
                    | "scroll"
            );
        }
        "dpad" | "joystick" => {
            return matches!(pointer.as_str(), "wasd" | "arrows");
        }
        "button" => {
            if matches!(
                pointer.as_str(),
                "mouseleft"
                    | "mouseleftbutton"
                    | "mouseright"
                    | "mouserightbutton"
                    | "mousemiddle"
                    | "mousemiddlebutton"
            ) {
                return true;
            }
            if pointer_action {
                return false;
            }
        }
        "group" => {
            if pointer_action {
                return false;
            }
        }
        _ => return false,
    }
    let tokens: Vec<String> = trimmed
        .split(['+', ',', ' ', '\t', '\n', '\r'])
        .map(normalize_action_token)
        .filter(|token| !token.is_empty())
        .collect();
    if tokens.is_empty() || tokens.len() > 4 {
        return false;
    }
    if tokens.iter().collect::<HashSet<_>>().len() != tokens.len() {
        return false;
    }
    if control_type == "group" && tokens.len() < 2 {
        return false;
    }
    tokens.iter().all(|token| is_allowed_key_token(token))
}

fn normalize_action_token(raw: &str) -> String {
    let lowered = raw.trim().to_ascii_lowercase();
    let without_prefix = lowered
        .strip_prefix("key_")
        .or_else(|| lowered.strip_prefix("key-"))
        .unwrap_or(&lowered);
    without_prefix
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .collect()
}

fn is_allowed_key_token(token: &str) -> bool {
    if token.len() == 1
        && token
            .chars()
            .all(|character| character.is_ascii_alphanumeric())
    {
        return true;
    }
    if matches!(
        token,
        "enter"
            | "return"
            | "confirm"
            | "escape"
            | "esc"
            | "cancel"
            | "space"
            | "tab"
            | "backspace"
            | "delete"
            | "insert"
            | "home"
            | "end"
            | "pageup"
            | "pagedown"
            | "up"
            | "arrowup"
            | "down"
            | "arrowdown"
            | "left"
            | "arrowleft"
            | "right"
            | "arrowright"
            | "ctrl"
            | "control"
            | "controlleft"
            | "shift"
            | "shiftleft"
            | "alt"
            | "altleft"
            | "meta"
            | "win"
            | "capslock"
            | "backquote"
            | "minus"
            | "equal"
            | "bracketleft"
            | "bracketright"
            | "backslash"
            | "semicolon"
            | "quote"
            | "comma"
            | "period"
            | "slash"
            | "printscreen"
            | "scrolllock"
            | "pause"
    ) {
        return true;
    }
    if let Some(number) = token
        .strip_prefix('f')
        .and_then(|value| value.parse::<u8>().ok())
    {
        return (1..=12).contains(&number);
    }
    if let Some(number) = token
        .strip_prefix("numpad")
        .or_else(|| token.strip_prefix("kp"))
    {
        return number.len() == 1 && number.as_bytes()[0].is_ascii_digit();
    }
    false
}

fn truncate_chars(value: &str, limit: usize) -> String {
    let mut result: String = value.chars().take(limit).collect();
    if value.chars().count() > limit {
        result.push('…');
    }
    result
}

pub struct AiWorkbenchClient {
    secret_store: AiWorkbenchSecretStore,
    agent: ureq::Agent,
}

impl AiWorkbenchClient {
    pub fn default_client() -> Self {
        Self::new(AiWorkbenchSecretStore::default_store())
    }

    pub fn new(secret_store: AiWorkbenchSecretStore) -> Self {
        Self::with_timeout(secret_store, REQUEST_TIMEOUT)
    }

    pub fn with_timeout(secret_store: AiWorkbenchSecretStore, timeout: Duration) -> Self {
        let timeout = if timeout.is_zero() {
            Duration::from_millis(1)
        } else {
            timeout
        };
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(timeout.min(Duration::from_secs(10)))
            .timeout(timeout)
            .redirects(0)
            .build();
        Self {
            secret_store,
            agent,
        }
    }

    pub fn secret_store(&self) -> &AiWorkbenchSecretStore {
        &self.secret_store
    }

    pub fn test_connection(&self, config: &AiWorkbenchConfig) -> AiWorkbenchResult<()> {
        config.validate()?;
        let api_key = self.required_api_key()?;
        let decoded = self.post_chat(
            config,
            &api_key,
            &json!({
                "model": config.model.trim(),
                "temperature": 0,
                "max_tokens": 8,
                "messages": [
                    {"role": "user", "content": "Reply with OK only."}
                ]
            }),
        )?;
        choice_message(&decoded).map(|_| ())
    }

    pub fn run(
        &self,
        config: &AiWorkbenchConfig,
        prompt: &str,
        workspace: &mut AiWorkbenchWorkspace,
        history: &[Value],
    ) -> AiWorkbenchResult<AiWorkbenchTurnResult> {
        config.validate()?;
        let normalized_prompt = prompt.trim();
        if normalized_prompt.is_empty() {
            return Err(error("prompt_empty", "请输入工作台任务。"));
        }
        let api_key = self.required_api_key()?;
        let system_prompt = format!(
            "You are the GameLauncher AI Workbench for the selected game \"{}\" ({}). \
             Use inspect_game_project before editing. Use only the supplied tools. \
             Writing tools stage changes for human review; never claim a staged change was applied. \
             For key mappings, use only common actions such as enter, escape, space, tab, arrows, wasd, \
             mouse_relative, mouse_left, and gamepad buttons. For translation, replace exact source \
             strings and preserve code, placeholders, escapes, and file structure. Finish with a \
             concise Chinese summary of staged changes and any unsupported request.",
            workspace.game().display_title(),
            workspace.game().engine_id(),
        );
        let mut messages = vec![json!({"role": "system", "content": system_prompt})];
        let skip = history.len().saturating_sub(20);
        messages.extend(history.iter().skip(skip).cloned());
        messages.push(json!({"role": "user", "content": normalized_prompt}));
        let tools = AiWorkbenchToolCatalog::chat_completions_tools();
        let mut tool_events = Vec::new();

        for round in 1..=config.max_tool_rounds as usize {
            let decoded = self.post_chat(
                config,
                &api_key,
                &json!({
                    "model": config.model.trim(),
                    "temperature": config.temperature,
                    "messages": messages,
                    "tools": tools,
                    "tool_choice": "auto",
                }),
            )?;
            let assistant = choice_message(&decoded)?;
            let tool_calls = match assistant.get("tool_calls") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::Array(calls)) => calls.clone(),
                Some(_) => {
                    return Err(error("tool_call_invalid", "模型返回了无效的工具调用。"));
                }
            };
            if tool_calls.is_empty() {
                let answer = content_text(assistant.get("content")).trim().to_owned();
                if answer.is_empty() {
                    return Err(error("empty_response", "模型未返回文字或工具调用。"));
                }
                return Ok(AiWorkbenchTurnResult {
                    answer,
                    tool_events,
                    rounds: round,
                });
            }
            if tool_calls.len() > MAX_TOOL_CALLS_PER_ROUND {
                return Err(error(
                    "tool_call_limit",
                    "模型单轮返回的工具调用超过 12 个。",
                ));
            }
            let mut assistant_message = Map::new();
            assistant_message.insert("role".to_owned(), Value::String("assistant".to_owned()));
            assistant_message.insert(
                "content".to_owned(),
                assistant.get("content").cloned().unwrap_or(Value::Null),
            );
            assistant_message.insert("tool_calls".to_owned(), Value::Array(tool_calls.clone()));
            if let Some(reasoning) = assistant.get("reasoning_content") {
                if !reasoning.is_null() {
                    assistant_message.insert("reasoning_content".to_owned(), reasoning.clone());
                }
            }
            messages.push(Value::Object(assistant_message));

            for raw_call in tool_calls {
                let call = raw_call
                    .as_object()
                    .ok_or_else(|| error("tool_call_invalid", "模型返回了无效的工具调用。"))?;
                let call_id = call
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|value| !value.trim().is_empty())
                    .ok_or_else(|| error("tool_call_invalid", "模型返回了无效的工具调用。"))?;
                let function = call
                    .get("function")
                    .and_then(Value::as_object)
                    .ok_or_else(|| error("tool_call_invalid", "模型返回了无效的工具调用。"))?;
                let name = function
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| error("tool_call_invalid", "模型返回了无效的工具调用。"))?;
                let raw_arguments = function
                    .get("arguments")
                    .and_then(Value::as_str)
                    .ok_or_else(|| error("tool_call_invalid", "模型返回了无效的工具参数。"))?;
                let arguments: Value = serde_json::from_str(raw_arguments).map_err(|_| {
                    error(
                        "tool_arguments_invalid",
                        format!("工具 {name} 的参数不是 JSON 对象。"),
                    )
                })?;
                if !arguments.is_object() {
                    return Err(error(
                        "tool_arguments_invalid",
                        format!("工具 {name} 的参数不是 JSON 对象。"),
                    ));
                }
                let result = match workspace.execute_tool(name, &arguments) {
                    Ok(value) => {
                        tool_events.push(format!("✓ {name}"));
                        value
                    }
                    Err(caught) => {
                        tool_events.push(format!("! {name}：{}", caught.message));
                        caught.tool_value()
                    }
                };
                let content = serde_json::to_string(&result)
                    .map_err(|_| error("tool_result_encode_failed", "无法编码工具结果。"))?;
                messages.push(json!({
                    "role": "tool",
                    "tool_call_id": call_id,
                    "content": content,
                }));
            }
        }
        Err(error(
            "tool_round_limit",
            format!(
                "模型连续调用工具超过 {} 轮，已停止。",
                config.max_tool_rounds
            ),
        ))
    }

    fn required_api_key(&self) -> AiWorkbenchResult<String> {
        match self.secret_store.read_api_key()? {
            Some(value) if !value.trim().is_empty() => Ok(value.trim().to_owned()),
            _ => Err(error("api_key_missing", "请先保存 API 密钥。")),
        }
    }

    fn post_chat(
        &self,
        config: &AiWorkbenchConfig,
        api_key: &str,
        body: &Value,
    ) -> AiWorkbenchResult<Map<String, Value>> {
        let url = config.chat_completions_url()?;
        let payload = serde_json::to_vec(body)
            .map_err(|_| error("request_encode_failed", "无法编码 API 请求。"))?;
        if payload.len() > MAX_REQUEST_BYTES {
            return Err(error("request_too_large", "API 请求超过 4 MiB 上限。"));
        }
        let authorization = format!("Bearer {api_key}");
        let response = self
            .agent
            .post(url.as_str())
            .set("Authorization", &authorization)
            .set("Content-Type", "application/json")
            .set("Accept", "application/json")
            .set("User-Agent", "GameLauncher-AI-Workbench")
            .send_bytes(&payload);
        let (status, response) = match response {
            Ok(response) => (response.status(), response),
            Err(ureq::Error::Status(status, response)) => (status, response),
            Err(ureq::Error::Transport(_)) => {
                return Err(error(
                    "request_failed",
                    "API 请求失败，请检查网络连接、代理或 TLS 配置。",
                ));
            }
        };
        let mut bytes = Vec::new();
        response
            .into_reader()
            .take(MAX_RESPONSE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| error("response_read_failed", "读取 API 响应失败。"))?;
        if bytes.len() > MAX_RESPONSE_BYTES {
            return Err(error("response_too_large", "API 响应超过 2 MiB。"));
        }
        let decoded = serde_json::from_slice::<Value>(&bytes)
            .ok()
            .and_then(|value| value.as_object().cloned());
        if !(200..300).contains(&status) {
            let message = decoded
                .as_ref()
                .and_then(|object| object.get("error"))
                .and_then(|error_value| {
                    error_value
                        .get("message")
                        .and_then(Value::as_str)
                        .or_else(|| error_value.as_str())
                })
                .map(|message| sanitize_server_message(message, api_key))
                .filter(|message| !message.is_empty())
                .unwrap_or_else(|| format!("HTTP {status}"));
            return Err(error("api_error", format!("API 返回错误：{message}")));
        }
        decoded.ok_or_else(|| {
            error(
                "response_invalid",
                format!("API 返回了无法解析的响应（HTTP {status}）。"),
            )
        })
    }
}

fn choice_message(decoded: &Map<String, Value>) -> AiWorkbenchResult<&Map<String, Value>> {
    let choices = decoded
        .get("choices")
        .and_then(Value::as_array)
        .filter(|choices| !choices.is_empty())
        .ok_or_else(|| error("response_invalid", "API 响应缺少 choices。"))?;
    choices[0]
        .as_object()
        .and_then(|choice| choice.get("message"))
        .and_then(Value::as_object)
        .ok_or_else(|| error("response_invalid", "API 响应缺少 message。"))
}

fn content_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|part| part.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn sanitize_server_message(message: &str, api_key: &str) -> String {
    let replaced = if api_key.is_empty() {
        message.to_owned()
    } else {
        message.replace(api_key, "[REDACTED]")
    };
    let cleaned: String = replaced
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .take(500)
        .collect();
    cleaned.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(1);

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let sequence = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "gamelaucher-aiwb-{name}-{}-{sequence}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    fn config() -> AiWorkbenchConfig {
        AiWorkbenchConfig::default()
    }

    fn open_workspace(game_dir: &Path) -> AiWorkbenchWorkspace {
        AiWorkbenchWorkspace::open(AiWorkbenchGame::new(game_dir, "测试游戏", "krkr")).unwrap()
    }

    fn stage_translation(
        workspace: &mut AiWorkbenchWorkspace,
        path: &str,
        source: &str,
        target: &str,
    ) -> AiWorkbenchResult<Value> {
        workspace.execute_tool(
            "stage_translation",
            &json!({"relative_path": path,
                    "replacements": [{"source": source, "target": target}]}),
        )
    }

    fn stage_control(
        workspace: &mut AiWorkbenchWorkspace,
        control_type: &str,
        action: &str,
    ) -> AiWorkbenchResult<Value> {
        workspace.execute_tool(
            "stage_virtual_controls",
            &json!({"profile_name": "布局", "controls": [{
                "label": "确认", "type": control_type, "action": action,
                "x": 0.8, "y": 0.7, "width": 0.12, "height": 0.12
            }]}),
        )
    }

    fn stage_notes(workspace: &mut AiWorkbenchWorkspace, notes: &str) -> AiWorkbenchResult<Value> {
        workspace.execute_tool("save_game_project", &json!({"notes": notes}))
    }

    #[test]
    fn config_validates_url_policy_round_trips_and_never_contains_key() {
        let default = config();
        let mut value = default.clone();
        value.endpoint = "https://example.test/v1/".to_owned();
        assert_eq!(
            value.chat_completions_url().unwrap().as_str(),
            "https://example.test/v1/chat/completions"
        );
        value.endpoint = "http://example.test".to_owned();
        assert_eq!(value.validate().unwrap_err().code, "endpoint_insecure");
        value.endpoint = "https://example.test/v1?key=leak".to_owned();
        assert_eq!(value.validate().unwrap_err().code, "endpoint_invalid");
        let mut invalid = default.clone();
        invalid.temperature = 2.5;
        assert_eq!(
            invalid.validate().unwrap_err().code,
            "config_temperature_invalid"
        );
        invalid.temperature = 0.5;
        invalid.max_tool_rounds = 0;
        assert_eq!(
            invalid.validate().unwrap_err().code,
            "config_tool_rounds_invalid"
        );

        let temp = TestDir::new("config");
        let path = temp.path().join(CONFIG_FILE_NAME);
        let saved = AiWorkbenchConfig {
            endpoint: "https://example.test".into(),
            model: "demo-model".into(),
            temperature: 0.7,
            max_tool_rounds: 4,
        };
        saved.save(&path).unwrap();
        assert_eq!(AiWorkbenchConfig::load(&path).unwrap(), saved);
        assert!(!read(&path).contains("sk-secret"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn dpapi_secret_round_trip_does_not_store_plaintext() {
        let temp = TestDir::new("secret");
        let store = AiWorkbenchSecretStore::at(temp.path().join(SECRET_FILE_NAME));
        let credential = "sk-dpapi-test-never-plaintext";
        store.write_api_key(credential).unwrap();
        let raw = read(store.path());
        assert!(!raw.contains(credential));
        assert_eq!(store.read_api_key().unwrap().as_deref(), Some(credential));
        let message = sanitize_server_message(&format!("bad {credential}\r\nnext"), credential);
        assert!(!message.contains(credential));
        assert!(message.contains("[REDACTED]"));
        store.delete_api_key().unwrap();
        assert_eq!(store.read_api_key().unwrap(), None);
    }

    #[test]
    fn tool_schema_and_error_json_match_tool_contract() {
        let tools = AiWorkbenchToolCatalog::chat_completions_tools();
        let array = tools.as_array().unwrap();
        let names: Vec<_> = array
            .iter()
            .map(|tool| tool["function"]["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, AiWorkbenchToolCatalog::NAMES);
        for tool in array {
            assert_eq!(tool["type"], "function");
            assert_eq!(tool["function"]["parameters"]["type"], "object");
            assert_eq!(
                tool["function"]["parameters"]["additionalProperties"],
                false
            );
            assert!(tool["function"]["parameters"]["required"].is_array());
        }
        let parsed: Value = serde_json::from_str(&tools.to_string()).unwrap();
        assert_eq!(parsed, tools);
        let encoded = error("action_invalid", "未知动作").tool_value();
        assert_eq!(encoded["status"], "error");
        assert_eq!(encoded["code"], "action_invalid");
    }

    #[test]
    fn workspace_inspects_read_only_and_persists_discardable_stages() {
        let temp = TestDir::new("stage");
        write(&temp.path().join("story.txt"), "hello world");
        let mut workspace = open_workspace(temp.path());
        let inspected = workspace
            .execute_tool(
                "inspect_game_project",
                &json!({"max_files": 10, "extensions": ["txt"]}),
            )
            .unwrap();
        assert_eq!(inspected["root"], ".");
        assert_eq!(inspected["files"][0]["relative_path"], "story.txt");
        assert_eq!(read(&temp.path().join("story.txt")), "hello world");

        stage_control(&mut workspace, "button", "enter").unwrap();
        stage_translation(&mut workspace, "story.txt", "world", "世界").unwrap();
        stage_notes(&mut workspace, "保留原始结构").unwrap();
        assert_eq!(workspace.staged_changes().len(), 3);
        assert_eq!(read(&temp.path().join("story.txt")), "hello world");
        assert!(!temp.path().join(VIRTUAL_CONTROLS_FILE).exists());

        let mut reopened = open_workspace(temp.path());
        assert_eq!(reopened.staged_changes().len(), 3);
        let translation_id = reopened
            .staged_changes()
            .iter()
            .find(|patch| patch.kind == StagedChangeKind::Translation)
            .unwrap()
            .id
            .clone();
        assert!(reopened.discard_change(&translation_id).unwrap());
        assert_eq!(reopened.staged_changes().len(), 2);
        assert_eq!(read(&temp.path().join("story.txt")), "hello world");
        assert_eq!(reopened.discard_all().unwrap(), 2);
        assert!(open_workspace(temp.path()).staged_changes().is_empty());
        let bad = stage_control(&mut workspace, "dpad", "enter");
        assert_eq!(bad.unwrap_err().code, "action_invalid");
    }

    #[test]
    fn staged_apply_backs_up_writes_atomically_and_keeps_secrets_out() {
        let temp = TestDir::new("apply");
        let secret_temp = TestDir::new("apply-secret");
        let credential = "sk-never-write-this-key";
        let store = AiWorkbenchSecretStore::at(secret_temp.path().join(SECRET_FILE_NAME));
        store.write_api_key(credential).unwrap();
        write(&temp.path().join("story.txt"), "hello world");
        let mut workspace = open_workspace(temp.path());
        let staged = stage_translation(&mut workspace, "story.txt", "world", "世界").unwrap();
        let translation_id = staged["change_id"].as_str().unwrap().to_owned();
        stage_control(&mut workspace, "button", "enter").unwrap();
        stage_notes(&mut workspace, "AI 记录").unwrap();
        let config = AiWorkbenchConfig {
            endpoint: "https://example.test".into(),
            model: "demo".into(),
            temperature: 0.1,
            max_tool_rounds: 3,
        };
        let report = workspace.apply_change(&translation_id, &config).unwrap();
        assert_eq!(report.applied_count, 1);
        assert_eq!(workspace.staged_changes().len(), 2);
        assert_eq!(read(&temp.path().join("story.txt")), "hello 世界");
        let backup = report.applied[0].backup_path.as_ref().unwrap();
        assert_eq!(read(Path::new(backup)), "hello world");
        let manifest_path = Path::new(&report.project_manifest_path);
        let manifest = read(manifest_path);
        assert!(manifest.contains("gamelaucher.ai-project/v1"));
        assert!(!manifest.contains(credential));
        assert!(!read(&secret_temp.path().join(SECRET_FILE_NAME)).contains(credential));

        let second = workspace.apply_all(&config).unwrap();
        assert_eq!(second.applied_count, 2);
        assert!(workspace.staged_changes().is_empty());
        let profile: Value =
            serde_json::from_str(&read(&temp.path().join(VIRTUAL_CONTROLS_FILE))).unwrap();
        assert_eq!(profile["isApplied"], false);
        assert_eq!(profile["elements"][0]["action"], "enter");
        assert!(read(&temp.path().join(PROJECT_MANIFEST_FILE)).contains("AI 记录"));
        assert!(open_workspace(temp.path()).staged_changes().is_empty());
        let mut leaked = false;
        for entry in walk_files(temp.path()) {
            if read(&entry).contains(credential) {
                leaked = true;
            }
        }
        assert!(!leaked);
    }

    fn walk_files(root: &Path) -> Vec<PathBuf> {
        let mut pending = vec![root.to_path_buf()];
        let mut files = Vec::new();
        while let Some(directory) = pending.pop() {
            for entry in fs::read_dir(directory).unwrap().filter_map(Result::ok) {
                if entry.file_type().unwrap().is_dir() {
                    pending.push(entry.path());
                } else {
                    files.push(entry.path());
                }
            }
        }
        files
    }

    #[test]
    fn path_escape_tampering_and_stale_translation_are_rejected() {
        let temp = TestDir::new("escape");
        write(&temp.path().join("story.txt"), "hello world");
        let outside = temp.path().parent().unwrap().join("outside-aiwb.txt");
        write(&outside, "untouched");
        let mut workspace = open_workspace(temp.path());
        for (path, code) in [
            ("../outside-aiwb.txt", "path_escape"),
            ("..\\outside-aiwb.txt", "path_escape"),
            ("C:/outside-aiwb.txt", "path_invalid"),
            (".gamelaucher/ai-project.json", "path_forbidden"),
        ] {
            let caught = stage_translation(&mut workspace, path, "untouched", "x").unwrap_err();
            assert_eq!(caught.code, code, "path={path}");
        }
        assert_eq!(read(&outside), "untouched");
        stage_translation(&mut workspace, "story.txt", "world", "世界").unwrap();
        let state_path = temp.path().join(STAGED_STATE_FILE);
        let mut state: Value = serde_json::from_str(&read(&state_path)).unwrap();
        state["changes"][0]["relativePath"] = json!("../outside-aiwb.txt");
        state["changes"][0]["payload"]["relativePath"] = json!("../outside-aiwb.txt");
        write(&state_path, &serde_json::to_string_pretty(&state).unwrap());
        assert_eq!(
            AiWorkbenchWorkspace::open(AiWorkbenchGame::new(temp.path(), "x", "y"))
                .err()
                .unwrap()
                .code,
            "path_escape"
        );

        let stale = TestDir::new("stale");
        write(&stale.path().join("story.txt"), "hello world");
        let mut workspace = open_workspace(stale.path());
        let staged = stage_translation(&mut workspace, "story.txt", "world", "世界").unwrap();
        write(&stale.path().join("story.txt"), "changed after preview");
        let caught = workspace
            .apply_change(staged["change_id"].as_str().unwrap(), &config())
            .unwrap_err();
        assert_eq!(caught.code, "source_changed");
        assert_eq!(
            read(&stale.path().join("story.txt")),
            "changed after preview"
        );
        let missing_key = AiWorkbenchClient::new(AiWorkbenchSecretStore::at(
            stale.path().join("missing-secret.json"),
        ))
        .test_connection(&config())
        .unwrap_err();
        assert_eq!(missing_key.code, "api_key_missing");
    }
}
