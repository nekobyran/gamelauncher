//! Android SDK WebView hosted in an Activity-owned panel window.
//! <https://developer.android.com/reference/android/webkit/WebView>

use std::{
    collections::{HashMap, HashSet},
    ffi::c_void,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

use jni::{
    JNIEnv, NativeMethod,
    objects::{JObject, JString, JValue},
    sys::{jboolean, jint, jlong},
};
use serde::Deserialize;
use url::{Host, Url};

use super::*;
use crate::{
    AndroidApp,
    android_ime::{android_log, with_activity},
};

static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);
static READY_TOKEN: AtomicU64 = AtomicU64::new(0);
static ENDPOINTS: OnceLock<Mutex<HashMap<u64, Endpoint>>> = OnceLock::new();

#[derive(Clone)]
struct Endpoint {
    proxy: EventLoopProxy<Wake>,
    events: Arc<Mutex<Vec<RawEvent>>>,
}

struct RawEvent {
    id: WebViewId,
    kind: i32,
    code: i32,
    first: Option<String>,
    second: Option<String>,
}

struct View {
    window: WindowId,
    bounds: Bounds,
    scale: f64,
    origin: Option<String>,
    methods: HashSet<String>,
    allow_script: bool,
    closing: bool,
}

pub(crate) struct Manager {
    app: AndroidApp,
    token: u64,
    views: HashMap<WebViewId, View>,
    events: Arc<Mutex<Vec<RawEvent>>>,
    failure: Option<String>,
}

#[derive(Deserialize)]
struct WireMessage {
    id: String,
    method: String,
    payload: serde_json::Value,
}

pub(crate) fn available() -> bool {
    READY_TOKEN.load(Ordering::Acquire) != 0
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

fn check_bounds(bounds: Bounds, scale: f64) -> Result<(), String> {
    if !bounds.x.is_finite()
        || !bounds.y.is_finite()
        || !bounds.width.is_finite()
        || !bounds.height.is_finite()
        || bounds.width <= 0.0
        || bounds.height <= 0.0
        || !scale.is_finite()
        || scale <= 0.0
    {
        return Err("WebView bounds and scale must be finite and positive".into());
    }
    Ok(())
}

impl Manager {
    pub(crate) fn new(proxy: EventLoopProxy<Wake>, app: AndroidApp) -> Self {
        let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
        let events = Arc::new(Mutex::new(Vec::new()));
        let endpoints = ENDPOINTS.get_or_init(|| Mutex::new(HashMap::new()));
        let mut failure = None;
        if let Ok(mut endpoints) = endpoints.lock() {
            endpoints.insert(
                token,
                Endpoint {
                    proxy,
                    events: events.clone(),
                },
            );
        } else {
            failure = Some("Android WebView endpoint lock failed".to_owned());
        }
        if failure.is_none() {
            if let Err(error) = with_activity(&app, |env, activity| {
                let class = jni::objects::JClass::from(
                    env.call_method(activity, "rustUiNativeClass", "()Ljava/lang/Class;", &[])?
                        .l()?,
                );
                env.register_native_methods(
                    class,
                    &[
                        NativeMethod {
                            name: "nativeWebViewReady".into(),
                            sig: "(JZLjava/lang/String;)V".into(),
                            fn_ptr: native_ready as *mut c_void,
                        },
                        NativeMethod {
                            name: "nativeWebViewEvent".into(),
                            sig: "(JJIILjava/lang/String;Ljava/lang/String;)V".into(),
                            fn_ptr: native_event as *mut c_void,
                        },
                    ],
                )?;
                env.call_method(
                    activity,
                    "attachRustUiWebView",
                    "(J)V",
                    &[JValue::Long(token as jlong)],
                )?;
                Ok(())
            }) {
                failure = Some(error);
            }
        }
        Self {
            app,
            token,
            views: HashMap::new(),
            events,
            failure,
        }
    }

    pub(crate) fn close_window(&mut self, window: WindowId) {
        let ids: Vec<_> = self
            .views
            .iter()
            .filter_map(|(id, view)| (view.window == window).then_some(*id))
            .collect();
        for id in ids {
            if let Err(error) = self.control(id, 8, None) {
                android_log(&format!("Android WebView close: {error}"));
            }
            self.views.remove(&id);
        }
    }

    pub(crate) fn pending(&mut self) -> Vec<(WindowId, WebViewEvent)> {
        let events = match self.events.lock() {
            Ok(mut events) => std::mem::take(&mut *events),
            Err(_) => {
                android_log("Android WebView event queue lock failed");
                return Vec::new();
            }
        };
        let mut output = Vec::new();
        for event in events {
            if event.kind == 0 {
                self.failure = if event.code == 0 {
                    Some(
                        event
                            .first
                            .unwrap_or_else(|| "Android WebView provider is unavailable".into()),
                    )
                } else {
                    None
                };
                continue;
            }
            let Some(view) = self.views.get(&event.id) else {
                continue;
            };
            let window = view.window;
            let id = event.id;
            let result = match event.kind {
                1 if !view.closing => Some(WebViewEvent::Created { view: id }),
                2 if !view.closing => Some(WebViewEvent::NavigationBlocked {
                    view: id,
                    url: event.first.unwrap_or_default(),
                }),
                3 if !view.closing || event.code == 11 => Some(WebViewEvent::Error {
                    view: id,
                    operation: operation_name(event.code),
                    message: event
                        .first
                        .unwrap_or_else(|| "Android WebView operation failed".into()),
                }),
                4 if !view.closing => {
                    let valid = view.origin.as_ref().is_some_and(|origin| {
                        event
                            .first
                            .as_deref()
                            .is_some_and(|url| has_origin(url, origin))
                    });
                    let parsed = event
                        .second
                        .as_deref()
                        .ok_or("missing bridge message")
                        .and_then(|value| {
                            serde_json::from_str::<WireMessage>(value)
                                .map_err(|_| "invalid bridge message")
                        });
                    match parsed {
                        Ok(message) if valid && view.methods.contains(&message.method) => {
                            Some(WebViewEvent::Message {
                                view: id,
                                request: BridgeRequest {
                                    id: message.id,
                                    method: message.method,
                                    payload_json: message.payload.to_string(),
                                },
                            })
                        }
                        Ok(_) => Some(WebViewEvent::Error {
                            view: id,
                            operation: "bridge",
                            message: "bridge origin or method is not authorized".into(),
                        }),
                        Err(error) => Some(WebViewEvent::Error {
                            view: id,
                            operation: "bridge",
                            message: error.into(),
                        }),
                    }
                }
                5 if !view.closing => Some(WebViewEvent::NavigationStarted {
                    view: id,
                    url: event.first.unwrap_or_default(),
                }),
                6 if !view.closing => Some(WebViewEvent::NavigationFinished {
                    view: id,
                    url: event.first.unwrap_or_default(),
                }),
                7 if !view.closing => Some(WebViewEvent::TitleChanged {
                    view: id,
                    title: event.first.unwrap_or_default(),
                }),
                8 if !view.closing => Some(WebViewEvent::Progress {
                    view: id,
                    percent: event.code.clamp(0, 100) as u8,
                }),
                9 if !view.closing => Some(WebViewEvent::HistoryChanged {
                    view: id,
                    can_go_back: event.code & 1 != 0,
                    can_go_forward: event.code & 2 != 0,
                }),
                10 => Some(WebViewEvent::Closed { view: id }),
                11 if !view.closing => Some(WebViewEvent::CloseRequested { view: id }),
                12 => Some(WebViewEvent::StorageResult {
                    view: id,
                    action: match event.code {
                        9 => StorageAction::Cache,
                        10 => StorageAction::Cookies,
                        11 => StorageAction::SessionCookies,
                        12 => StorageAction::History,
                        _ => continue,
                    },
                    result: event.first.map_or(Ok(()), Err),
                }),
                _ => None,
            };
            let failed_create = event.kind == 3 && event.code == 1;
            if event.kind == 3 && event.code == 11 {
                if let Some(view) = self.views.get_mut(&id) {
                    view.closing = false;
                }
            }
            if event.kind == 10 || failed_create {
                self.views.remove(&id);
            }
            if let Some(event) = result {
                output.push((window, event));
            }
        }
        output
    }

    pub(crate) fn command(
        &mut self,
        command: Command,
        windows: &HashMap<WindowId, Arc<Window>>,
    ) -> Option<(WindowId, WebViewEvent)> {
        let (window, id, operation) = command.target();
        if let Command::ClearStorage(_, _, action) = command {
            return self.execute(command, windows).err().map(|message| {
                (window, WebViewEvent::StorageResult {
                    view: id,
                    action,
                    result: Err(message),
                })
            });
        }
        match self.execute(command, windows) {
            Ok(()) => None,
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
    ) -> Result<(), String> {
        let (window, id, _) = command.target();
        if let Some(error) = &self.failure {
            return Err(format!("Android WebView unavailable: {error}"));
        }
        match command {
            Command::CreateHtml(_, _, bounds, html) => {
                let scale = windows
                    .get(&window)
                    .ok_or("parent window is unavailable")?
                    .scale_factor();
                check_bounds(bounds, scale)?;
                self.create(id, true, &html, bounds, scale, None)?;
                self.views.insert(
                    id,
                    View {
                        window,
                        bounds,
                        scale,
                        origin: None,
                        methods: HashSet::new(),
                        allow_script: false,
                        closing: false,
                    },
                );
                Ok(())
            }
            Command::Create(_, _, options) => {
                let scale = windows
                    .get(&window)
                    .ok_or("parent window is unavailable")?
                    .scale_factor();
                check_bounds(options.bounds, scale)?;
                let (origin, methods, allow_script) = if let Some(policy) = options.bridge {
                    let origin = trusted_origin(&policy.trusted_origin)?;
                    if !has_origin(&options.url, &origin) {
                        return Err("initial URL does not match the trusted bridge origin".into());
                    }
                    if policy.allowed_methods.is_empty() {
                        return Err("bridge must register at least one allowed method".into());
                    }
                    (
                        Some(origin),
                        policy.allowed_methods.into_iter().collect(),
                        policy.allow_script,
                    )
                } else {
                    (None, HashSet::new(), false)
                };
                self.create(
                    id,
                    false,
                    &options.url,
                    options.bounds,
                    scale,
                    origin.as_deref(),
                )?;
                self.views.insert(
                    id,
                    View {
                        window,
                        bounds: options.bounds,
                        scale,
                        origin,
                        methods,
                        allow_script,
                        closing: false,
                    },
                );
                Ok(())
            }
            command => {
                let view = self
                    .views
                    .get(&id)
                    .filter(|view| view.window == window && !view.closing)
                    .ok_or("WebView does not belong to this window or is closing")?;
                match command {
                    Command::Navigate(_, _, url) => {
                        if view
                            .origin
                            .as_ref()
                            .is_some_and(|origin| !has_origin(&url, origin))
                        {
                            return Err(
                                "navigation to an untrusted origin is blocked for this bridge"
                                    .into(),
                            );
                        }
                        self.control(id, 1, Some(&url))
                    }
                    Command::Reload(..) => self.control(id, 2, None),
                    Command::Back(..) => self.control(id, 3, None),
                    Command::Forward(..) => self.control(id, 4, None),
                    Command::Stop(..) => self.control(id, 5, None),
                    Command::ClearStorage(_, _, action) => {
                        let operation = match action {
                            StorageAction::Cache => 9,
                            StorageAction::Cookies => 10,
                            StorageAction::SessionCookies => 11,
                            StorageAction::History => 12,
                        };
                        self.control(id, operation, None)
                    }
                    Command::Bounds(_, _, bounds) => {
                        let scale = windows
                            .get(&window)
                            .ok_or("parent window is unavailable")?
                            .scale_factor();
                        check_bounds(bounds, scale)?;
                        self.set_bounds(id, bounds, scale)?;
                        let view = self.views.get_mut(&id).expect("checked WebView");
                        view.bounds = bounds;
                        view.scale = scale;
                        Ok(())
                    }
                    Command::Visible(_, _, value) => self.set_visible(id, value),
                    Command::Evaluate(_, _, script) => {
                        if view.origin.is_none() || !view.allow_script {
                            return Err(
                                "script execution requires an explicitly authorized trusted origin"
                                    .into(),
                            );
                        }
                        self.control(id, 6, Some(&script))
                    }
                    Command::Respond(_, _, response) => {
                        if view.origin.is_none() {
                            return Err("bridge responses require the trusted origin".into());
                        }
                        let payload = match response {
                            BridgeResponse::Success { id, payload_json } => {
                                let value: serde_json::Value = serde_json::from_str(&payload_json)
                                    .map_err(|error| {
                                        format!("invalid response payload: {error}")
                                    })?;
                                serde_json::json!({"id": id, "ok": true, "payload": value})
                            }
                            BridgeResponse::Error { id, code, message } => {
                                serde_json::json!({"id": id, "ok": false, "error": {"code": code, "message": message}})
                            }
                        };
                        self.control(id, 7, Some(&format!("window.dispatchEvent(new CustomEvent('rustui:response',{{detail:{payload}}}));")))
                    }
                    Command::Close(..) => {
                        self.control(id, 8, None)?;
                        self.views.get_mut(&id).expect("checked WebView").closing = true;
                        Ok(())
                    }
                    Command::Create(..) | Command::CreateHtml(..) => unreachable!(),
                }
            }
        }
    }

    pub(crate) fn update_scale(&mut self, window: WindowId, scale: f64) {
        let changed: Vec<_> = self
            .views
            .iter()
            .filter_map(|(id, view)| {
                (view.window == window && !view.closing && view.scale != scale)
                    .then_some((*id, view.bounds))
            })
            .collect();
        for (id, bounds) in changed {
            match self.set_bounds(id, bounds, scale) {
                Ok(()) => {
                    if let Some(view) = self.views.get_mut(&id) {
                        view.scale = scale;
                    }
                }
                Err(error) => queue(
                    self.token,
                    RawEvent {
                        id,
                        kind: 3,
                        code: 7,
                        first: Some(error),
                        second: None,
                    },
                ),
            }
        }
    }

    fn create(
        &self,
        id: WebViewId,
        html: bool,
        content: &str,
        bounds: Bounds,
        scale: f64,
        origin: Option<&str>,
    ) -> Result<(), String> {
        with_activity(&self.app, |env, activity| {
            let content = JObject::from(env.new_string(content)?);
            let origin = if let Some(origin) = origin {
                JObject::from(env.new_string(origin)?)
            } else {
                JObject::null()
            };
            env.call_method(
                activity,
                "createRustUiWebView",
                "(JJZLjava/lang/String;DDDDDLjava/lang/String;)V",
                &[
                    JValue::Long(self.token as jlong),
                    JValue::Long(id.0 as jlong),
                    JValue::Bool(u8::from(html)),
                    JValue::Object(&content),
                    JValue::Double(bounds.x),
                    JValue::Double(bounds.y),
                    JValue::Double(bounds.width),
                    JValue::Double(bounds.height),
                    JValue::Double(scale),
                    JValue::Object(&origin),
                ],
            )?;
            Ok(())
        })
    }

    fn set_bounds(&self, id: WebViewId, bounds: Bounds, scale: f64) -> Result<(), String> {
        with_activity(&self.app, |env, activity| {
            env.call_method(
                activity,
                "setRustUiWebViewBounds",
                "(JJDDDDD)V",
                &[
                    JValue::Long(self.token as jlong),
                    JValue::Long(id.0 as jlong),
                    JValue::Double(bounds.x),
                    JValue::Double(bounds.y),
                    JValue::Double(bounds.width),
                    JValue::Double(bounds.height),
                    JValue::Double(scale),
                ],
            )?;
            Ok(())
        })
    }

    fn set_visible(&self, id: WebViewId, visible: bool) -> Result<(), String> {
        with_activity(&self.app, |env, activity| {
            env.call_method(
                activity,
                "setRustUiWebViewVisible",
                "(JJZ)V",
                &[
                    JValue::Long(self.token as jlong),
                    JValue::Long(id.0 as jlong),
                    JValue::Bool(u8::from(visible)),
                ],
            )?;
            Ok(())
        })
    }

    fn control(&self, id: WebViewId, operation: i32, payload: Option<&str>) -> Result<(), String> {
        with_activity(&self.app, |env, activity| {
            let payload = if let Some(payload) = payload {
                JObject::from(env.new_string(payload)?)
            } else {
                JObject::null()
            };
            env.call_method(
                activity,
                "controlRustUiWebView",
                "(JJILjava/lang/String;)V",
                &[
                    JValue::Long(self.token as jlong),
                    JValue::Long(id.0 as jlong),
                    JValue::Int(operation),
                    JValue::Object(&payload),
                ],
            )?;
            Ok(())
        })
    }
}

impl Drop for Manager {
    fn drop(&mut self) {
        let _ = READY_TOKEN.compare_exchange(self.token, 0, Ordering::AcqRel, Ordering::Acquire);
        if let Some(endpoints) = ENDPOINTS.get() {
            if let Ok(mut endpoints) = endpoints.lock() {
                endpoints.remove(&self.token);
            }
        }
        if let Err(error) = with_activity(&self.app, |env, activity| {
            env.call_method(
                activity,
                "detachRustUiWebView",
                "(J)V",
                &[JValue::Long(self.token as jlong)],
            )?;
            Ok(())
        }) {
            android_log(&format!("Android WebView shutdown: {error}"));
        }
    }
}

fn operation_name(code: i32) -> &'static str {
    match code {
        1 => "create",
        2 => "navigate",
        3 => "reload",
        4 => "back",
        5 => "forward",
        6 => "stop",
        7 => "bounds",
        8 => "visibility",
        9 => "evaluate",
        10 => "respond",
        11 => "close",
        _ => "bridge",
    }
}

fn endpoint(token: u64) -> Option<Endpoint> {
    ENDPOINTS.get()?.lock().ok()?.get(&token).cloned()
}

fn queue(token: u64, event: RawEvent) {
    if let Some(endpoint) = endpoint(token) {
        match endpoint.events.lock() {
            Ok(mut events) => events.push(event),
            Err(_) => android_log("Android WebView event queue lock failed"),
        }
        let _ = endpoint.proxy.send_event(Wake::WebView);
    }
}

fn java_string(env: &mut JNIEnv<'_>, value: &JString<'_>) -> Option<String> {
    if value.is_null() {
        None
    } else {
        env.get_string(value).ok().map(String::from)
    }
}

extern "system" fn native_ready(
    mut env: JNIEnv<'_>,
    _this: JObject<'_>,
    token: jlong,
    ready: jboolean,
    reason: JString<'_>,
) {
    let token = token as u64;
    if endpoint(token).is_none() {
        return;
    }
    if ready != 0 {
        READY_TOKEN.store(token, Ordering::Release);
    } else {
        let _ = READY_TOKEN.compare_exchange(token, 0, Ordering::AcqRel, Ordering::Acquire);
    }
    let reason = java_string(&mut env, &reason);
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    queue(
        token,
        RawEvent {
            id: WebViewId(0),
            kind: 0,
            code: i32::from(ready != 0),
            first: reason,
            second: None,
        },
    );
}

extern "system" fn native_event(
    mut env: JNIEnv<'_>,
    _this: JObject<'_>,
    token: jlong,
    id: jlong,
    kind: jint,
    code: jint,
    first: JString<'_>,
    second: JString<'_>,
) {
    let first = java_string(&mut env, &first);
    let second = java_string(&mut env, &second);
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    queue(
        token as u64,
        RawEvent {
            id: WebViewId(id as u64),
            kind,
            code,
            first,
            second,
        },
    );
}
