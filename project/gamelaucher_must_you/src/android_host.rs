//! Android NativeActivity platform bridge for app storage and public system
//! intents. The Rust UI owns all state and policy. Java only exposes thin
//! standard Android API calls on the current Activity.

use std::{
    mem::ManuallyDrop,
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
    sync::{Mutex, OnceLock},
};

use crate::engine_status::AndroidPackageProbe;
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JByteArray, JClass, JIntArray, JObject, JString, JValue},
    sys::{jint, jobject},
};

struct ActivityState {
    vm: usize,
    activity: GlobalRef,
}

static ACTIVITY: OnceLock<Mutex<Option<ActivityState>>> = OnceLock::new();
type AndroidPalette = [[u32; 13]; 5];
static WALLPAPER: Mutex<Option<AndroidPalette>> = Mutex::new(None);
static UI_MODE: AtomicU32 = AtomicU32::new(0);
static SYSTEM_API: AtomicU32 = AtomicU32::new(0);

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
    drop(slot);
    refresh_appearance();
    Ok(())
}

// Cache the system resources at Activity boundaries. Theme generation and
// layout can run several times in a frame and must not attach a JVM thread.
pub fn refresh_appearance() {
    let result = with_activity(|env, activity| {
        let resources = env
            .call_method(
                activity,
                "getResources",
                "()Landroid/content/res/Resources;",
                &[],
            )?
            .l()?;
        let config = env
            .call_method(
                resources,
                "getConfiguration",
                "()Landroid/content/res/Configuration;",
                &[],
            )?
            .l()?;
        let mode = env.get_field(config, "uiMode", "I")?.i()?;
        let sdk = env
            .get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?
            .i()?;
        UI_MODE.store(mode as u32, Ordering::Relaxed);
        SYSTEM_API.store(sdk as u32, Ordering::Relaxed);
        if sdk >= 31 {
            let class = activity_class(env, activity, "org.gamelauncher.mustyou.DirectApkBridge")?;
            let colors = env.call_static_method(
                class,
                "wallpaperPalette",
                "(Landroid/app/Activity;)[I",
                &[JValue::Object(activity)],
            )?
            .l()?;
            let mut raw = [0; 65];
            env.get_int_array_region(JIntArray::from(colors), 0, &mut raw)?;
            Ok(Some(std::array::from_fn(|i| {
                std::array::from_fn(|j| raw[i * 13 + j] as u32)
            })))
        } else {
            Ok(None)
        }
    });
    match result {
        Ok(colors) => *WALLPAPER.lock().expect("wallpaper palette") = colors,
        Err(error) => eprintln!("Android appearance unavailable: {error}"),
    }
}

pub fn legacy_status_bar() -> bool {
    matches!(SYSTEM_API.load(Ordering::Relaxed), 1..=34)
}

pub fn wallpaper_accent() -> Option<[u8; 3]> {
    wallpaper_accent_for(prefers_dark())
}

pub fn wallpaper_palette() -> Option<AndroidPalette> {
    *WALLPAPER.lock().expect("wallpaper palette")
}

pub fn wallpaper_accent_for(dark: bool) -> Option<[u8; 3]> {
    let argb = wallpaper_palette()?[0][if dark { 8 } else { 4 }];
    let [a, r, g, b] = argb.to_be_bytes();
    (a != 0).then_some([r, g, b])
}

pub fn prefers_dark() -> bool {
    UI_MODE.load(Ordering::Relaxed) & 0x30 == 0x20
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
    let activity = state.activity.clone();
    drop(slot);
    let mut env = vm
        .attach_current_thread()
        .map_err(|error| error.to_string())?;
    let result = env.with_local_frame(24, |env| operation(env, &activity));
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

pub fn native_library_dir() -> Result<PathBuf, String> {
    let value = with_activity(|env, activity| {
        let result = env
            .call_method(
                activity,
                "rustUiNativeLibraryDir",
                "()Ljava/lang/String;",
                &[],
            )?
            .l()?;
        let text = JString::from(result);
        let value = env.get_string(&text)?;
        Ok(String::from(value))
    })?;
    if value.is_empty() {
        return Err("Android 原生库目录不可用。".into());
    }
    Ok(PathBuf::from(value))
}

const KRKR_ACTIVITY: &str = "org.gamelauncher.mustyou.KrkrSessionActivity";

pub fn start_krkr_game(game: &crate::state::GameEntry, landscape: bool) -> Result<(), String> {
    let entry = serde_json::to_string(game).map_err(|error| error.to_string())?;
    with_activity(|env, activity| {
        let class = activity_class(env, activity, KRKR_ACTIVITY)?;
        let entry = env.new_string(entry)?;
        env.call_static_method(
            class,
            "launch",
            "(Landroid/app/Activity;Ljava/lang/String;Z)V",
            &[
                JValue::Object(activity),
                JValue::Object(&entry),
                JValue::Bool(landscape.into()),
            ],
        )?;
        Ok(())
    })
}

pub fn krkr_session() -> Result<Option<crate::state::GameEntry>, String> {
    let entry = with_activity(|env, activity| {
        let class = activity_class(env, activity, KRKR_ACTIVITY)?;
        let value = env
            .call_static_method(
                class,
                "session",
                "(Landroid/app/Activity;)Ljava/lang/String;",
                &[JValue::Object(activity)],
            )?
            .l()?;
        if value.is_null() {
            return Ok(None);
        }
        let text = JString::from(value);
        let game = env.get_string(&text)?;
        Ok(Some(String::from(game)))
    })?;
    entry
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(|error| error.to_string())
}

pub fn control_haptic() -> Result<(), String> {
    with_activity(|env, activity| {
        env.call_method(activity, "controlHaptic", "()V", &[])?;
        Ok(())
    })
}

/// Loads the bundled KRKR engine_api library into the app classloader and
/// binds its Android Application Context before Rust calls the C ABI.
pub fn prepare_krkr_engine() -> Result<(), String> {
    with_activity(|env, activity| {
        env.call_method(activity, "rustUiPrepareKrkrEngine", "()V", &[])?;
        Ok(())
    })
}

/// Supplies the KRKR Vulkan backend with an Android `ImageReader` WindowSurface.
/// GLES uses the engine's direct RGBA readback instead.
pub fn prepare_krkr_surface(width: u32, height: u32) -> Result<(), String> {
    let message = with_activity(|env, activity| {
        let result = env
            .call_method(
                activity,
                "rustUiPrepareKrkrSurface",
                "(II)Ljava/lang/String;",
                &[
                    JValue::Int(jint::try_from(width).unwrap_or(jint::MAX)),
                    JValue::Int(jint::try_from(height).unwrap_or(jint::MAX)),
                ],
            )?
            .l()?;
        let text = JString::from(result);
        let value = env.get_string(&text)?;
        Ok(String::from(value))
    })?;
    if message.is_empty() {
        Ok(())
    } else {
        Err(message)
    }
}

pub fn release_krkr_surface() -> Result<(), String> {
    with_activity(|env, activity| {
        env.call_method(activity, "rustUiReleaseKrkrSurface", "()V", &[])?;
        Ok(())
    })
}

/// Copies the newest RGBA frame from the engine's `ImageReader` into
/// `destination`. `Ok(false)` means no new frame has been queued yet.
pub fn read_krkr_frame(destination: &mut [u8]) -> Result<bool, String> {
    let code = with_activity(|env, activity| {
        let buffer =
            unsafe { env.new_direct_byte_buffer(destination.as_mut_ptr(), destination.len())? };
        let buffer_object: JObject = buffer.into();
        env.call_method(
            activity,
            "rustUiReadKrkrFrame",
            "(Ljava/nio/ByteBuffer;)I",
            &[JValue::Object(&buffer_object)],
        )?
        .i()
    })?;
    match code {
        0 => Ok(false),
        1 => Ok(true),
        other => Err(format!(
            "Android KRKR ImageReader frame read failed (code={other})"
        )),
    }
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

/// Native worker threads must load app classes through the activity loader.
fn activity_class<'a>(
    env: &mut JNIEnv<'a>,
    activity: &JObject<'_>,
    name: &str,
) -> jni::errors::Result<JClass<'a>> {
    let loader = env
        .call_method(activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?
        .l()?;
    let name = env.new_string(name)?;
    let class = env
        .call_method(
            loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&name)],
        )?
        .l()?;
    Ok(JClass::from(class))
}

const TRANSLATION_BRIDGE: &str = "org.gamelauncher.mustyou.TranslationBridge";

pub fn workbench_credential(data: &[u8], encrypt: bool) -> Result<Vec<u8>, String> {
    profile_credential("ai-workbench", data, encrypt, "workbenchCredential")
}

pub fn translation_credential(
    profile: &str,
    data: &[u8],
    encrypt: bool,
) -> Result<Vec<u8>, String> {
    profile_credential(profile, data, encrypt, "credential")
}

fn profile_credential(
    profile: &str,
    data: &[u8],
    encrypt: bool,
    operation: &str,
) -> Result<Vec<u8>, String> {
    with_activity(|env, activity| {
        let class = activity_class(env, activity, TRANSLATION_BRIDGE)?;
        let id = env.new_string(profile)?;
        let input = env.byte_array_from_slice(data)?;
        let bytes = env
            .call_static_method(
                class,
                operation,
                "(Ljava/lang/String;[BZ)[B",
                &[
                    JValue::Object(&id),
                    JValue::Object(&input),
                    JValue::Bool(encrypt.into()),
                ],
            )?
            .l()?;
        env.convert_byte_array(JByteArray::from(bytes))
    })
    .map_err(|_| "Android 系统密钥库未能处理此配置的 API 凭据。".to_owned())
}

pub fn check_ocr_language(language: &str) -> Result<(), String> {
    with_activity(|env, activity| {
        let class = activity_class(env, activity, "org.github.gamelauncher.app.ScreenTranslationLocalOcr")?;
        let language = env.new_string(language)?;
        env.call_static_method(
            class, "capability",
            "(Ljava/lang/String;)Lorg/github/gamelauncher/app/ScreenTranslationLocalOcr$Capability;",
            &[JValue::Object(&language)],
        )?;
        Ok(())
    }).map_err(|_| "无法使用所选语言的本机 OCR 模型。".to_owned())
}

pub fn recognize_screen(jpeg: &[u8], language: &str) -> Result<String, String> {
    with_activity(|env, activity| {
        let class = activity_class(env, activity, TRANSLATION_BRIDGE)?;
        let input = env.byte_array_from_slice(jpeg)?;
        let language = env.new_string(language)?;
        let reply = env
            .call_static_method(
                class,
                "recognize",
                "([BLjava/lang/String;)Ljava/lang/String;",
                &[JValue::Object(&input), JValue::Object(&language)],
            )?
            .l()?;
        let text = JString::from(reply);
        let value = env.get_string(&text)?;
        Ok(String::from(value))
    })
    .map_err(|_| "Android 本机 OCR 未能处理截图。".to_owned())
}

pub fn package_operation(
    action: &str,
    params: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    let raw =
        with_activity(|env, activity| {
            let class = activity_class(env, activity, "org.gamelauncher.mustyou.DirectApkBridge")?;
            let action = env.new_string(action)?;
            let json = env.new_string(params.to_string())?;
            let reply=env.call_static_method(class,"perform",
            "(Landroid/app/Activity;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            &[JValue::Object(activity),JValue::Object(&action),JValue::Object(&json)])?.l()?;
            let text = JString::from(reply);
            let result = String::from(env.get_string(&text)?);
            Ok(result)
        })?;
    let mut data: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    if let Some(error) = data["error"].as_str() {
        return Err(error.to_owned());
    }
    data.get_mut("value")
        .map(serde_json::Value::take)
        .ok_or_else(|| "Android 打包服务没有返回结果".into())
}

pub fn request_background_download_permissions() -> Result<(), String> {
    package_operation("requestBackgroundDownloadPermissions", &serde_json::json!({}))?;
    Ok(())
}

pub fn package_downloads() -> Result<PathBuf, String> {
    let value = package_operation("downloads", &serde_json::json!({}))?;
    value
        .as_str()
        .map(PathBuf::from)
        .ok_or_else(|| "Android 下载目录不可用".into())
}
