//! Android virtual accessibility nodes backed by the application's semantics.
//! Android's provider contract is documented at
//! <https://developer.android.com/reference/android/view/accessibility/AccessibilityNodeProvider>.

use std::{
    collections::HashMap,
    ffi::c_void,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

use jni::{
    JNIEnv, NativeMethod,
    objects::{JObject, JString, JValue},
    sys::{jboolean, jdouble, jint, jlong},
};
use winit::event_loop::EventLoopProxy;

use crate::{
    AndroidApp, SemanticAction, SemanticRole, Semantics,
    android_ime::{android_log, with_activity},
    host::Wake,
};

static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);
static READY_TOKEN: AtomicU64 = AtomicU64::new(0);
static ENDPOINTS: OnceLock<Mutex<HashMap<u64, EventLoopProxy<Wake>>>> = OnceLock::new();

#[derive(Debug)]
pub(crate) enum AndroidAccessibilityMessage {
    Ready(bool),
    Action { node: u64, action: SemanticAction },
    Error(String),
}

pub(crate) fn available() -> bool {
    READY_TOKEN.load(Ordering::Acquire) != 0
}

pub(crate) struct AndroidAccessibilityBridge {
    app: AndroidApp,
    token: u64,
    active: bool,
    last: Option<(Semantics, f64)>,
}

impl AndroidAccessibilityBridge {
    pub fn install(app: AndroidApp, proxy: EventLoopProxy<Wake>) -> Result<Self, String> {
        let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
        let endpoints = ENDPOINTS.get_or_init(|| Mutex::new(HashMap::new()));
        endpoints
            .lock()
            .map_err(|_| "Android accessibility endpoint lock failed")?
            .insert(token, proxy);
        let installed = with_activity(&app, |env, activity| {
            let class = jni::objects::JClass::from(
                env.call_method(activity, "rustUiNativeClass", "()Ljava/lang/Class;", &[])?
                    .l()?,
            );
            env.register_native_methods(
                class,
                &[
                    NativeMethod {
                        name: "nativeAccessibilityAction".into(),
                        sig: "(JJILjava/lang/String;D)V".into(),
                        fn_ptr: native_action as *mut c_void,
                    },
                    NativeMethod {
                        name: "nativeAccessibilityReady".into(),
                        sig: "(JZ)V".into(),
                        fn_ptr: native_ready as *mut c_void,
                    },
                ],
            )?;
            env.call_method(
                activity,
                "attachRustUiAccessibility",
                "(J)V",
                &[JValue::Long(token as jlong)],
            )?;
            Ok(())
        });
        if let Err(error) = installed {
            if let Ok(mut endpoints) = endpoints.lock() {
                endpoints.remove(&token);
            }
            return Err(error);
        }
        Ok(Self {
            app,
            token,
            active: false,
            last: None,
        })
    }

    pub fn active(&self) -> bool {
        self.active
    }

    // Called on attachment and service changes, never during frame generation.
    pub fn refresh_subscription(&mut self) -> Result<(), String> {
        let subscribed = with_activity(&self.app, |env, activity| {
            let service = env.new_string("accessibility")?;
            let manager = env
                .call_method(
                    activity,
                    "getSystemService",
                    "(Ljava/lang/String;)Ljava/lang/Object;",
                    &[JValue::Object(&service)],
                )?
                .l()?;
            env.call_method(manager, "isEnabled", "()Z", &[])?.z()
        });
        // A failed capability query must not suppress assistive technology.
        self.active = subscribed.as_ref().copied().unwrap_or(true);
        if !subscribed? {
            self.clear()?;
        }
        Ok(())
    }

    pub fn sync(&mut self, semantics: Option<Semantics>, scale: f64) -> Result<(), String> {
        let Some(semantics) = semantics else {
            return self.clear();
        };
        if self
            .last
            .as_ref()
            .is_some_and(|(last, last_scale)| *last == semantics && *last_scale == scale)
        {
            return Ok(());
        }
        if !semantics.nodes.iter().any(|node| node.id == semantics.root) {
            return Err("Android accessibility snapshot has no root node".into());
        }
        let len = i32::try_from(semantics.nodes.len())
            .map_err(|_| "Android accessibility snapshot is too large")?;
        let mut ids = Vec::with_capacity(len as usize);
        let mut parents = Vec::with_capacity(len as usize);
        let mut roles = Vec::with_capacity(len as usize);
        let mut flags = Vec::with_capacity(len as usize);
        let mut bounds = Vec::with_capacity(len as usize * 4);
        let mut ranges = Vec::with_capacity(len as usize * 3);
        for node in &semantics.nodes {
            ids.push(node.id as jlong);
            parents.push(node.parent.unwrap_or_default() as jlong);
            roles.push(match node.role {
                SemanticRole::Group | SemanticRole::ContentInfo | SemanticRole::Region => 0,
                SemanticRole::Tab => 13,
                SemanticRole::TabList => 14,
                SemanticRole::Dialog => 1,
                SemanticRole::Heading => 2,
                SemanticRole::Text => 3,
                SemanticRole::Button | SemanticRole::Link => 4,
                SemanticRole::Image => 15,
                SemanticRole::Switch => 5,
                SemanticRole::CheckBox => 6,
                SemanticRole::Radio => 7,
                SemanticRole::TextInput => 8,
                SemanticRole::Slider => 9,
                SemanticRole::Progress => 10,
                SemanticRole::ScrollView => 11,
                SemanticRole::Separator => 12,
            });
            let mut node_flags = 0;
            if node.parent.is_some() {
                node_flags |= 1;
            }
            if node.disabled {
                node_flags |= 2;
            }
            if let Some(checked) = node.checked {
                node_flags |= 4;
                if checked {
                    node_flags |= 8;
                }
            }
            if let Some(selected) = node.selected {
                node_flags |= 16;
                if selected {
                    node_flags |= 32;
                }
            }
            if node.range.is_some() {
                node_flags |= 64;
            }
            if node.input_excluded {
                node_flags |= 128;
            }
            if node.obscured_input {
                node_flags |= 256;
            }
            flags.push(node_flags);
            bounds.extend([
                node.bounds.x as f32,
                node.bounds.y as f32,
                node.bounds.width as f32,
                node.bounds.height as f32,
            ]);
            if let Some(range) = node.range {
                ranges.extend([range.min as f32, range.max as f32, range.value as f32]);
            } else {
                ranges.extend([0.0, 0.0, 0.0]);
            }
        }
        let token = self.token as jlong;
        with_activity(&self.app, |env, activity| {
            let jids = env.new_long_array(len)?;
            env.set_long_array_region(&jids, 0, &ids)?;
            let jparents = env.new_long_array(len)?;
            env.set_long_array_region(&jparents, 0, &parents)?;
            let jroles = env.new_int_array(len)?;
            env.set_int_array_region(&jroles, 0, &roles)?;
            let jflags = env.new_int_array(len)?;
            env.set_int_array_region(&jflags, 0, &flags)?;
            let jbounds = env.new_float_array(len * 4)?;
            env.set_float_array_region(&jbounds, 0, &bounds)?;
            let jranges = env.new_float_array(len * 3)?;
            env.set_float_array_region(&jranges, 0, &ranges)?;
            let names = env.new_object_array(len, "java/lang/String", JObject::null())?;
            let values = env.new_object_array(len, "java/lang/String", JObject::null())?;
            for (index, node) in semantics.nodes.iter().enumerate() {
                let name = env.new_string(&node.name)?;
                env.set_object_array_element(&names, index as jint, &name)?;
                env.delete_local_ref(name)?;
                if let Some(value) = &node.value {
                    let value = env.new_string(value)?;
                    env.set_object_array_element(&values, index as jint, &value)?;
                    env.delete_local_ref(value)?;
                }
            }
            let jids = JObject::from(jids);
            let jparents = JObject::from(jparents);
            let jroles = JObject::from(jroles);
            let jflags = JObject::from(jflags);
            let names = JObject::from(names);
            let values = JObject::from(values);
            let jbounds = JObject::from(jbounds);
            let jranges = JObject::from(jranges);
            env.call_method(
                activity,
                "setRustUiAccessibilitySnapshot",
                "(JJZJ[J[J[I[I[Ljava/lang/String;[Ljava/lang/String;[F[FF)V",
                &[
                    JValue::Long(token),
                    JValue::Long(semantics.root as jlong),
                    JValue::Bool(u8::from(semantics.focus.is_some())),
                    JValue::Long(semantics.focus.unwrap_or_default() as jlong),
                    JValue::Object(&jids),
                    JValue::Object(&jparents),
                    JValue::Object(&jroles),
                    JValue::Object(&jflags),
                    JValue::Object(&names),
                    JValue::Object(&values),
                    JValue::Object(&jbounds),
                    JValue::Object(&jranges),
                    JValue::Float(scale as f32),
                ],
            )?;
            Ok(())
        })?;
        self.last = Some((semantics, scale));
        Ok(())
    }

    pub fn clear(&mut self) -> Result<(), String> {
        if self.last.is_none() {
            return Ok(());
        }
        with_activity(&self.app, |env, activity| {
            env.call_method(
                activity,
                "clearRustUiAccessibility",
                "(J)V",
                &[JValue::Long(self.token as jlong)],
            )?;
            Ok(())
        })?;
        self.last = None;
        Ok(())
    }

    pub fn accepts(&self, id: u64, action: &SemanticAction) -> bool {
        if !self.active {
            return false;
        }
        let Some(node) = self
            .last
            .as_ref()
            .and_then(|(tree, _)| tree.nodes.iter().find(|node| node.id == id))
        else {
            return false;
        };
        if node.disabled || node.input_excluded {
            return false;
        }
        match action {
            SemanticAction::Focus => matches!(
                node.role,
                SemanticRole::Button
                    | SemanticRole::Link
                    | SemanticRole::Tab
                    | SemanticRole::Switch
                    | SemanticRole::CheckBox
                    | SemanticRole::Radio
                    | SemanticRole::TextInput
                    | SemanticRole::Slider
            ),
            SemanticAction::Click => matches!(
                node.role,
                SemanticRole::Button
                    | SemanticRole::Link
                    | SemanticRole::Tab
                    | SemanticRole::Switch
                    | SemanticRole::CheckBox
                    | SemanticRole::Radio
            ),
            SemanticAction::SetText(_) => node.role == SemanticRole::TextInput,
            SemanticAction::Expand | SemanticAction::Collapse => false,
            SemanticAction::Increment | SemanticAction::Decrement
                if node.role == SemanticRole::ScrollView =>
            {
                node.range.is_some_and(|range| match action {
                    SemanticAction::Increment => range.value < range.max,
                    _ => range.value > range.min,
                })
            }
            SemanticAction::SetNumber(_)
            | SemanticAction::Increment
            | SemanticAction::Decrement => {
                node.role == SemanticRole::Slider && node.range.is_some()
            }
        }
    }
}

impl Drop for AndroidAccessibilityBridge {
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
                "detachRustUiAccessibility",
                "(J)V",
                &[JValue::Long(self.token as jlong)],
            )?;
            Ok(())
        }) {
            android_log(&format!("Android accessibility shutdown: {error}"));
        }
    }
}

fn send(token: u64, event: AndroidAccessibilityMessage) {
    let proxy = ENDPOINTS
        .get()
        .and_then(|endpoints| endpoints.lock().ok())
        .and_then(|endpoints| endpoints.get(&token).cloned());
    if let Some(proxy) = proxy {
        let _ = proxy.send_event(Wake::AndroidAccessibility(event));
    }
}

extern "system" fn native_action(
    mut env: JNIEnv<'_>,
    _this: JObject<'_>,
    token: jlong,
    node: jlong,
    kind: jint,
    text: JString<'_>,
    number: jdouble,
) {
    let action = match kind {
        1 => Ok(SemanticAction::Focus),
        2 => Ok(SemanticAction::Click),
        3 => env
            .get_string(&text)
            .map(String::from)
            .map(SemanticAction::SetText)
            .map_err(|_| "Android accessibility text conversion failed".to_owned()),
        4 => Ok(SemanticAction::SetNumber(number)),
        5 => Ok(SemanticAction::Increment),
        6 => Ok(SemanticAction::Decrement),
        _ => Err("Android accessibility action is unsupported".to_owned()),
    };
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    match action {
        Ok(action) => send(
            token as u64,
            AndroidAccessibilityMessage::Action {
                node: node as u64,
                action,
            },
        ),
        Err(error) => send(token as u64, AndroidAccessibilityMessage::Error(error)),
    }
}

extern "system" fn native_ready(
    _env: JNIEnv<'_>,
    _this: JObject<'_>,
    token: jlong,
    ready: jboolean,
) {
    let token = token as u64;
    let registered = ENDPOINTS
        .get()
        .and_then(|endpoints| endpoints.lock().ok())
        .is_some_and(|endpoints| endpoints.contains_key(&token));
    if !registered {
        return;
    }
    let ready = ready != 0;
    if ready {
        READY_TOKEN.store(token, Ordering::Release);
    } else {
        let _ = READY_TOKEN.compare_exchange(token, 0, Ordering::AcqRel, Ordering::Acquire);
    }
    send(token, AndroidAccessibilityMessage::Ready(ready));
}
