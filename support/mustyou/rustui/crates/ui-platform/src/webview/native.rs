use std::{cell::RefCell, collections::HashSet, rc::Rc};

use serde::Deserialize;
use url::{Host, Url};
use webview2_com::{
    DocumentTitleChangedEventHandler, HistoryChangedEventHandler,
    Microsoft::Web::WebView2::Win32::ICoreWebView2, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, take_pwstr,
};
use wry::{WebView, WebViewBuilder, WebViewExtWindows};

use super::*;

struct View {
    window: WindowId,
    webview: WebView,
    trusted_origin: Option<String>,
    allow_script: bool,
    navigation: Navigation,
}

type Navigation = Rc<RefCell<Option<(u64, String)>>>;

fn clear_profile_cookies(webview: &WebView) -> Result<(), String> {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_2;
    use windows_core::Interface;

    let core = webview.webview().cast::<ICoreWebView2_2>().map_err(|error| error.to_string())?;
    // SAFETY: the WebView is alive on its owning UI thread. Both calls use
    // the current WebView2 profile and do not expose cookie data to Rust.
    unsafe {
        core.CookieManager()
            .and_then(|manager| manager.DeleteAllCookies())
            .map_err(|error| error.to_string())
    }
}

pub(crate) struct Manager {
    views: HashMap<WebViewId, View>,
    events: Rc<RefCell<Vec<(WindowId, WebViewEvent)>>>,
    proxy: EventLoopProxy<Wake>,
}

#[derive(Deserialize)]
struct WireMessage {
    id: String,
    method: String,
    payload: serde_json::Value,
}

fn trusted_origin(value: &str) -> Result<String, String> {
    let url = Url::parse(value).map_err(|error| format!("invalid trusted origin: {error}"))?;
    let loopback = match url.host() {
        Some(Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(address)) => address.is_loopback(),
        Some(Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    };
    if !matches!(url.scheme(), "http" | "https")
        || !loopback
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("trusted origin must be an exact HTTP(S) loopback origin".into());
    }
    Ok(url.origin().ascii_serialization())
}

fn has_origin(value: &str, expected: &str) -> bool {
    Url::parse(value).is_ok_and(|url| url.origin().ascii_serialization() == expected)
}

fn bounds(value: Bounds) -> wry::Rect {
    wry::Rect {
        position: wry::dpi::LogicalPosition::new(value.x, value.y).into(),
        size: wry::dpi::LogicalSize::new(value.width, value.height).into(),
    }
}

fn queue(
    events: &Rc<RefCell<Vec<(WindowId, WebViewEvent)>>>,
    proxy: &EventLoopProxy<Wake>,
    window: WindowId,
    event: WebViewEvent,
) {
    events.borrow_mut().push((window, event));
    let _ = proxy.send_event(Wake::WebView);
}

fn callback_result(
    events: &Rc<RefCell<Vec<(WindowId, WebViewEvent)>>>,
    proxy: &EventLoopProxy<Wake>,
    window: WindowId,
    view: WebViewId,
    operation: &'static str,
    result: Result<(), String>,
) {
    if let Err(message) = result {
        queue(
            events,
            proxy,
            window,
            WebViewEvent::Error {
                view,
                operation,
                message,
            },
        );
    }
}

fn history(webview: &ICoreWebView2) -> Result<(bool, bool), String> {
    let mut back = Default::default();
    let mut forward = Default::default();
    unsafe {
        webview
            .CanGoBack(&mut back)
            .map_err(|error| error.to_string())?;
        webview
            .CanGoForward(&mut forward)
            .map_err(|error| error.to_string())?;
    }
    Ok((back.as_bool(), forward.as_bool()))
}

fn install_navigation_events(
    webview: &WebView,
    events: &Rc<RefCell<Vec<(WindowId, WebViewEvent)>>>,
    proxy: &EventLoopProxy<Wake>,
    window: WindowId,
    view: WebViewId,
    trusted_origin: Option<String>,
) -> Result<Navigation, String> {
    let native = webview.webview();
    let navigation: Navigation = Rc::new(RefCell::new(None));
    let mut token = 0;

    let started = navigation.clone();
    let started_events = events.clone();
    let started_proxy = proxy.clone();
    unsafe {
        native
            .add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                    let result = (|| -> Result<(), String> {
                        let args = args.ok_or("navigation start has no event arguments")?;
                        let mut uri = Default::default();
                        let mut navigation_id = 0;
                        let mut cancelled = Default::default();
                        args.Uri(&mut uri).map_err(|error| error.to_string())?;
                        let url = take_pwstr(uri);
                        args.NavigationId(&mut navigation_id)
                            .map_err(|error| error.to_string())?;
                        args.Cancel(&mut cancelled)
                            .map_err(|error| error.to_string())?;
                        if cancelled.as_bool()
                            || trusted_origin
                                .as_ref()
                                .is_some_and(|origin| !has_origin(&url, origin))
                        {
                            if started
                                .borrow()
                                .as_ref()
                                .is_some_and(|(current, _)| *current == navigation_id)
                            {
                                *started.borrow_mut() = None;
                            }
                            return Ok(());
                        }
                        *started.borrow_mut() = Some((navigation_id, url.clone()));
                        queue(
                            &started_events,
                            &started_proxy,
                            window,
                            WebViewEvent::NavigationStarted { view, url },
                        );
                        Ok(())
                    })();
                    callback_result(
                        &started_events,
                        &started_proxy,
                        window,
                        view,
                        "navigate",
                        result,
                    );
                    Ok(())
                })),
                &mut token,
            )
            .map_err(|error| error.to_string())?;
    }

    let completed = navigation.clone();
    let completed_events = events.clone();
    let completed_proxy = proxy.clone();
    unsafe {
        native
            .add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |sender, args| {
                    let result = (|| -> Result<(), String> {
                        let args = args.ok_or("navigation completion has no event arguments")?;
                        let mut navigation_id = 0;
                        args.NavigationId(&mut navigation_id)
                            .map_err(|error| error.to_string())?;
                        let Some((current_id, url)) = completed.borrow().clone() else {
                            return Ok(());
                        };
                        if current_id != navigation_id {
                            return Ok(());
                        }
                        let mut success = Default::default();
                        args.IsSuccess(&mut success)
                            .map_err(|error| error.to_string())?;
                        *completed.borrow_mut() = None;
                        if success.as_bool() {
                            let sender = sender.ok_or("navigation completion has no WebView")?;
                            match history(&sender) {
                                Ok((can_go_back, can_go_forward)) => queue(
                                    &completed_events,
                                    &completed_proxy,
                                    window,
                                    WebViewEvent::HistoryChanged {
                                        view,
                                        can_go_back,
                                        can_go_forward,
                                    },
                                ),
                                Err(message) => queue(
                                    &completed_events,
                                    &completed_proxy,
                                    window,
                                    WebViewEvent::Error {
                                        view,
                                        operation: "history",
                                        message,
                                    },
                                ),
                            }
                            let mut current = Default::default();
                            sender
                                .Source(&mut current)
                                .map_err(|error| error.to_string())?;
                            queue(
                                &completed_events,
                                &completed_proxy,
                                window,
                                WebViewEvent::NavigationFinished {
                                    view,
                                    url: take_pwstr(current),
                                },
                            );
                        } else {
                            let mut status = Default::default();
                            args.WebErrorStatus(&mut status)
                                .map_err(|error| error.to_string())?;
                            return Err(format!(
                                "navigation to {url} failed with WebView2 status {}",
                                status.0
                            ));
                        }
                        Ok(())
                    })();
                    callback_result(
                        &completed_events,
                        &completed_proxy,
                        window,
                        view,
                        "navigate",
                        result,
                    );
                    Ok(())
                })),
                &mut token,
            )
            .map_err(|error| error.to_string())?;
    }

    let title_events = events.clone();
    let title_proxy = proxy.clone();
    unsafe {
        native
            .add_DocumentTitleChanged(
                &DocumentTitleChangedEventHandler::create(Box::new(move |sender, _| {
                    let result = (|| -> Result<(), String> {
                        let sender = sender.ok_or("title change has no WebView")?;
                        let mut title = Default::default();
                        sender
                            .DocumentTitle(&mut title)
                            .map_err(|error| error.to_string())?;
                        queue(
                            &title_events,
                            &title_proxy,
                            window,
                            WebViewEvent::TitleChanged {
                                view,
                                title: take_pwstr(title),
                            },
                        );
                        Ok(())
                    })();
                    callback_result(&title_events, &title_proxy, window, view, "title", result);
                    Ok(())
                })),
                &mut token,
            )
            .map_err(|error| error.to_string())?;
    }

    let history_events = events.clone();
    let history_proxy = proxy.clone();
    unsafe {
        native
            .add_HistoryChanged(
                &HistoryChangedEventHandler::create(Box::new(move |sender, _| {
                    let result = (|| -> Result<(), String> {
                        let sender = sender.ok_or("history change has no WebView")?;
                        let (can_go_back, can_go_forward) = history(&sender)?;
                        queue(
                            &history_events,
                            &history_proxy,
                            window,
                            WebViewEvent::HistoryChanged {
                                view,
                                can_go_back,
                                can_go_forward,
                            },
                        );
                        Ok(())
                    })();
                    callback_result(
                        &history_events,
                        &history_proxy,
                        window,
                        view,
                        "history",
                        result,
                    );
                    Ok(())
                })),
                &mut token,
            )
            .map_err(|error| error.to_string())?;
    }
    Ok(navigation)
}

fn start_navigation(
    navigation: &Navigation,
    action: impl FnOnce() -> wry::Result<()>,
) -> wry::Result<()> {
    let previous = navigation.borrow_mut().take();
    let result = action();
    if result.is_err() && navigation.borrow().is_none() {
        *navigation.borrow_mut() = previous;
    }
    result
}

impl Manager {
    pub(crate) fn new(proxy: EventLoopProxy<Wake>) -> Self {
        Self {
            views: HashMap::new(),
            events: Rc::new(RefCell::new(Vec::new())),
            proxy,
        }
    }
    pub(crate) fn close_window(&mut self, window: WindowId) {
        self.views.retain(|_, view| view.window != window);
    }
    pub(crate) fn pending(&mut self) -> Vec<(WindowId, WebViewEvent)> {
        std::mem::take(&mut *self.events.borrow_mut())
    }

    pub(crate) fn command(
        &mut self,
        command: Command,
        windows: &HashMap<WindowId, Arc<Window>>,
    ) -> Option<(WindowId, WebViewEvent)> {
        let (window, id, operation) = command.target();
        let storage = match &command {
            Command::ClearStorage(_, _, action) => Some(*action),
            _ => None,
        };
        let result = self.execute(command, windows);
        if let Some(action) = storage {
            return Some((
                window,
                WebViewEvent::StorageResult {
                    view: id,
                    action,
                    result: result.map(|_| ()),
                },
            ));
        }
        match result {
            Ok(Some(event)) => Some((window, event)),
            Ok(None) => None,
            Err(message) => Some((
                window,
                WebViewEvent::Error {
                    view: id,
                    operation,
                    message,
                },
            )),
        }
    }

    fn execute(
        &mut self,
        command: Command,
        windows: &HashMap<WindowId, Arc<Window>>,
    ) -> Result<Option<WebViewEvent>, String> {
        if let Command::CreateHtml(window, id, area, html) = command {
            let parent = windows.get(&window).ok_or("parent window is unavailable")?;
            let webview = WebViewBuilder::new()
                .with_bounds(bounds(area))
                .build_as_child(parent.as_ref())
                .map_err(|error| error.to_string())?;
            let navigation =
                install_navigation_events(&webview, &self.events, &self.proxy, window, id, None)?;
            webview
                .load_html(&html)
                .map_err(|error| error.to_string())?;
            self.views.insert(
                id,
                View {
                    window,
                    webview,
                    trusted_origin: None,
                    allow_script: false,
                    navigation,
                },
            );
            return Ok(Some(WebViewEvent::Created { view: id }));
        }
        if let Command::Create(window, id, options) = command {
            let parent = windows.get(&window).ok_or("parent window is unavailable")?;
            let mut origin = None;
            let mut allow_script = false;
            let mut builder = WebViewBuilder::new().with_bounds(bounds(options.bounds));
            if let Some(policy) = options.bridge {
                let expected = trusted_origin(&policy.trusted_origin)?;
                if !has_origin(&options.url, &expected) {
                    return Err("initial URL does not match the trusted bridge origin".into());
                }
                if policy.allowed_methods.is_empty() {
                    return Err("bridge must register at least one allowed method".into());
                }
                let methods: HashSet<_> = policy.allowed_methods.into_iter().collect();
                let ipc_origin = expected.clone();
                let events = self.events.clone();
                let proxy = self.proxy.clone();
                builder = builder.with_ipc_handler(move |request| {
                    let event = if !has_origin(&request.uri().to_string(), &ipc_origin) {
                        WebViewEvent::Error {
                            view: id,
                            operation: "bridge",
                            message: "message from an untrusted origin was rejected".into(),
                        }
                    } else {
                        match serde_json::from_str::<WireMessage>(request.body()) {
                            Ok(message) if methods.contains(&message.method) => {
                                WebViewEvent::Message {
                                    view: id,
                                    request: BridgeRequest {
                                        id: message.id,
                                        method: message.method,
                                        payload_json: message.payload.to_string(),
                                    },
                                }
                            }
                            Ok(_) => WebViewEvent::Error {
                                view: id,
                                operation: "bridge",
                                message: "bridge method is not registered".into(),
                            },
                            Err(error) => WebViewEvent::Error {
                                view: id,
                                operation: "bridge",
                                message: format!("invalid bridge message: {error}"),
                            },
                        }
                    };
                    queue(&events, &proxy, window, event);
                });
                let nav_origin = expected.clone();
                let events = self.events.clone();
                let proxy = self.proxy.clone();
                builder = builder.with_navigation_handler(move |url| {
                    if has_origin(&url, &nav_origin) {
                        true
                    } else {
                        queue(
                            &events,
                            &proxy,
                            window,
                            WebViewEvent::NavigationBlocked { view: id, url },
                        );
                        false
                    }
                });
                origin = Some(expected);
                allow_script = policy.allow_script;
            }
            let webview = builder
                .build_as_child(parent.as_ref())
                .map_err(|error| error.to_string())?;
            let navigation = install_navigation_events(
                &webview,
                &self.events,
                &self.proxy,
                window,
                id,
                origin.clone(),
            )?;
            webview
                .load_url(&options.url)
                .map_err(|error| error.to_string())?;
            self.views.insert(
                id,
                View {
                    window,
                    webview,
                    trusted_origin: origin,
                    allow_script,
                    navigation,
                },
            );
            return Ok(Some(WebViewEvent::Created { view: id }));
        }
        let (window, id, _) = command.target();
        if matches!(command, Command::Close(..)) {
            if self
                .views
                .get(&id)
                .is_some_and(|view| view.window == window)
            {
                self.views.remove(&id);
                return Ok(None);
            }
            return Err("WebView does not belong to this window".into());
        }
        let view = self
            .views
            .get(&id)
            .filter(|view| view.window == window)
            .ok_or("WebView does not belong to this window")?;
        let result = match command {
            Command::Navigate(_, _, url) => {
                if view
                    .trusted_origin
                    .as_ref()
                    .is_some_and(|origin| !has_origin(&url, origin))
                {
                    return Err(
                        "navigation to an untrusted origin is blocked for this bridge".into(),
                    );
                }
                start_navigation(&view.navigation, || view.webview.load_url(&url))
            }
            Command::Reload(..) => start_navigation(&view.navigation, || view.webview.reload()),
            Command::ClearStorage(_, _, StorageAction::Cookies) => {
                return clear_profile_cookies(&view.webview).map(|()| None);
            }
            Command::ClearStorage(..) => {
                return Err("当前 Windows 宿主不支持此清理操作".into());
            }
            Command::Back(..) => start_navigation(&view.navigation, || view.webview.go_back()),
            Command::Forward(..) => {
                start_navigation(&view.navigation, || view.webview.go_forward())
            }
            Command::Bounds(_, _, value) => view.webview.set_bounds(bounds(value)),
            Command::Visible(_, _, value) => view.webview.set_visible(value),
            Command::Evaluate(_, _, script) => {
                let current = view.webview.url().map_err(|error| error.to_string())?;
                if !view.allow_script
                    || !view
                        .trusted_origin
                        .as_ref()
                        .is_some_and(|origin| has_origin(&current, origin))
                {
                    return Err(
                        "script execution requires an explicitly authorized trusted origin".into(),
                    );
                }
                view.webview.evaluate_script(&script)
            }
            Command::Respond(_, _, response) => {
                let current = view.webview.url().map_err(|error| error.to_string())?;
                if !view
                    .trusted_origin
                    .as_ref()
                    .is_some_and(|origin| has_origin(&current, origin))
                {
                    return Err("bridge responses require the trusted origin".into());
                }
                let payload = match response {
                    BridgeResponse::Success { id, payload_json } => {
                        let value: serde_json::Value = serde_json::from_str(&payload_json)
                            .map_err(|error| format!("invalid response payload: {error}"))?;
                        serde_json::json!({"id": id, "ok": true, "payload": value})
                    }
                    BridgeResponse::Error { id, code, message } => {
                        serde_json::json!({"id": id, "ok": false, "error": {"code": code, "message": message}})
                    }
                };
                let script = format!(
                    "window.dispatchEvent(new CustomEvent('rustui:response',{{detail:{payload}}}));"
                );
                view.webview.evaluate_script(&script)
            }
            Command::Stop(..) => {
                return Err("stopping an in-flight navigation is unavailable in this host".into());
            }
            Command::Create(..) | Command::CreateHtml(..) | Command::Close(..) => unreachable!(),
        };
        result.map_err(|error| error.to_string())?;
        Ok(None)
    }
}
