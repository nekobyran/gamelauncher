//! Persisted resource search credentials.
//!
//! `search.config.read` and `search.config.update` answer from one small document
//! under the storage root, so the TouchGal token and the self hosted Charlotte and
//! JiuLiACG addresses and integration keys survive a restart. A settings screen
//! sends a secret once in an update; no read ever hands one back. A read reports only
//! whether a credential is configured, and the search path opens the file itself, so
//! the value never has to leave Rust after it was stored.
//!
//! The document is rewritten with a read-modify-write cycle, so two updates that
//! interleave would drop one of the two changes. Every read and write therefore takes
//! one short process-wide lock, and an update always reads the newest document before
//! it merges its own arguments in.
//!
//! The document is private request material, so it lives next to the browser session
//! store under `<storageRoot>/browser` and is written through a sibling temporary
//! file and a rename, the same way the browser store rewrites its own documents.
//! Reading is part of the search path, so a document that cannot be read or parsed is
//! reported instead of being taken for "nothing is configured": the user would
//! otherwise see a source claim it needs a key that is stored.

use crate::resource_search::context::SearchConfig;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::error::Error;
use std::fmt::{Display, Formatter};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// Schema of the settings document.
pub const SEARCH_SETTINGS_SCHEMA: &str = "gamelaucher.resource-search-settings/v1";

/// File under `<storageRoot>/browser` that holds the settings.
pub const SEARCH_SETTINGS_FILE: &str = "search-settings.json";

/// Machine readable codes this module reports.
pub mod error_codes {
    /// The settings document could not be read or written.
    pub const SETTINGS_IO: &str = "settings_io";
    /// The settings document is not the documented document.
    pub const SETTINGS_JSON: &str = "settings_json";
    /// One update argument has the wrong type.
    pub const SETTINGS_ARGUMENTS: &str = "invalid_request";
}

/// The stored resource search credentials.
///
/// The field names are the argument names the dispatch methods use, so the document
/// a settings screen writes reads like the call that wrote it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchSettings {
    #[serde(default = "current_schema")]
    pub schema: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub touchgal_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charlotte_base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charlotte_api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jiuliacg_base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jiuliacg_api_key: Option<String>,
    #[serde(default = "default_max_parallel")]
    pub max_parallel: usize,
}

fn default_max_parallel() -> usize {
    crate::resource_search::DEFAULT_MAX_PARALLEL
}

fn current_schema() -> String {
    SEARCH_SETTINGS_SCHEMA.to_string()
}

impl Default for SearchSettings {
    fn default() -> Self {
        Self {
            schema: current_schema(),
            touchgal_token: None,
            charlotte_base_url: None,
            charlotte_api_key: None,
            jiuliacg_base_url: None,
            jiuliacg_api_key: None,
            max_parallel: default_max_parallel(),
        }
    }
}

impl SearchSettings {
    /// The document as a client may see it: which credentials are configured, and
    /// the site address. The token and the API key are never part of it.
    pub fn redacted(&self) -> Value {
        json!({
            "schema": SEARCH_SETTINGS_SCHEMA,
            "configured": {
                "touchgalToken": self.touchgal_token.is_some(),
                "charlotteBaseUrl": self.charlotte_base_url.is_some(),
                "charlotteApiKey": self.charlotte_api_key.is_some(),
                "jiuliacgBaseUrl": self.jiuliacg_base_url.is_some(),
                "jiuliacgApiKey": self.jiuliacg_api_key.is_some(),
            },
            "charlotteBaseUrl": self.charlotte_base_url,
            "jiuliacgBaseUrl": self.jiuliacg_base_url,
            "maxParallel": self.max_parallel,
        })
    }

    /// Applies one `search.config.update` arguments object.
    ///
    /// An absent field keeps the stored value, an explicit `null` clears it and a
    /// string replaces it. A blank string clears the field too, so a settings screen
    /// that empties a box does not have to send a null. An argument of another type
    /// is refused; the message names the field and the value's type, never the value
    /// itself, so a request that carried a secret by mistake cannot echo it back
    /// through the failure.
    pub fn apply(&mut self, arguments: &Map<String, Value>) -> Result<(), String> {
        if let Some(value) = arguments.get("maxParallel") {
            self.max_parallel = value
                .as_u64()
                .filter(|value| (1..=crate::resource_search::MAX_PARALLEL as u64).contains(value))
                .ok_or("maxParallel must be an integer between 1 and 64")?
                as usize;
        }
        for (name, stored) in [
            ("touchgalToken", &mut self.touchgal_token),
            ("charlotteBaseUrl", &mut self.charlotte_base_url),
            ("charlotteApiKey", &mut self.charlotte_api_key),
            ("jiuliacgBaseUrl", &mut self.jiuliacg_base_url),
            ("jiuliacgApiKey", &mut self.jiuliacg_api_key),
        ] {
            match arguments.get(name) {
                None => {}
                Some(Value::Null) => *stored = None,
                Some(Value::String(text)) => {
                    let text = text.trim();
                    *stored = if text.is_empty() {
                        None
                    } else {
                        Some(text.to_string())
                    };
                }
                Some(other) => {
                    return Err(format!(
                        "argument {name:?} must be a string or null, got {}",
                        json_type_name(other)
                    ))
                }
            }
        }
        Ok(())
    }

    /// Fills the credentials a search request did not carry itself.
    ///
    /// The request wins, so the probe and a caller that reads its key from
    /// somewhere else keep deciding for itself.
    pub fn merge_into(&self, config: &mut SearchConfig) {
        config.max_parallel = self.max_parallel;
        if config.touchgal_api_token.is_none() {
            config.touchgal_api_token = self.touchgal_token.clone();
        }
        if config.charlotte_base_url.is_none() {
            config.charlotte_base_url = self.charlotte_base_url.clone();
        }
        if config.charlotte_api_key.is_none() {
            config.charlotte_api_key = self.charlotte_api_key.clone();
        }
        if config.jiuliacg_base_url.is_none() {
            config.jiuliacg_base_url = self.jiuliacg_base_url.clone();
        }
        if config.jiuliacg_api_key.is_none() {
            config.jiuliacg_api_key = self.jiuliacg_api_key.clone();
        }
    }
}

/// Applies one `search.config.update` under the settings lock.
///
/// The read, the merge and the write are one critical section, so two updates that
/// arrive together keep both changes instead of the later one overwriting a field
/// the earlier one set. The returned document is the redacted view, which is the
/// only shape a caller ever receives.
pub fn update(storage_root: &Path, arguments: &Map<String, Value>) -> Result<Value, SettingsError> {
    let _guard = lock_settings();
    let mut stored = read_document(storage_root)?;
    stored
        .apply(arguments)
        .map_err(|message| SettingsError::new(error_codes::SETTINGS_ARGUMENTS, message))?;
    write_document(storage_root, &stored)?;
    Ok(stored.redacted())
}

/// The name of a JSON value's type, for a message that must not echo the value.
fn json_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

/// One process-wide lock over the settings document.
///
/// The temporary-file rename makes a single write atomic, but a read-modify-write
/// pair is not, so this lock serialises the two updates that would otherwise both
/// read the old document and write one of the two changes away. It is held for one
/// small file read or write only.
fn lock_settings() -> std::sync::MutexGuard<'static, ()> {
    static SETTINGS_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    SETTINGS_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The document of one storage root.
///
/// Private request material lives beside the browser session store, so a storage
/// root carries one private subtree instead of one per feature.
pub fn settings_path(storage_root: &Path) -> PathBuf {
    storage_root
        .join(crate::browser_state::BROWSER_DIRECTORY)
        .join(SEARCH_SETTINGS_FILE)
}

/// Reads the settings of one storage root.
///
/// A root that holds no document yet reads as a document with nothing configured,
/// which is what a fresh installation is. The read takes the settings lock, so it
/// never observes an update half way through its read-modify-write cycle.
pub fn load(storage_root: &Path) -> Result<SearchSettings, SettingsError> {
    let _guard = lock_settings();
    read_document(storage_root)
}

/// Reads the settings document without taking the lock.
///
/// The lock holder calls this, so the critical section stays one file read.
fn read_document(storage_root: &Path) -> Result<SearchSettings, SettingsError> {
    let path = settings_path(storage_root);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(SearchSettings::default())
        }
        Err(error) => {
            return Err(SettingsError::io(format!(
                "{} could not be read: {error}",
                path.display()
            )))
        }
    };
    serde_json::from_str(&text).map_err(|error| {
        SettingsError::json(format!(
            "{} is not a settings document: {error}",
            path.display()
        ))
    })
}

/// Rewrites the settings of one storage root.
///
/// The document is written to a sibling temporary file and renamed into place, so a
/// crash never leaves a half written settings file behind. The write takes the
/// settings lock, so it cannot interleave with another update's read-modify-write.
pub fn save(storage_root: &Path, settings: &SearchSettings) -> Result<(), SettingsError> {
    let _guard = lock_settings();
    write_document(storage_root, settings)
}

/// Writes the settings document without taking the lock.
fn write_document(storage_root: &Path, settings: &SearchSettings) -> Result<(), SettingsError> {
    let path = settings_path(storage_root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            SettingsError::io(format!(
                "{} could not be created: {error}",
                parent.display()
            ))
        })?;
    }
    let text = serde_json::to_string(settings).map_err(|error| {
        SettingsError::json(format!("the settings could not be encoded: {error}"))
    })?;
    let temporary = path.with_extension("writing");
    fs::write(&temporary, text.as_bytes()).map_err(|error| {
        SettingsError::io(format!(
            "{} could not be written: {error}",
            temporary.display()
        ))
    })?;
    fs::rename(&temporary, &path).map_err(|error| {
        SettingsError::io(format!("{} could not be replaced: {error}", path.display()))
    })
}

/// Counter of search credential changes.
///
/// `SearchConfig::session_generation` is the search answer cache identity, so every
/// change of the stored credentials or of the browser session bumps it. A job that
/// swept the sites under the previous credentials can then never be replayed from a
/// cached answer under the new ones.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// The current generation, for the search configuration.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// Records one credential change and returns the new generation.
pub fn bump_generation() -> u64 {
    GENERATION.fetch_add(1, Ordering::Relaxed) + 1
}

/// A settings failure carrying one of [`error_codes`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsError {
    pub code: &'static str,
    pub message: String,
}

impl SettingsError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn io(message: impl Into<String>) -> Self {
        Self::new(error_codes::SETTINGS_IO, message)
    }

    pub fn json(message: impl Into<String>) -> Self {
        Self::new(error_codes::SETTINGS_JSON, message)
    }
}

impl Display for SettingsError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl Error for SettingsError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configurable_parallel_persists_and_supplies_the_search_configuration() {
        let root = root("concurrency");
        assert_eq!(load(&root).unwrap().redacted()["maxParallel"], 32);
        let args = serde_json::from_value(json!({"maxParallel":64})).unwrap();
        assert_eq!(update(&root, &args).unwrap()["maxParallel"], 64);
        let stored = load(&root).unwrap();
        let mut config = SearchConfig::default();
        stored.merge_into(&mut config);
        assert_eq!(config.max_parallel, 64);
        for invalid in [json!(0), json!(65), json!(2.5), json!("8")] {
            assert!(update(
                &root,
                &serde_json::from_value(json!({"maxParallel":invalid})).unwrap()
            )
            .is_err());
        }
        assert_eq!(load(&root).unwrap().redacted()["maxParallel"], 64);
        let _ = fs::remove_dir_all(root);
    }

    fn root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "gamelaucher-search-settings-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        root
    }

    #[test]
    fn a_stored_document_is_read_back_and_stays_out_of_the_redacted_view() {
        let root = root("roundtrip");
        let mut settings = load(&root).expect("a fresh root reads");
        assert_eq!(settings, SearchSettings::default());

        let arguments: Map<String, Value> = serde_json::from_str(
            r#"{"touchgalToken":"  tgal_live_x  ","charlotteBaseUrl":"https://charlotte.example","charlotteApiKey":"key-1","jiuliacgBaseUrl":"https://jiuli.example","jiuliacgApiKey":"jiuli-key-1"}"#,
        )
        .expect("the arguments decode");
        settings.apply(&arguments).expect("the update applies");
        save(&root, &settings).expect("the document is written");

        let stored = load(&root).expect("the document reads back");
        assert_eq!(stored.touchgal_token.as_deref(), Some("tgal_live_x"));
        assert_eq!(
            stored.charlotte_base_url.as_deref(),
            Some("https://charlotte.example")
        );
        assert_eq!(stored.charlotte_api_key.as_deref(), Some("key-1"));
        assert_eq!(
            stored.jiuliacg_base_url.as_deref(),
            Some("https://jiuli.example")
        );
        assert_eq!(stored.jiuliacg_api_key.as_deref(), Some("jiuli-key-1"));

        let redacted = stored.redacted().to_string();
        assert!(!redacted.contains("tgal_live_x"), "{redacted}");
        assert!(!redacted.contains("key-1"), "{redacted}");
        assert!(!redacted.contains("jiuli-key-1"), "{redacted}");
        assert_eq!(
            stored.redacted()["configured"]["touchgalToken"],
            Value::Bool(true)
        );
        assert_eq!(
            stored.redacted()["charlotteBaseUrl"],
            Value::String("https://charlotte.example".to_string())
        );
        assert_eq!(
            stored.redacted()["jiuliacgBaseUrl"],
            Value::String("https://jiuli.example".to_string())
        );

        // The document carries no directory of its own: a later update through the
        // temporary file leaves nothing behind.
        assert!(!settings_path(&root).with_extension("writing").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_update_keeps_a_field_it_does_not_name_and_clears_the_one_it_nulls() {
        let mut settings = SearchSettings {
            touchgal_token: Some("kept".to_string()),
            charlotte_api_key: Some("dropped".to_string()),
            ..SearchSettings::default()
        };

        let arguments: Map<String, Value> =
            serde_json::from_str(r#"{"charlotteApiKey":null,"charlotteBaseUrl":"  "}"#)
                .expect("the arguments decode");
        settings.apply(&arguments).expect("the update applies");

        assert_eq!(settings.touchgal_token.as_deref(), Some("kept"));
        assert_eq!(settings.charlotte_api_key, None);
        assert_eq!(settings.charlotte_base_url, None);

        let wrong: Map<String, Value> =
            serde_json::from_str(r#"{"touchgalToken":7}"#).expect("the arguments decode");
        let message = settings.apply(&wrong).expect_err("a number is refused");
        assert!(message.contains("touchgalToken"), "{message}");
        assert_eq!(settings.touchgal_token.as_deref(), Some("kept"));
    }

    #[test]
    fn a_document_that_does_not_parse_is_reported_instead_of_read_as_empty() {
        let root = root("broken");
        let path = settings_path(&root);
        fs::create_dir_all(path.parent().expect("the document has a parent"))
            .expect("the browser directory is created");
        fs::write(&path, b"{ not a document").expect("the document is written");

        let error = load(&root).expect_err("a broken document is reported");
        assert_eq!(error.code, error_codes::SETTINGS_JSON);
        assert!(error.message.contains("search-settings.json"), "{error}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_generation_only_moves_forward() {
        // The counter is one process wide, so the test asserts the direction rather
        // than the exact distance.
        let first = bump_generation();
        let second = bump_generation();
        assert!(second > first);
        assert!(generation() >= second);
    }
}
