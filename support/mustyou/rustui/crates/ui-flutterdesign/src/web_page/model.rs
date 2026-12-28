use std::{cell::RefCell, rc::Rc};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::workspace::{AppSessionIdentity, AppWorkspaceTabIdentity, WorkspaceUpdate};

/// A detached window restores only its last address and title in a new WebView.
/// The live document, DOM, authentication context and history are not moved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppWebPageSnapshot {
    pub url: String,
    pub title: String,
    pub home_url: String,
}

impl AppWebPageSnapshot {
    pub const SOURCE_KIND: &'static str = "flutter_design_web_page";

    pub fn to_source(&self) -> Value {
        serde_json::json!({ "kind": Self::SOURCE_KIND, "url": self.url,
            "title": self.title, "homeUrl": self.home_url })
    }

    /// Other workspace source kinds return `Ok(None)`; malformed web sources fail.
    pub fn from_source(value: &Value) -> Result<Option<Self>, AppWebSnapshotError> {
        if value.get("kind").and_then(Value::as_str) != Some(Self::SOURCE_KIND) {
            return Ok(None);
        }
        let (Some(url), Some(title), Some(home_url)) = (
            value.get("url").and_then(Value::as_str),
            value.get("title").and_then(Value::as_str),
            value.get("homeUrl").and_then(Value::as_str),
        ) else {
            return Err(AppWebSnapshotError);
        };
        if url.is_empty() || home_url.is_empty() {
            return Err(AppWebSnapshotError);
        }
        Ok(Some(Self {
            url: url.into(),
            title: title.into(),
            home_url: home_url.into(),
        }))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppWebSnapshotError;
impl std::fmt::Display for AppWebSnapshotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("invalid web workspace window data")
    }
}
impl std::error::Error for AppWebSnapshotError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppWebHostStatus {
    Unmounted,
    Creating,
    Ready,
    Unavailable(String),
    Detached,
    Closed,
}

/// Shared between the workspace, tab bar and pending transfer; clones of the
/// handle retain one state, not independent copies of a live browser session.
pub type AppWebTabHandle = Rc<RefCell<AppWebTabState>>;

/// Changes whenever a WebView is recreated, so late events from a previous
/// native child cannot update the restored session. Instances and session IDs
/// are scoped to one controller; multi-page hosts must also key by page/window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AppWebViewInstance(pub u64);

#[derive(Clone, Debug, PartialEq)]
pub struct AppWebTabState {
    pub(crate) tab_identity: AppWorkspaceTabIdentity,
    pub(crate) session_identity: AppSessionIdentity,
    pub(crate) url: String,
    pub(crate) title: String,
    pub(crate) favicon_url: Option<String>,
    pub(crate) is_loading: bool,
    pub(crate) progress: f32,
    pub(crate) can_go_back: bool,
    pub(crate) can_go_forward: bool,
    pub(crate) error_message: Option<String>,
    pub(crate) host_status: AppWebHostStatus,
    pub(crate) host_instance: Option<AppWebViewInstance>,
    pub(crate) visible: bool,
    pub(crate) pending_url: Option<String>,
}

impl AppWebTabState {
    pub fn tab_identity(&self) -> &AppWorkspaceTabIdentity {
        &self.tab_identity
    }
    pub fn session_identity(&self) -> &AppSessionIdentity {
        &self.session_identity
    }
    pub fn url(&self) -> &str {
        &self.url
    }
    pub fn title(&self) -> &str {
        &self.title
    }
    pub fn favicon_url(&self) -> Option<&str> {
        self.favicon_url.as_deref()
    }
    pub fn is_loading(&self) -> bool {
        self.is_loading
    }
    pub fn progress(&self) -> f32 {
        self.progress
    }
    pub fn can_go_back(&self) -> bool {
        self.can_go_back
    }
    pub fn can_go_forward(&self) -> bool {
        self.can_go_forward
    }
    pub fn error_message(&self) -> Option<&str> {
        self.error_message.as_deref()
    }
    pub fn host_status(&self) -> &AppWebHostStatus {
        &self.host_status
    }
    pub fn host_instance(&self) -> Option<AppWebViewInstance> {
        self.host_instance
    }
    pub fn is_disposed(&self) -> bool {
        self.host_status == AppWebHostStatus::Closed
    }
    pub fn is_available(&self) -> bool {
        self.host_status == AppWebHostStatus::Ready
    }
}

/// Host commands contain no script or IPC bridge. A host using ui-platform
/// must preserve its explicit trusted-loopback bridge and navigation rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppWebViewHostCommand {
    Create { url: String, visible: bool },
    Navigate { url: String },
    GoBack,
    GoForward,
    Reload,
    SetVisible(bool),
    Close,
}

/// Minimal adapter boundary. Execution is explicit; completion and later
/// navigation events are returned through `AppWebPageController::host_event`.
pub trait AppWebViewHost {
    fn execute(
        &mut self,
        session: &AppSessionIdentity,
        instance: AppWebViewInstance,
        command: AppWebViewHostCommand,
    ) -> Result<(), String>;
}

/// An adapter sends only facts its WebView can actually report. In particular,
/// a host without title, progress or history callbacks does not invent them.
#[derive(Clone, Debug, PartialEq)]
pub enum AppWebViewHostEvent {
    Created,
    Unavailable(String),
    LoadStarted {
        url: String,
    },
    LoadFinished {
        url: Option<String>,
    },
    UrlChanged(String),
    TitleChanged(String),
    FaviconChanged(Option<String>),
    Progress(f32),
    History {
        can_go_back: bool,
        can_go_forward: bool,
    },
    Error(String),
    NavigationBlocked {
        url: String,
    },
    Closed,
}

/// All effects are explicit; the consumer executes platform, clipboard,
/// external browser and workspace-window actions under its own policy.
#[derive(Clone, Debug)]
pub enum AppWebPageEffect {
    Host {
        session: AppSessionIdentity,
        instance: AppWebViewInstance,
        command: AppWebViewHostCommand,
    },
    /// Execute host-window commands and return their `WorkspaceResponse`.
    /// Source disposal is already handled by the controller's Host Close.
    Workspace(WorkspaceUpdate<AppWebTabHandle>),
    FavoriteChanged {
        url: String,
        is_favorite: bool,
    },
    CopyLink(String),
    OpenExternal(String),
    ExitPage,
}

/// Mirrors Flutter's address normalization; validation and privileged origin
/// decisions remain with the injected WebView host.
pub fn normalize_web_address(input: &str) -> Option<String> {
    let input = input.trim();
    if input.is_empty() || input.chars().any(char::is_control) {
        return None;
    }
    Some(if input.contains("://") || input.starts_with("about:") {
        input.to_owned()
    } else {
        format!("https://{input}")
    })
}
