//! Resource search settings, backed by the launcher's shared Rust dispatcher.
//!
//! The wire methods, persisted document, validation and cache invalidation are
//! shared with the Flutter client. This module owns only the editable drafts
//! that the native settings page shows before the user saves.

use std::{
    fmt,
    path::{Path, PathBuf},
};

use gamelaucher_core::resources_dispatch::dispatch_json;
use serde_json::{Map, Value, json};

pub const CONCURRENCY_KEY: &str = "resource-search-concurrency";
pub const RELOAD_KEY: &str = "resource-search-reload";
pub const RELOAD_TOUCHGAL_KEY: &str = "resource-search-reload-touchgal";
pub const TOUCHGAL_TOKEN_KEY: &str = "resource-search-touchgal-token";
pub const TOUCHGAL_SHOW_KEY: &str = "resource-search-touchgal-show";
pub const TOUCHGAL_CLEAR_KEY: &str = "resource-search-touchgal-clear";
pub const TOUCHGAL_OPEN_KEY: &str = "resource-search-touchgal-open";
pub const CHARLOTTE_URL_KEY: &str = "resource-search-charlotte-url";
pub const CHARLOTTE_KEY_KEY: &str = "resource-search-charlotte-key";
pub const CHARLOTTE_SHOW_KEY: &str = "resource-search-charlotte-show";
pub const CHARLOTTE_CLEAR_KEY: &str = "resource-search-charlotte-clear";
pub const JIULI_URL_KEY: &str = "resource-search-jiuliacg-url";
pub const JIULI_KEY_KEY: &str = "resource-search-jiuliacg-key";
pub const JIULI_SHOW_KEY: &str = "resource-search-jiuliacg-show";
pub const JIULI_CLEAR_KEY: &str = "resource-search-jiuliacg-clear";

pub const TOUCHGAL_DEVELOPER_URL: &str = "https://developer.touchgal.com/";
pub const DEFAULT_MAX_PARALLEL: usize = 32;
pub const MIN_MAX_PARALLEL: usize = 1;
pub const MAX_MAX_PARALLEL: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceSearchSettings {
    pub touchgal_configured: bool,
    pub charlotte_url_configured: bool,
    pub charlotte_key_configured: bool,
    pub jiuliacg_url_configured: bool,
    pub jiuliacg_key_configured: bool,
    pub max_parallel: usize,
    pub charlotte_base_url: Option<String>,
    pub jiuliacg_base_url: Option<String>,
}

impl ResourceSearchSettings {
    fn from_redacted(value: &Value) -> Result<Self, ResourceSettingsError> {
        let configured = value
            .get("configured")
            .and_then(Value::as_object)
            .ok_or_else(|| ResourceSettingsError::InvalidResponse("configured".into()))?;
        let required_usize = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_u64)
                .and_then(|number| usize::try_from(number).ok())
                .ok_or_else(|| ResourceSettingsError::InvalidResponse(key.into()))
        };
        let optional_string = |key: &str| match value.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.clone())),
            Some(_) => Err(ResourceSettingsError::InvalidResponse(key.into())),
        };
        let flag = |key: &str| {
            configured
                .get(key)
                .and_then(Value::as_bool)
                .ok_or_else(|| ResourceSettingsError::InvalidResponse(format!("configured.{key}")))
        };
        Ok(Self {
            touchgal_configured: flag("touchgalToken")?,
            charlotte_url_configured: flag("charlotteBaseUrl")?,
            charlotte_key_configured: flag("charlotteApiKey")?,
            jiuliacg_url_configured: flag("jiuliacgBaseUrl")?,
            jiuliacg_key_configured: flag("jiuliacgApiKey")?,
            max_parallel: required_usize("maxParallel")?,
            charlotte_base_url: optional_string("charlotteBaseUrl")?,
            jiuliacg_base_url: optional_string("jiuliacgBaseUrl")?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResourceSettingsError {
    Dispatch { code: String, message: String },
    InvalidResponse(String),
}

impl fmt::Display for ResourceSettingsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Dispatch { code, message } => write!(formatter, "{code}: {message}"),
            Self::InvalidResponse(field) => {
                write!(
                    formatter,
                    "invalid_response: the resource dispatcher omitted {field}"
                )
            }
        }
    }
}

impl std::error::Error for ResourceSettingsError {}

/// Matches path_provider_windows for the installed Flutter runner's version
/// resource facts: CompanyName "org.github.gamelauncher", ProductName
/// "Game Launcher". Existing Flutter credentials therefore stay readable.
pub fn default_storage_root() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        crate::state::app_data_dir().join("resources")
    }
    #[cfg(not(target_os = "android"))]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|value| !value.is_empty()) {
            return Path::new(&appdata)
                .join("org.github.gamelauncher")
                .join("Game Launcher");
        }
        PathBuf::from(".gamelauncher")
    }
}

fn request(
    storage_root: &Path,
    method: &str,
    arguments: Map<String, Value>,
) -> Result<ResourceSearchSettings, ResourceSettingsError> {
    let envelope = json!({
        "method": method,
        "arguments": Value::Object(arguments),
        "storageRoot": storage_root.to_string_lossy(),
    });
    let response_text = dispatch_json(&envelope.to_string());
    let response: Value = serde_json::from_str(&response_text)
        .map_err(|_| ResourceSettingsError::InvalidResponse("response document".into()))?;
    if response.get("ok").and_then(Value::as_bool) != Some(true) {
        let error = response.get("error").and_then(Value::as_object);
        let code = error
            .and_then(|error| error.get("code"))
            .and_then(Value::as_str)
            .unwrap_or("unknown_error");
        let message = error
            .and_then(|error| error.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("resource dispatcher rejected the request");
        return Err(ResourceSettingsError::Dispatch {
            code: code.into(),
            message: message.into(),
        });
    }
    ResourceSearchSettings::from_redacted(
        response
            .get("result")
            .ok_or_else(|| ResourceSettingsError::InvalidResponse("result".into()))?,
    )
}

pub fn read(storage_root: &Path) -> Result<ResourceSearchSettings, ResourceSettingsError> {
    request(storage_root, "search.config.read", Map::new())
}

pub fn update(
    storage_root: &Path,
    arguments: Map<String, Value>,
) -> Result<ResourceSearchSettings, ResourceSettingsError> {
    request(storage_root, "search.config.update", arguments)
}

pub struct ResourceSettingsController {
    storage_root: PathBuf,
    settings: Option<ResourceSearchSettings>,
    parallel: f64,
    charlotte_url: String,
    jiuliacg_url: String,
    touchgal_token: String,
    charlotte_key: String,
    jiuliacg_key: String,
    clear_touchgal: bool,
    clear_charlotte_key: bool,
    clear_jiuliacg_key: bool,
    show_touchgal: bool,
    show_charlotte_key: bool,
    show_jiuliacg_key: bool,
    status: Option<String>,
}

impl ResourceSettingsController {
    pub fn new(storage_root: PathBuf) -> Self {
        let mut controller = Self {
            storage_root,
            settings: None,
            parallel: DEFAULT_MAX_PARALLEL as f64,
            charlotte_url: String::new(),
            jiuliacg_url: String::new(),
            touchgal_token: String::new(),
            charlotte_key: String::new(),
            jiuliacg_key: String::new(),
            clear_touchgal: false,
            clear_charlotte_key: false,
            clear_jiuliacg_key: false,
            show_touchgal: false,
            show_charlotte_key: false,
            show_jiuliacg_key: false,
            status: None,
        };
        controller.load();
        controller
    }

    pub fn is_ready(&self) -> bool {
        self.settings.is_some()
    }

    pub fn parallel(&self) -> usize {
        self.parallel.round() as usize
    }

    pub fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }

    pub fn charlotte_url(&self) -> &str {
        &self.charlotte_url
    }

    pub fn jiuliacg_url(&self) -> &str {
        &self.jiuliacg_url
    }

    #[cfg(test)]
    pub fn touchgal_token(&self) -> &str {
        &self.touchgal_token
    }

    #[cfg(test)]
    pub fn charlotte_key(&self) -> &str {
        &self.charlotte_key
    }

    #[cfg(test)]
    pub fn jiuliacg_key(&self) -> &str {
        &self.jiuliacg_key
    }

    pub fn shows_touchgal(&self) -> bool {
        self.show_touchgal
    }

    pub fn shows_charlotte_key(&self) -> bool {
        self.show_charlotte_key
    }

    pub fn shows_jiuliacg_key(&self) -> bool {
        self.show_jiuliacg_key
    }

    pub fn secret_field_view(&self, key: &str) -> String {
        let selected = match key {
            TOUCHGAL_TOKEN_KEY => (&self.touchgal_token, self.show_touchgal),
            CHARLOTTE_KEY_KEY => (&self.charlotte_key, self.show_charlotte_key),
            JIULI_KEY_KEY => (&self.jiuliacg_key, self.show_jiuliacg_key),
            _ => (&self.touchgal_token, false),
        };
        Self::render_secret(selected.0, selected.1)
    }

    fn render_secret(value: &str, visible: bool) -> String {
        if visible {
            value.to_owned()
        } else {
            "•".repeat(value.chars().count())
        }
    }

    pub fn touchgal_helper(&self) -> String {
        self.secret_helper(TOUCHGAL_TOKEN_KEY)
    }

    pub fn charlotte_key_helper(&self) -> String {
        self.secret_helper(CHARLOTTE_KEY_KEY)
    }

    pub fn jiuliacg_key_helper(&self) -> String {
        self.secret_helper(JIULI_KEY_KEY)
    }

    fn secret_helper(&self, key: &str) -> String {
        let (draft, pending_clear, configured) = match key {
            TOUCHGAL_TOKEN_KEY => (
                &self.touchgal_token,
                self.clear_touchgal,
                self.settings
                    .as_ref()
                    .is_some_and(|settings| settings.touchgal_configured),
            ),
            CHARLOTTE_KEY_KEY => (
                &self.charlotte_key,
                self.clear_charlotte_key,
                self.settings
                    .as_ref()
                    .is_some_and(|settings| settings.charlotte_key_configured),
            ),
            JIULI_KEY_KEY => (
                &self.jiuliacg_key,
                self.clear_jiuliacg_key,
                self.settings
                    .as_ref()
                    .is_some_and(|settings| settings.jiuliacg_key_configured),
            ),
            _ => {
                return "尚未配置".into();
            }
        };
        if !draft.is_empty() {
            "保存后更新"
        } else if pending_clear {
            "保存后将清除"
        } else if configured {
            "已配置；留空保留现有值"
        } else {
            "尚未配置"
        }
        .into()
    }

    pub fn load(&mut self) {
        // Local reads are synchronous in this native host. A failure is kept
        // visible in the page and retry remains enabled.
        match read(&self.storage_root) {
            Ok(settings) => {
                self.parallel = settings.max_parallel as f64;
                self.charlotte_url = settings.charlotte_base_url.clone().unwrap_or_default();
                self.jiuliacg_url = settings.jiuliacg_base_url.clone().unwrap_or_default();
                self.touchgal_token.clear();
                self.charlotte_key.clear();
                self.jiuliacg_key.clear();
                self.settings = Some(settings);
                self.status = None;
            }
            Err(error) => {
                self.settings = None;
                self.status = Some(format!("读取设置失败：{error}"));
            }
        }
    }

    pub fn save(&mut self) {
        if !self.is_ready() {
            return;
        }
        let mut arguments = Map::new();
        arguments.insert("maxParallel".into(), json!(self.parallel.round() as u64));
        let insert_secret =
            |arguments: &mut Map<String, Value>, name: &str, draft: &str, pending_clear: bool| {
                if !draft.is_empty() {
                    arguments.insert(name.into(), json!(draft));
                } else if pending_clear {
                    arguments.insert(name.into(), json!(""));
                }
            };
        insert_secret(
            &mut arguments,
            "touchgalToken",
            &self.touchgal_token,
            self.clear_touchgal,
        );
        arguments.insert("charlotteBaseUrl".into(), json!(self.charlotte_url));
        insert_secret(
            &mut arguments,
            "charlotteApiKey",
            &self.charlotte_key,
            self.clear_charlotte_key,
        );
        arguments.insert("jiuliacgBaseUrl".into(), json!(self.jiuliacg_url));
        insert_secret(
            &mut arguments,
            "jiuliacgApiKey",
            &self.jiuliacg_key,
            self.clear_jiuliacg_key,
        );
        match update(&self.storage_root, arguments) {
            Ok(settings) => {
                self.parallel = settings.max_parallel as f64;
                self.settings = Some(settings);
                self.touchgal_token.clear();
                self.charlotte_key.clear();
                self.jiuliacg_key.clear();
                self.clear_touchgal = false;
                self.clear_charlotte_key = false;
                self.clear_jiuliacg_key = false;
                self.status = Some("已保存，下次搜索将使用新的配置".into());
            }
            Err(error) => {
                self.status = Some(format!("保存失败：{error}"));
            }
        }
    }

    pub fn restore_defaults_draft(&mut self) {
        self.touchgal_token.clear();
        self.charlotte_url.clear();
        self.charlotte_key.clear();
        self.jiuliacg_url.clear();
        self.jiuliacg_key.clear();
        self.parallel = DEFAULT_MAX_PARALLEL as f64;
        self.clear_touchgal = true;
        self.clear_charlotte_key = true;
        self.clear_jiuliacg_key = true;
        self.status = Some("保存后将清除这些站点配置".into());
    }

    pub fn apply(&mut self, command: &rustui::core::Command) -> bool {
        use rustui::core::Command;
        match command {
            Command::ChangeNumber { key, value } if key == CONCURRENCY_KEY => {
                if !self.is_ready() {
                    return false;
                }
                let next = value
                    .round()
                    .clamp(MIN_MAX_PARALLEL as f32, MAX_MAX_PARALLEL as f32);
                if (self.parallel as f32 - next).abs() < f32::EPSILON {
                    return false;
                }
                self.parallel = f64::from(next);
                true
            }
            Command::ChangeText { key, value } => self.change_text(key, value),
            Command::Click { key } => self.click(key),
            _ => false,
        }
    }

    fn change_text(&mut self, key: &str, value: &str) -> bool {
        match key {
            CHARLOTTE_URL_KEY => self.charlotte_url = value.to_owned(),
            JIULI_URL_KEY => self.jiuliacg_url = value.to_owned(),
            TOUCHGAL_TOKEN_KEY => {
                self.touchgal_token = edit_secret(&self.touchgal_token, self.show_touchgal, value);
            }
            CHARLOTTE_KEY_KEY => {
                self.charlotte_key =
                    edit_secret(&self.charlotte_key, self.show_charlotte_key, value);
            }
            JIULI_KEY_KEY => {
                self.jiuliacg_key = edit_secret(&self.jiuliacg_key, self.show_jiuliacg_key, value);
            }
            _ => return false,
        }
        true
    }

    fn click(&mut self, key: &str) -> bool {
        match key {
            RELOAD_KEY | RELOAD_TOUCHGAL_KEY => {
                self.load();
                true
            }
            TOUCHGAL_SHOW_KEY => {
                self.show_touchgal = !self.show_touchgal;
                true
            }
            CHARLOTTE_SHOW_KEY => {
                self.show_charlotte_key = !self.show_charlotte_key;
                true
            }
            JIULI_SHOW_KEY => {
                self.show_jiuliacg_key = !self.show_jiuliacg_key;
                true
            }
            TOUCHGAL_CLEAR_KEY if self.is_ready() => {
                self.touchgal_token.clear();
                self.clear_touchgal = true;
                true
            }
            CHARLOTTE_CLEAR_KEY if self.is_ready() => {
                self.charlotte_key.clear();
                self.clear_charlotte_key = true;
                true
            }
            JIULI_CLEAR_KEY if self.is_ready() => {
                self.jiuliacg_key.clear();
                self.clear_jiuliacg_key = true;
                true
            }
            TOUCHGAL_OPEN_KEY => {
                if let Err(error) = open_external_url(TOUCHGAL_DEVELOPER_URL) {
                    self.status = Some(format!("打开 TouchGal 开发者平台失败：{error}"));
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
}

/// Reconstruct a secret draft from controlled input events. Hidden fields show
/// one mask glyph per Unicode scalar, so the character diff translates edits
/// back into the private draft without placing the secret in the view tree.
fn edit_secret(previous: &str, visible: bool, shown: &str) -> String {
    if visible {
        return shown.to_owned();
    }
    let raw: Vec<char> = previous.chars().collect();
    let old: Vec<char> = std::iter::repeat_n('•', raw.len()).collect();
    let new: Vec<char> = shown.chars().collect();
    let prefix = old
        .iter()
        .zip(new.iter())
        .take_while(|(old, new)| old == new)
        .count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(old, new)| old == new)
        .count()
        .min((raw.len() - prefix).min(new.len() - prefix));
    let mut updated: Vec<char> = raw[..prefix].to_vec();
    updated.extend_from_slice(&new[prefix..new.len() - suffix]);
    updated.extend_from_slice(&raw[raw.len() - suffix..]);
    updated.into_iter().collect()
}

fn open_external_url(url: &str) -> Result<(), std::io::Error> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "仅支持 HTTP 或 HTTPS 地址",
        ));
    }
    #[cfg(windows)]
    let mut launch = std::process::Command::new("explorer.exe");
    #[cfg(target_os = "linux")]
    let mut launch = std::process::Command::new("xdg-open");
    #[cfg(target_os = "macos")]
    let mut launch = std::process::Command::new("open");
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    {
        launch.arg(url).spawn()?;
        Ok(())
    }
    #[cfg(target_os = "android")]
    {
        crate::android_host::open_external_url(url)
            .map_err(|message| std::io::Error::new(std::io::ErrorKind::Other, message))
    }
    #[cfg(not(any(
        windows,
        target_os = "linux",
        target_os = "macos",
        target_os = "android"
    )))]
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "当前平台没有可用的外部浏览器",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustui::core::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn isolated_root(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("test clock after epoch")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "gamelauncher-resource-settings-{name}-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).expect("create isolated settings root");
        root
    }

    fn click(key: &str) -> Command {
        Command::Click { key: key.into() }
    }

    fn edit(key: &str, value: &str) -> Command {
        Command::ChangeText {
            key: key.into(),
            value: value.into(),
        }
    }

    #[test]
    fn hidden_edits_reconstruct_the_private_draft() {
        assert_eq!(edit_secret("", false, "abc"), "abc");
        assert_eq!(edit_secret("abc", false, "•••d"), "abcd");
        assert_eq!(edit_secret("abcd", false, "•••"), "abc");
        assert_eq!(edit_secret("abcd", false, "••XY"), "abXY");
        assert_eq!(edit_secret("a秘密", false, "新文本"), "新文本");
        assert_eq!(edit_secret("abc", false, ""), "");
        assert_eq!(edit_secret("abc", true, "a•c"), "a•c");
    }

    #[test]
    fn masked_rendering_never_contains_the_original_secret() {
        let rendered = ResourceSettingsController::render_secret("fixture-value", false);
        assert_eq!(rendered.chars().count(), "fixture-value".chars().count());
        assert!(rendered.chars().all(|character| character == '•'));
        assert!(!rendered.contains("fixture"));
        assert_eq!(
            ResourceSettingsController::render_secret("fixture-value", true),
            "fixture-value"
        );
    }

    #[test]
    fn shared_core_round_trip_applies_keep_clear_and_restore_semantics() {
        let root = isolated_root("round-trip");
        let mut controller = ResourceSettingsController::new(root.clone());
        assert!(controller.is_ready());
        assert_eq!(controller.parallel(), 32);
        assert_eq!(controller.touchgal_helper(), "尚未配置");

        assert!(controller.apply(&Command::ChangeNumber {
            key: CONCURRENCY_KEY.into(),
            value: 64.0,
        }));
        assert!(controller.apply(&edit(TOUCHGAL_TOKEN_KEY, "fixture-touchgal-token")));
        assert!(controller.apply(&edit(CHARLOTTE_URL_KEY, "https://charlotte.example")));
        assert!(controller.apply(&edit(CHARLOTTE_KEY_KEY, "fixture-charlotte-key")));
        assert!(controller.apply(&edit(JIULI_URL_KEY, "https://jiuli.example")));
        assert!(controller.apply(&edit(JIULI_KEY_KEY, "fixture-jiuli-key")));
        assert_eq!(controller.touchgal_helper(), "保存后更新");
        assert_eq!(
            controller
                .secret_field_view(TOUCHGAL_TOKEN_KEY)
                .chars()
                .count(),
            22
        );
        assert!(
            !controller
                .secret_field_view(TOUCHGAL_TOKEN_KEY)
                .contains("fixture")
        );
        assert!(
            !controller
                .secret_field_view(CHARLOTTE_KEY_KEY)
                .contains("fixture")
        );

        assert!(controller.apply(&click(TOUCHGAL_SHOW_KEY)));
        assert_eq!(
            controller.secret_field_view(TOUCHGAL_TOKEN_KEY),
            "fixture-touchgal-token"
        );
        assert!(controller.apply(&click(TOUCHGAL_SHOW_KEY)));
        assert!(
            !controller
                .secret_field_view(TOUCHGAL_TOKEN_KEY)
                .contains("fixture")
        );

        controller.save();
        assert_eq!(controller.status(), Some("已保存，下次搜索将使用新的配置"));
        assert!(controller.touchgal_token().is_empty());
        assert!(controller.charlotte_key().is_empty());
        assert!(controller.jiuliacg_key().is_empty());
        assert_eq!(controller.touchgal_helper(), "已配置；留空保留现有值");

        let stored = read(&root).expect("read saved settings through shared core");
        assert_eq!(stored.max_parallel, 64);
        assert!(stored.touchgal_configured);
        assert!(stored.charlotte_key_configured);
        assert!(stored.jiuliacg_key_configured);
        assert_eq!(
            stored.charlotte_base_url.as_deref(),
            Some("https://charlotte.example")
        );
        assert_eq!(
            stored.jiuliacg_base_url.as_deref(),
            Some("https://jiuli.example")
        );

        // Saving without touching a secret keeps it configured.
        let mut reloaded = ResourceSettingsController::new(root.clone());
        assert_eq!(reloaded.parallel(), 64);
        reloaded.save();
        assert!(
            read(&root)
                .expect("read kept credentials")
                .touchgal_configured
        );

        // Explicit clear sends an empty update field while siblings stay.
        assert!(reloaded.apply(&click(CHARLOTTE_CLEAR_KEY)));
        assert_eq!(reloaded.charlotte_key_helper(), "保存后将清除");
        reloaded.save();
        let after_clear = read(&root).expect("read cleared settings");
        assert!(!after_clear.charlotte_key_configured);
        assert!(after_clear.touchgal_configured);
        assert!(after_clear.jiuliacg_key_configured);

        reloaded.restore_defaults_draft();
        assert_eq!(reloaded.parallel(), 32);
        assert_eq!(reloaded.status(), Some("保存后将清除这些站点配置"));
        assert!(reloaded.charlotte_url().is_empty());
        assert!(reloaded.jiuliacg_url().is_empty());
        reloaded.save();
        let restored = read(&root).expect("read restored settings");
        assert_eq!(restored.max_parallel, 32);
        assert!(!restored.touchgal_configured);
        assert!(!restored.charlotte_key_configured);
        assert!(!restored.jiuliacg_key_configured);
        assert_eq!(restored.charlotte_base_url, None);
        assert_eq!(restored.jiuliacg_base_url, None);

        // Typing a replacement while a clear is pending wins, matching the
        // Flutter page's non-empty-controller precedence.
        assert!(reloaded.apply(&edit(TOUCHGAL_TOKEN_KEY, "fixture-new-token")));
        assert_eq!(reloaded.touchgal_helper(), "保存后更新");
        reloaded.save();
        let replaced = read(&root).expect("read replacement settings");
        assert!(replaced.touchgal_configured);
        assert!(!replaced.charlotte_key_configured);
        assert!(!replaced.jiuliacg_key_configured);
        assert_eq!(replaced.charlotte_base_url, None);
        assert_eq!(replaced.jiuliacg_base_url, None);

        drop(reloaded);
        drop(controller);
        std::fs::remove_dir_all(root).expect("remove isolated test root");
    }

    #[test]
    fn corrupt_document_is_reported_and_reload_recovers_after_repair() {
        let root = isolated_root("corrupt");
        let browser = root.join("browser");
        std::fs::create_dir_all(&browser).expect("create test browser directory");
        let document = browser.join("search-settings.json");
        std::fs::write(&document, b"{not settings").expect("write corrupt test document");

        let mut controller = ResourceSettingsController::new(root.clone());
        assert!(!controller.is_ready());
        let status = controller.status().expect("read failure is visible");
        assert!(
            status.starts_with("读取设置失败：settings_json:"),
            "{status}"
        );
        assert!(!controller.apply(&Command::ChangeNumber {
            key: CONCURRENCY_KEY.into(),
            value: 8.0,
        }));
        controller.save();
        assert!(controller.touchgal_helper() == "尚未配置");

        std::fs::remove_file(&document).expect("repair the isolated test document");
        assert!(controller.apply(&click(RELOAD_KEY)));
        assert!(controller.is_ready());
        assert_eq!(controller.status(), None);
        assert_eq!(controller.parallel(), 32);

        drop(controller);
        std::fs::remove_dir_all(root).expect("remove isolated test root");
    }
}
