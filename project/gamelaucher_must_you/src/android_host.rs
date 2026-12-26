//! Android NativeActivity platform bridge for app storage and public system
//! intents. The Rust UI owns all state and policy. Java only exposes thin
//! standard Android API calls on the current Activity.

use std::{
    mem::ManuallyDrop,
    path::PathBuf,
    sync::{Mutex, OnceLock},
};

use crate::engine_status::AndroidPackageProbe;
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JObject, JString, JValue},
    sys::{jint, jobject},
};

struct ActivityState {
    vm: usize,
    activity: GlobalRef,
}

static ACTIVITY: OnceLock<Mutex<Option<ActivityState>>> = OnceLock::new();

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AndroidLaunchResult {
    pub started: bool,
    pub package_id: Option<String>,
    pub can_open_target: bool,
    pub message: String,
}

fn activity_slot() -> &'static Mutex<Option<ActivityState>> {
    ACTIVITY.get_or_init(|| Mutex::new(None))
}

pub fn install(app: &rustui::platform::AndroidApp) -> Result<(), String> {
    let vm_ptr = app.vm_as_ptr() as usize;
    let vm = unsafe { JavaVM::from_raw(vm_ptr as *mut _) }.map_err(|error| error.to_string())?;
    let mut env = vm
        .attach_current_thread()
        .map_err(|error| error.to_string())?;
    let borrowed =
        ManuallyDrop::new(unsafe { JObject::from_raw(app.activity_as_ptr() as jobject) });
    let activity = env
        .new_global_ref(&*borrowed)
        .map_err(|error| error.to_string())?;
    let mut slot = activity_slot()
        .lock()
        .map_err(|_| "Android activity lock failed".to_owned())?;
    *slot = Some(ActivityState {
        vm: vm_ptr,
        activity,
    });
    Ok(())
}

fn with_activity<T>(
    operation: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>) -> jni::errors::Result<T>,
) -> Result<T, String> {
    let slot = activity_slot()
        .lock()
        .map_err(|_| "Android activity lock failed".to_owned())?;
    let state = slot
        .as_ref()
        .ok_or_else(|| "Android Activity host is not installed".to_owned())?;
    let vm = unsafe { JavaVM::from_raw(state.vm as *mut _) }.map_err(|error| error.to_string())?;
    let mut env = vm
        .attach_current_thread()
        .map_err(|error| error.to_string())?;
    let result = env.with_local_frame(24, |env| operation(env, &state.activity));
    if result.is_err() && env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    result.map_err(|error| error.to_string())
}

pub fn files_dir() -> Result<PathBuf, String> {
    let value = with_activity(|env, activity| {
        let result = env
            .call_method(activity, "rustUiFilesDir", "()Ljava/lang/String;", &[])?
            .l()?;
        let text = JString::from(result);
        let value = env.get_string(&text)?;
        Ok(String::from(value))
    })?;
    Ok(PathBuf::from(value))
}

pub fn external_files_dir() -> Result<Option<PathBuf>, String> {
    with_activity(|env, activity| {
        let result = env
            .call_method(
                activity,
                "rustUiExternalFilesDir",
                "()Ljava/lang/String;",
                &[],
            )?
            .l()?;
        if result.is_null() {
            return Ok(None);
        }
        let text = JString::from(result);
        let value = env.get_string(&text)?;
        Ok(Some(PathBuf::from(String::from(value))))
    })
}

pub fn has_all_files_access() -> Result<bool, String> {
    with_activity(|env, activity| {
        Ok(env
            .call_method(activity, "rustUiHasAllFilesAccess", "()Z", &[])?
            .z()?)
    })
}

/// Opens Android's per-app all-files access page. `Ok(true)` means access was
/// already granted, `Ok(false)` means the settings page was opened.
pub fn open_all_files_access_settings() -> Result<bool, String> {
    let value = with_activity(|env, activity| {
        let result = env
            .call_method(
                activity,
                "rustUiOpenAllFilesAccessSettings",
                "()Ljava/lang/String;",
                &[],
            )?
            .l()?;
        let text = JString::from(result);
        let value = env.get_string(&text)?;
        Ok(String::from(value))
    })?;
    match value.as_str() {
        "granted" => Ok(true),
        "opened" => Ok(false),
        other => Err(other
            .strip_prefix("error:")
            .unwrap_or("无法打开所有文件访问设置。")
            .to_owned()),
    }
}

pub fn start_restore_picker(directory: bool) -> Result<(), String> {
    with_activity(|env, activity| {
        env.call_method(
            activity,
            "rustUiStartRestorePicker",
            "(Z)V",
            &[JValue::Bool(u8::from(directory))],
        )?;
        Ok(())
    })
}

pub fn poll_restore_picker() -> Result<Option<Option<PathBuf>>, String> {
    let json = with_activity(|env, activity| {
        let result = env
            .call_method(
                activity,
                "rustUiTakeContainerRestoreResult",
                "()Ljava/lang/String;",
                &[],
            )?
            .l()?;
        let text = JString::from(result);
        let value = env.get_string(&text)?;
        Ok(String::from(value))
    })?;
    if json.is_empty() || json == "pending" {
        return Ok(None);
    }
    let value: serde_json::Value =
        serde_json::from_str(&json).map_err(|error| format!("无效的文件选择结果：{error}"))?;
    if let Some(error) = value.get("error").and_then(|item| item.as_str()) {
        return Err(error.to_owned());
    }
    if value
        .get("cancelled")
        .and_then(|item| item.as_bool())
        .unwrap_or(false)
    {
        return Ok(Some(None));
    }
    let path = value
        .get("path")
        .and_then(|item| item.as_str())
        .filter(|item| !item.is_empty())
        .ok_or_else(|| "文件选择没有返回可用路径".to_owned())?;
    Ok(Some(Some(PathBuf::from(path))))
}

pub fn discard_restore_source(path: &str) -> Result<(), String> {
    with_activity(|env, activity| {
        let value = env.new_string(path)?;
        env.call_method(
            activity,
            "rustUiDiscardContainerRestoreSource",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&value)],
        )?;
        Ok(())
    })
}

pub fn read_asset(path: &str, max_bytes: usize) -> Result<Option<Vec<u8>>, String> {
    with_activity(|env, activity| {
        let value = env.new_string(path)?;
        let limit = jint::try_from(max_bytes).unwrap_or(jint::MAX);
        let result = env
            .call_method(
                activity,
                "rustUiReadAsset",
                "(Ljava/lang/String;I)[B",
                &[JValue::Object(&value), JValue::Int(limit)],
            )?
            .l()?;
        if result.is_null() {
            return Ok(None);
        }
        let array = jni::objects::JByteArray::from(result);
        Ok(Some(env.convert_byte_array(&array)?))
    })
}

pub fn probe_package(package_id: &str) -> Result<AndroidPackageProbe, String> {
    let json = with_activity(|env, activity| {
        let id = env.new_string(package_id)?;
        let result = env
            .call_method(
                activity,
                "rustUiProbePackage",
                "(Ljava/lang/String;)Ljava/lang/String;",
                &[JValue::Object(&id)],
            )?
            .l()?;
        let text = JString::from(result);
        let value = env.get_string(&text)?;
        Ok(String::from(value))
    })?;
    let value: serde_json::Value =
        serde_json::from_str(&json).map_err(|error| format!("无效的包探测结果：{error}"))?;
    Ok(AndroidPackageProbe {
        package_id: value
            .get("packageId")
            .and_then(|item| item.as_str())
            .unwrap_or(package_id)
            .to_owned(),
        installed: value
            .get("installed")
            .and_then(|item| item.as_bool())
            .unwrap_or(false),
        launchable: value
            .get("launchable")
            .and_then(|item| item.as_bool())
            .unwrap_or(false),
        version_name: value
            .get("versionName")
            .and_then(|item| item.as_str())
            .map(str::to_owned),
        version_code: value.get("versionCode").and_then(|item| item.as_i64()),
    })
}

pub fn launch_application(
    package_ids: &[String],
    launcher_id: &str,
    target_path: &str,
    allow_target_path: bool,
) -> Result<AndroidLaunchResult, String> {
    let json = with_activity(|env, activity| {
        let array = env.new_object_array(
            i32::try_from(package_ids.len()).unwrap_or(i32::MAX),
            "java/lang/String",
            JObject::null(),
        )?;
        for (index, package_id) in package_ids.iter().enumerate() {
            let item = env.new_string(package_id)?;
            env.set_object_array_element(&array, index as jint, &item)?;
        }
        let array = JObject::from(array);
        let launcher = env.new_string(launcher_id)?;
        let target = env.new_string(target_path)?;
        let result = env
            .call_method(
                activity,
                "rustUiLaunchApplication",
                "([Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)Ljava/lang/String;",
                &[
                    JValue::Object(&array),
                    JValue::Object(&launcher),
                    JValue::Object(&target),
                    JValue::Bool(u8::from(allow_target_path)),
                ],
            )?
            .l()?;
        let text = JString::from(result);
        let value = env.get_string(&text)?;
        Ok(String::from(value))
    })?;
    let value: serde_json::Value =
        serde_json::from_str(&json).map_err(|error| format!("无效的应用启动结果：{error}"))?;
    Ok(AndroidLaunchResult {
        started: value
            .get("started")
            .and_then(|item| item.as_bool())
            .unwrap_or(false),
        package_id: value
            .get("packageId")
            .and_then(|item| item.as_str())
            .map(str::to_owned),
        can_open_target: value
            .get("canOpenTarget")
            .and_then(|item| item.as_bool())
            .unwrap_or(false),
        message: value
            .get("message")
            .and_then(|item| item.as_str())
            .unwrap_or("外置应用启动失败。")
            .to_owned(),
    })
}

pub fn open_external_url(url: &str) -> Result<(), String> {
    let opened = with_activity(|env, activity| {
        let value = env.new_string(url)?;
        Ok(env
            .call_method(
                activity,
                "rustUiOpenExternalUrl",
                "(Ljava/lang/String;)Z",
                &[JValue::Object(&value)],
            )?
            .z()?)
    })?;
    if opened {
        Ok(())
    } else {
        Err("Android 无法打开该外部链接。".into())
    }
}

pub fn set_clipboard_text(text: &str) -> Result<(), String> {
    with_activity(|env, activity| {
        let value = env.new_string(text)?;
        env.call_method(
            activity,
            "rustUiSetClipboardText",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&value)],
        )?;
        Ok(())
    })
}

pub fn get_clipboard_text() -> Result<String, String> {
    with_activity(|env, activity| {
        let result = env
            .call_method(
                activity,
                "rustUiGetClipboardText",
                "()Ljava/lang/String;",
                &[],
            )?
            .l()?;
        let text = JString::from(result);
        let value = env.get_string(&text)?;
        Ok(String::from(value))
    })
}
