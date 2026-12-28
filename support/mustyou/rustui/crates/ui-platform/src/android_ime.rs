//! Android NativeActivity InputConnection bridge.
//!
//! Android's InputConnection API owns UTF-16 offsets; the Rust editor owns
//! UTF-8 byte offsets. The Java proxy runs on the Android UI thread and sends
//! ordered, field-scoped events to the winit event loop.

use std::{
    collections::HashMap,
    ffi::c_void,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

use jni::{
    JNIEnv, JavaVM, NativeMethod,
    objects::{JObject, JString, JValue},
    sys::{jboolean, jint, jlong},
};
use winit::event_loop::EventLoopProxy;

use crate::{AndroidApp, ImeEvent, ImeTextState, host::Wake};

static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);
static READY_TOKEN: AtomicU64 = AtomicU64::new(0);
static ENDPOINTS: OnceLock<Mutex<HashMap<u64, EventLoopProxy<Wake>>>> = OnceLock::new();

#[derive(Debug)]
pub(crate) enum AndroidImeOutput {
    Ready(bool),
    Ime(ImeEvent),
    Insets {
        visible: Option<bool>,
        visible_bottom_px: i32,
    },
    SystemInsets {
        left_px: i32,
        top_px: i32,
        right_px: i32,
        bottom_px: i32,
    },
    Key {
        code: i32,
        action: i32,
        meta: i32,
    },
    Error(String),
}

#[derive(Debug)]
pub(crate) struct AndroidImeMessage {
    pub field: Option<u64>,
    pub epoch: u64,
    pub sequence: u64,
    pub output: AndroidImeOutput,
}

pub(crate) fn available() -> bool {
    READY_TOKEN.load(Ordering::Acquire) != 0
}

pub(crate) struct AndroidImeBridge {
    app: AndroidApp,
    token: u64,
    enabled: bool,
    field: Option<u64>,
    epoch: u64,
    sequence: u64,
    state: Option<ImeTextState>,
    sent_sequence: Option<u64>,
}

impl AndroidImeBridge {
    pub fn install(app: AndroidApp, proxy: EventLoopProxy<Wake>) -> Result<Self, String> {
        let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
        let endpoints = ENDPOINTS.get_or_init(|| Mutex::new(HashMap::new()));
        endpoints
            .lock()
            .map_err(|_| "Android IME endpoint lock failed".to_owned())?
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
                        name: "nativeImeEdit".into(),
                        sig: "(JJJJILjava/lang/String;Ljava/lang/String;Ljava/lang/String;IIII)V"
                            .into(),
                        fn_ptr: native_edit as *mut c_void,
                    },
                    NativeMethod {
                        name: "nativeImePreedit".into(),
                        sig: "(JJJJLjava/lang/String;II)V".into(),
                        fn_ptr: native_preedit as *mut c_void,
                    },
                    NativeMethod {
                        name: "nativeImeKey".into(),
                        sig: "(JJJIII)V".into(),
                        fn_ptr: native_key as *mut c_void,
                    },
                    NativeMethod {
                        name: "nativeImeReady".into(),
                        sig: "(JZ)V".into(),
                        fn_ptr: native_ready as *mut c_void,
                    },
                    NativeMethod {
                        name: "nativeImeInsets".into(),
                        sig: "(JII)V".into(),
                        fn_ptr: native_insets as *mut c_void,
                    },
                    NativeMethod {
                        name: "nativeSystemInsets".into(),
                        sig: "(JIIII)V".into(),
                        fn_ptr: native_system_insets as *mut c_void,
                    },
                ],
            )?;
            env.call_method(
                activity,
                "attachRustUiIme",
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
            enabled: false,
            field: None,
            epoch: 0,
            sequence: 0,
            state: None,
            sent_sequence: None,
        })
    }

    pub fn set_enabled(&mut self, enabled: bool) -> Result<(), String> {
        if !enabled {
            self.field = None;
            self.epoch = self.epoch.wrapping_add(1);
            self.sequence = 0;
            self.state = None;
            self.sent_sequence = None;
        }
        with_activity(&self.app, |env, activity| {
            env.call_method(
                activity,
                "setRustUiImeEnabled",
                "(Z)V",
                &[JValue::Bool(u8::from(enabled))],
            )?;
            Ok(())
        })?;
        self.enabled = enabled;
        Ok(())
    }

    pub fn show(&self) -> Result<(), String> {
        if !self.enabled || self.field.is_none() {
            return Err("no focused Android IME editor".into());
        }
        with_activity(&self.app, |env, activity| {
            env.call_method(activity, "showRustUiIme", "()V", &[])?;
            Ok(())
        })
    }

    pub fn sync(&mut self, state: Option<ImeTextState>) -> Result<(), String> {
        self.sync_inner(state, false)
    }

    fn sync_inner(&mut self, state: Option<ImeTextState>, force: bool) -> Result<(), String> {
        let Some(state) = state else {
            if self.field.is_none() && !force {
                return Ok(());
            }
            self.state = None;
            self.field = None;
            self.epoch = self.epoch.wrapping_add(1);
            self.sequence = 0;
            self.sent_sequence = None;
            return with_activity(&self.app, |env, activity| {
                env.call_method(activity, "clearRustUiImeState", "()V", &[])?;
                Ok(())
            });
        };
        let anchor = utf8_to_utf16(&state.text, state.anchor)?;
        let caret = utf8_to_utf16(&state.text, state.caret)?;
        if !force
            && self.state.as_ref() == Some(&state)
            && self.sent_sequence == Some(self.sequence)
        {
            return Ok(());
        }
        if self.field != Some(state.field) {
            self.field = Some(state.field);
            self.epoch = self.epoch.wrapping_add(1);
            self.sequence = 0;
        }
        let field = state.field as jlong;
        let sequence = self.sequence as jlong;
        let epoch = self.epoch as jlong;
        with_activity(&self.app, |env, activity| {
            let text = env.new_string(&state.text)?;
            let text = JObject::from(text);
            env.call_method(
                activity,
                "setRustUiImeState",
                "(JLjava/lang/String;IIJJZ)V",
                &[
                    JValue::Long(field),
                    JValue::Object(&text),
                    JValue::Int(anchor),
                    JValue::Int(caret),
                    JValue::Long(sequence),
                    JValue::Long(epoch),
                    JValue::Bool(state.obscured.into()),
                ],
            )?;
            Ok(())
        })?;
        self.sent_sequence = Some(self.sequence);
        self.state = Some(state);
        Ok(())
    }

    pub fn resync(&mut self) -> Result<(), String> {
        self.sync_inner(self.state.clone(), true)
    }

    pub fn accept(&mut self, message: &AndroidImeMessage) -> bool {
        if let Some(field) = message.field {
            if self.field != Some(field) || self.epoch != message.epoch {
                return false;
            }
            self.sequence = self.sequence.max(message.sequence);
        }
        true
    }
}

impl Drop for AndroidImeBridge {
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
                "detachRustUiIme",
                "(J)V",
                &[JValue::Long(self.token as jlong)],
            )?;
            Ok(())
        }) {
            android_log(&format!("Android IME shutdown: {error}"));
        }
    }
}

pub(crate) fn with_activity<T>(
    app: &AndroidApp,
    operation: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>) -> jni::errors::Result<T>,
) -> Result<T, String> {
    // android-activity owns the Activity JNI reference; create our own local
    // reference and never delete or retain the borrowed one.
    let vm =
        unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }.map_err(|error| error.to_string())?;
    let mut env = vm
        .attach_current_thread()
        .map_err(|error| error.to_string())?;
    let result: jni::errors::Result<T> = env.with_local_frame(24, |env| {
        let raw_env = env.get_raw();
        let new_local = unsafe { (**raw_env).NewLocalRef }
            .ok_or(jni::errors::Error::JNIEnvMethodNotFound("NewLocalRef"))?;
        let raw = unsafe { new_local(raw_env, app.activity_as_ptr().cast()) };
        if raw.is_null() {
            return Err(jni::errors::Error::NullPtr("Activity"));
        }
        let activity = unsafe { JObject::from_raw(raw) };
        operation(env, &activity)
    });
    if result.is_err() && env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    result.map_err(|error| error.to_string())
}

fn utf8_to_utf16(text: &str, position: usize) -> Result<i32, String> {
    if position > text.len() || !text.is_char_boundary(position) {
        return Err("Android IME received an invalid UTF-8 selection boundary".into());
    }
    i32::try_from(text[..position].encode_utf16().count())
        .map_err(|_| "Android IME text is too long".into())
}

fn utf16_to_utf8(text: &str, position: i32) -> Result<usize, String> {
    let position =
        usize::try_from(position).map_err(|_| "Android IME returned a negative offset")?;
    let mut units = 0;
    for (offset, character) in text.char_indices() {
        if units == position {
            return Ok(offset);
        }
        units += character.len_utf16();
        if units > position {
            return Err("Android IME split a UTF-16 surrogate pair".into());
        }
    }
    if units == position {
        Ok(text.len())
    } else {
        Err("Android IME offset exceeds text".into())
    }
}

fn send(token: u64, message: AndroidImeMessage) {
    let proxy = ENDPOINTS
        .get()
        .and_then(|endpoints| endpoints.lock().ok())
        .and_then(|endpoints| endpoints.get(&token).cloned());
    if let Some(proxy) = proxy {
        let _ = proxy.send_event(Wake::AndroidIme(message));
    }
}

fn string(env: &mut JNIEnv<'_>, value: &JString<'_>) -> Result<String, String> {
    env.get_string(value)
        .map(String::from)
        .map_err(|_| "Android IME string conversion failed".into())
}

fn emit_error(token: u64, field: u64, epoch: u64, sequence: u64, error: String) {
    send(
        token,
        AndroidImeMessage {
            field: Some(field),
            epoch,
            sequence,
            output: AndroidImeOutput::Error(error),
        },
    );
}

extern "system" fn native_edit(
    mut env: JNIEnv<'_>,
    _this: JObject<'_>,
    token: jlong,
    field: jlong,
    epoch: jlong,
    sequence: jlong,
    kind: jint,
    before: JString<'_>,
    after: JString<'_>,
    replacement: JString<'_>,
    start: jint,
    end: jint,
    anchor: jint,
    caret: jint,
) {
    let (token, field, epoch, sequence) =
        (token as u64, field as u64, epoch as u64, sequence as u64);
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<ImeEvent, String> {
        let before = string(&mut env, &before)?;
        let after = string(&mut env, &after)?;
        let anchor = utf16_to_utf8(&after, anchor)?;
        let caret = utf16_to_utf8(&after, caret)?;
        match kind {
            1 => {
                let start = utf16_to_utf8(&before, start)?;
                let end = utf16_to_utf8(&before, end)?;
                if start > end {
                    return Err("Android IME returned an inverted replacement range".into());
                }
                let text = string(&mut env, &replacement)?;
                if format!("{}{}{}", &before[..start], text, &before[end..]) != after {
                    return Err("Android IME replacement did not match its text state".into());
                }
                Ok(ImeEvent::Replace {
                    start,
                    end,
                    text,
                    anchor,
                    caret,
                })
            }
            2 if before == after => Ok(ImeEvent::SetSelection { anchor, caret }),
            _ => Err("Android IME returned an invalid edit".into()),
        }
    }));
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    match result {
        Ok(Ok(event)) => send(
            token,
            AndroidImeMessage {
                field: Some(field),
                epoch,
                sequence,
                output: AndroidImeOutput::Ime(event),
            },
        ),
        Ok(Err(error)) => emit_error(token, field, epoch, sequence, error),
        Err(_) => emit_error(
            token,
            field,
            epoch,
            sequence,
            "Android IME callback failed".into(),
        ),
    }
}

extern "system" fn native_preedit(
    mut env: JNIEnv<'_>,
    _this: JObject<'_>,
    token: jlong,
    field: jlong,
    epoch: jlong,
    sequence: jlong,
    text: JString<'_>,
    anchor: jint,
    caret: jint,
) {
    let (token, field, epoch, sequence) =
        (token as u64, field as u64, epoch as u64, sequence as u64);
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<ImeEvent, String> {
        let text = string(&mut env, &text)?;
        let selection = if anchor < 0 || caret < 0 {
            None
        } else {
            let anchor = utf16_to_utf8(&text, anchor)?;
            let caret = utf16_to_utf8(&text, caret)?;
            Some((anchor.min(caret), anchor.max(caret)))
        };
        Ok(ImeEvent::Preedit { text, selection })
    }));
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    match result {
        Ok(Ok(event)) => send(
            token,
            AndroidImeMessage {
                field: Some(field),
                epoch,
                sequence,
                output: AndroidImeOutput::Ime(event),
            },
        ),
        Ok(Err(error)) => emit_error(token, field, epoch, sequence, error),
        Err(_) => emit_error(
            token,
            field,
            epoch,
            sequence,
            "Android IME preedit callback failed".into(),
        ),
    }
}

extern "system" fn native_key(
    _env: JNIEnv<'_>,
    _this: JObject<'_>,
    token: jlong,
    field: jlong,
    epoch: jlong,
    code: jint,
    action: jint,
    meta: jint,
) {
    send(
        token as u64,
        AndroidImeMessage {
            field: Some(field as u64),
            epoch: epoch as u64,
            sequence: 0,
            output: AndroidImeOutput::Key { code, action, meta },
        },
    );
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
    send(
        token,
        AndroidImeMessage {
            field: None,
            epoch: 0,
            sequence: 0,
            output: AndroidImeOutput::Ready(ready),
        },
    );
}

extern "system" fn native_insets(
    _env: JNIEnv<'_>,
    _this: JObject<'_>,
    token: jlong,
    visible: jint,
    visible_bottom_px: jint,
) {
    let visible = match visible {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    };
    send(
        token as u64,
        AndroidImeMessage {
            field: None,
            epoch: 0,
            sequence: 0,
            output: AndroidImeOutput::Insets {
                visible,
                visible_bottom_px,
            },
        },
    );
}

extern "system" fn native_system_insets(
    _env: JNIEnv<'_>,
    _this: JObject<'_>,
    token: jlong,
    left_px: jint,
    top_px: jint,
    right_px: jint,
    bottom_px: jint,
) {
    send(
        token as u64,
        AndroidImeMessage {
            field: None,
            epoch: 0,
            sequence: 0,
            output: AndroidImeOutput::SystemInsets {
                left_px,
                top_px,
                right_px,
                bottom_px,
            },
        },
    );
}

pub(crate) fn android_log(message: &str) {
    if let Ok(message) = std::ffi::CString::new(message) {
        unsafe {
            winit::platform::android::activity::ndk_sys::__android_log_write(
                winit::platform::android::activity::ndk_sys::android_LogPriority::ANDROID_LOG_ERROR
                    .0 as i32,
                c"RustUI".as_ptr(),
                message.as_ptr(),
            );
        }
    }
}
