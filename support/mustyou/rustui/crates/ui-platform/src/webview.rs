//! Optional native child WebViews. Wry is used under MIT OR Apache-2.0:
//! <https://github.com/tauri-apps/wry>. A bridge is opt-in and restricted to
//! an explicitly trusted loopback origin and explicitly named methods.

use crate::{AppContext, WindowId};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct WebViewId(pub u64);

/// Coordinates and dimensions are logical pixels relative to the parent window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BridgePolicy {
    /// Exact `http` or `https` origin for `localhost`, `127.0.0.0/8`, or `::1`.
    pub trusted_origin: String,
    /// Only registered method names are delivered to the application.
    pub allowed_methods: Vec<String>,
    /// The application may invoke `evaluate_script` only when this is true.
    pub allow_script: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WebViewOptions {
    pub url: String,
    pub bounds: Bounds,
    pub bridge: Option<BridgePolicy>,
}

/// Incoming JSON must be `{ "id": string, "method": string, "payload": JSON }`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BridgeRequest {
    pub id: String,
    pub method: String,
    pub payload_json: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BridgeResponse {
    Success {
        id: String,
        payload_json: String,
    },
    Error {
        id: String,
        code: String,
        message: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageAction {
    Cache,
    Cookies,
    SessionCookies,
    History,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WebViewEvent {
    StorageResult {
        view: WebViewId,
        action: StorageAction,
        result: Result<(), String>,
    },
    Created {
        view: WebViewId,
    },
    Message {
        view: WebViewId,
        request: BridgeRequest,
    },
    NavigationBlocked {
        view: WebViewId,
        url: String,
    },
    NavigationStarted {
        view: WebViewId,
        url: String,
    },
    NavigationFinished {
        view: WebViewId,
        url: String,
    },
    TitleChanged {
        view: WebViewId,
        title: String,
    },
    Progress {
        view: WebViewId,
        percent: u8,
    },
    HistoryChanged {
        view: WebViewId,
        can_go_back: bool,
        can_go_forward: bool,
    },
    CloseRequested {
        view: WebViewId,
    },
    Closed {
        view: WebViewId,
    },
    Error {
        view: WebViewId,
        operation: &'static str,
        message: String,
    },
}

pub(crate) enum Command {
    Create(WindowId, WebViewId, WebViewOptions),
    CreateHtml(WindowId, WebViewId, Bounds, String),
    Navigate(WindowId, WebViewId, String),
    Reload(WindowId, WebViewId),
    Back(WindowId, WebViewId),
    Forward(WindowId, WebViewId),
    Stop(WindowId, WebViewId),
    ClearStorage(WindowId, WebViewId, StorageAction),
    Bounds(WindowId, WebViewId, Bounds),
    Visible(WindowId, WebViewId, bool),
    Evaluate(WindowId, WebViewId, String),
    Respond(WindowId, WebViewId, BridgeResponse),
    Close(WindowId, WebViewId),
}

impl AppContext {
    pub fn create_webview(&mut self, window: WindowId, options: WebViewOptions) -> WebViewId {
        let id = WebViewId(self.next_webview);
        self.next_webview += 1;
        self.commands.push(crate::Command::WebView(Command::Create(
            window, id, options,
        )));
        id
    }
    /// Creates a local HTML view without a bridge; string-loaded documents have a null origin.
    pub fn create_webview_html(
        &mut self,
        window: WindowId,
        bounds: Bounds,
        html: impl Into<String>,
    ) -> WebViewId {
        let id = WebViewId(self.next_webview);
        self.next_webview += 1;
        self.commands
            .push(crate::Command::WebView(Command::CreateHtml(
                window,
                id,
                bounds,
                html.into(),
            )));
        id
    }
    pub fn webview_navigate(&mut self, window: WindowId, view: WebViewId, url: impl Into<String>) {
        self.commands
            .push(crate::Command::WebView(Command::Navigate(
                window,
                view,
                url.into(),
            )));
    }
    pub fn webview_reload(&mut self, window: WindowId, view: WebViewId) {
        self.commands
            .push(crate::Command::WebView(Command::Reload(window, view)));
    }
    pub fn webview_back(&mut self, window: WindowId, view: WebViewId) {
        self.commands
            .push(crate::Command::WebView(Command::Back(window, view)));
    }
    pub fn webview_forward(&mut self, window: WindowId, view: WebViewId) {
        self.commands
            .push(crate::Command::WebView(Command::Forward(window, view)));
    }
    pub fn webview_stop(&mut self, window: WindowId, view: WebViewId) {
        self.commands
            .push(crate::Command::WebView(Command::Stop(window, view)));
    }
    /// Call only in response to an explicit user request. Cookies and cache
    /// can be shared by all WebViews in the application profile.
    pub fn webview_clear_storage(
        &mut self,
        window: WindowId,
        view: WebViewId,
        action: StorageAction,
    ) {
        self.commands.push(crate::Command::WebView(Command::ClearStorage(
            window, view, action,
        )));
    }

    pub fn webview_set_bounds(&mut self, window: WindowId, view: WebViewId, bounds: Bounds) {
        self.commands.push(crate::Command::WebView(Command::Bounds(
            window, view, bounds,
        )));
    }
    pub fn webview_set_visible(&mut self, window: WindowId, view: WebViewId, visible: bool) {
        self.commands.push(crate::Command::WebView(Command::Visible(
            window, view, visible,
        )));
    }
    pub fn webview_evaluate_script(
        &mut self,
        window: WindowId,
        view: WebViewId,
        script: impl Into<String>,
    ) {
        self.commands
            .push(crate::Command::WebView(Command::Evaluate(
                window,
                view,
                script.into(),
            )));
    }
    pub fn close_webview(&mut self, window: WindowId, view: WebViewId) {
        self.commands
            .push(crate::Command::WebView(Command::Close(window, view)));
    }
    /// Delivers a typed result as a `rustui:response` CustomEvent in a trusted page.
    pub fn webview_respond(&mut self, window: WindowId, view: WebViewId, response: BridgeResponse) {
        self.commands.push(crate::Command::WebView(Command::Respond(
            window, view, response,
        )));
    }
}

impl Command {
    fn target(&self) -> (WindowId, WebViewId, &'static str) {
        match self {
            Self::Create(window, view, _) => (*window, *view, "create"),
            Self::CreateHtml(window, view, _, _) => (*window, *view, "create"),
            Self::Navigate(window, view, _) => (*window, *view, "navigate"),
            Self::Reload(window, view) => (*window, *view, "reload"),
            Self::Back(window, view) => (*window, *view, "back"),
            Self::Forward(window, view) => (*window, *view, "forward"),
            Self::Stop(window, view) => (*window, *view, "stop"),
            Self::ClearStorage(window, view, _) => (*window, *view, "clear_storage"),
            Self::Bounds(window, view, _) => (*window, *view, "bounds"),
            Self::Visible(window, view, _) => (*window, *view, "visibility"),
            Self::Evaluate(window, view, _) => (*window, *view, "evaluate"),
            Self::Respond(window, view, _) => (*window, *view, "respond"),
            Self::Close(window, view) => (*window, *view, "close"),
        }
    }
}

use crate::host::Wake;
use std::{collections::HashMap, sync::Arc};
use winit::{event_loop::EventLoopProxy, window::Window};

#[cfg(all(target_os = "windows", feature = "webview"))]
mod native;

#[cfg(all(target_os = "windows", feature = "webview"))]
pub(crate) use native::Manager;

#[cfg(all(target_os = "android", feature = "android-webview"))]
mod android;
#[cfg(all(target_os = "android", feature = "android-webview"))]
pub(crate) use android::{Manager, available as android_available};

#[cfg(not(any(
    all(target_os = "windows", feature = "webview"),
    all(target_os = "android", feature = "android-webview")
)))]
pub(crate) struct Manager;

#[cfg(not(any(
    all(target_os = "windows", feature = "webview"),
    all(target_os = "android", feature = "android-webview")
)))]
impl Manager {
    pub(crate) fn new(_proxy: EventLoopProxy<Wake>) -> Self {
        Self
    }
    pub(crate) fn close_window(&mut self, _window: WindowId) {}
    pub(crate) fn pending(&mut self) -> Vec<(WindowId, WebViewEvent)> {
        Vec::new()
    }
    pub(crate) fn command(
        &mut self,
        command: Command,
        _windows: &HashMap<WindowId, Arc<Window>>,
    ) -> Option<(WindowId, WebViewEvent)> {
        let (window, view, operation) = command.target();
        if let Command::ClearStorage(_, _, action) = command {
            return Some((window, WebViewEvent::StorageResult {
                view,
                action,
                result: Err("当前平台不支持清理 WebView 数据".into()),
            }));
        }
        Some((window, WebViewEvent::Error { view, operation, message: "native WebView is unavailable on this target or the webview feature is disabled".into() }))
    }
}
