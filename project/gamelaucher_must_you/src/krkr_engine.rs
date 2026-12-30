//! Dynamic Windows and Android binding for the KRKR `engine_api` runtime.
//!
//! Mirrors the C ABI in
//! `resource/code/krkr/KrKr2-Next/bridge/engine_api/include/engine_api.h` and
//! the Flutter `EngineFfiBridge` call order. The DLL is loaded from the
//! installed runtime component so one launcher binary can use updated engine
//! builds without relinking.

use std::{
    collections::HashSet,
    env, ffi, fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

use libloading::Library;

pub const ENGINE_API_VERSION: u32 = 0x0100_0000;
pub const INPUT_POINTER_DOWN: u32 = 1;
pub const INPUT_POINTER_MOVE: u32 = 2;
pub const INPUT_POINTER_UP: u32 = 3;
pub const INPUT_POINTER_SCROLL: u32 = 4;
pub const INPUT_KEY_DOWN: u32 = 5;
pub const INPUT_KEY_UP: u32 = 6;
pub const INPUT_BACK: u32 = 8;

const STARTUP_IDLE: u32 = 0;
const STARTUP_RUNNING: u32 = 1;
const STARTUP_SUCCEEDED: u32 = 2;
const STARTUP_FAILED: u32 = 3;

#[repr(C)]
struct EngineCreateDesc {
    struct_size: u32,
    api_version: u32,
    writable_path_utf8: *const ffi::c_char,
    cache_path_utf8: *const ffi::c_char,
    user_data: *mut ffi::c_void,
    reserved_u64: [u64; 4],
    reserved_ptr: [*mut ffi::c_void; 4],
}

#[repr(C)]
struct EngineOption {
    key_utf8: *const ffi::c_char,
    value_utf8: *const ffi::c_char,
    reserved_u64: [u64; 2],
    reserved_ptr: [*mut ffi::c_void; 2],
}

#[repr(C)]
struct EngineFrameDesc {
    struct_size: u32,
    width: u32,
    height: u32,
    stride_bytes: u32,
    pixel_format: u32,
    frame_serial: u64,
    reserved_u64: [u64; 4],
    reserved_ptr: [*mut ffi::c_void; 4],
}

#[repr(C)]
pub struct EngineInputEvent {
    struct_size: u32,
    event_type: u32,
    timestamp_micros: u64,
    x: f64,
    y: f64,
    delta_x: f64,
    delta_y: f64,
    pointer_id: i32,
    button: i32,
    key_code: i32,
    modifiers: i32,
    unicode_codepoint: u32,
    reserved_u32: u32,
    reserved_u64: [u64; 2],
    reserved_ptr: [*mut ffi::c_void; 2],
}

type FnRuntimeApiVersion = unsafe extern "C" fn(*mut u32) -> i32;
type FnCreate = unsafe extern "C" fn(*const EngineCreateDesc, *mut *mut ffi::c_void) -> i32;
type FnDestroy = unsafe extern "C" fn(*mut ffi::c_void) -> i32;
type FnOpenGameAsync =
    unsafe extern "C" fn(*mut ffi::c_void, *const ffi::c_char, *const ffi::c_char) -> i32;
type FnGetStartupState = unsafe extern "C" fn(*mut ffi::c_void, *mut u32) -> i32;
type FnDrainStartupLogs =
    unsafe extern "C" fn(*mut ffi::c_void, *mut ffi::c_char, u32, *mut u32) -> i32;
type FnTick = unsafe extern "C" fn(*mut ffi::c_void, u32) -> i32;
type FnPauseResume = unsafe extern "C" fn(*mut ffi::c_void) -> i32;
type FnSetOption = unsafe extern "C" fn(*mut ffi::c_void, *const EngineOption) -> i32;
type FnSetSurfaceSize = unsafe extern "C" fn(*mut ffi::c_void, u32, u32) -> i32;
type FnGetFrameDesc = unsafe extern "C" fn(*mut ffi::c_void, *mut EngineFrameDesc) -> i32;
type FnReadFrameRgba = unsafe extern "C" fn(*mut ffi::c_void, *mut ffi::c_void, usize) -> i32;
type FnSendInput = unsafe extern "C" fn(*mut ffi::c_void, *const EngineInputEvent) -> i32;
type FnGetFrameRenderedFlag = unsafe extern "C" fn(*mut ffi::c_void, *mut u32) -> i32;
type FnGetRendererInfo = unsafe extern "C" fn(*mut ffi::c_void, *mut ffi::c_char, u32) -> i32;
type FnGetLastError = unsafe extern "C" fn(*mut ffi::c_void) -> *const ffi::c_char;

struct EngineFunctions {
    runtime_api_version: FnRuntimeApiVersion,
    create: FnCreate,
    destroy: FnDestroy,
    open_game_async: FnOpenGameAsync,
    get_startup_state: FnGetStartupState,
    drain_startup_logs: FnDrainStartupLogs,
    tick: FnTick,
    #[cfg(target_os = "android")]
    pause: FnPauseResume,
    resume: FnPauseResume,
    set_option: FnSetOption,
    set_surface_size: FnSetSurfaceSize,
    get_frame_desc: FnGetFrameDesc,
    read_frame_rgba: FnReadFrameRgba,
    send_input: FnSendInput,
    get_frame_rendered_flag: FnGetFrameRenderedFlag,
    get_renderer_info: FnGetRendererInfo,
    get_last_error: FnGetLastError,
}

pub struct EngineApiLibrary {
    _library: Library,
    functions: EngineFunctions,
}

impl EngineApiLibrary {
    pub fn load(path: &Path) -> Result<Self, String> {
        #[cfg(target_os = "android")]
        crate::android_host::prepare_krkr_engine()
            .map_err(|error| format!("Failed to prepare Android KRKR engine: {error}"))?;
        let library = unsafe { Library::new(path) }.map_err(|error| {
            format!(
                "Failed to load engine_api dynamic library.\n{}: {error}",
                path.display()
            )
        })?;
        unsafe {
            macro_rules! symbol {
                ($name:literal, $ty:ty) => {{
                    let symbol = library
                        .get::<$ty>(concat!($name, "\0").as_bytes())
                        .map_err(|error| {
                            format!(
                                "Failed to bind engine_api symbols: missing {}: {error}",
                                $name
                            )
                        })?;
                    *symbol
                }};
            }
            let functions = EngineFunctions {
                runtime_api_version: symbol!("engine_get_runtime_api_version", FnRuntimeApiVersion),
                create: symbol!("engine_create", FnCreate),
                destroy: symbol!("engine_destroy", FnDestroy),
                open_game_async: symbol!("engine_open_game_async", FnOpenGameAsync),
                get_startup_state: symbol!("engine_get_startup_state", FnGetStartupState),
                drain_startup_logs: symbol!("engine_drain_startup_logs", FnDrainStartupLogs),
                tick: symbol!("engine_tick", FnTick),
                #[cfg(target_os = "android")]
                pause: symbol!("engine_pause", FnPauseResume),
                resume: symbol!("engine_resume", FnPauseResume),
                set_option: symbol!("engine_set_option", FnSetOption),
                set_surface_size: symbol!("engine_set_surface_size", FnSetSurfaceSize),
                get_frame_desc: symbol!("engine_get_frame_desc", FnGetFrameDesc),
                read_frame_rgba: symbol!("engine_read_frame_rgba", FnReadFrameRgba),
                send_input: symbol!("engine_send_input", FnSendInput),
                get_frame_rendered_flag: symbol!(
                    "engine_get_frame_rendered_flag",
                    FnGetFrameRenderedFlag
                ),
                get_renderer_info: symbol!("engine_get_renderer_info", FnGetRendererInfo),
                get_last_error: symbol!("engine_get_last_error", FnGetLastError),
            };
            Ok(Self {
                _library: library,
                functions,
            })
        }
    }

    fn runtime_api_version(&self) -> Result<u32, EngineError> {
        let mut version = 0_u32;
        let result = unsafe { (self.functions.runtime_api_version)(&mut version) };
        if result == 0 {
            Ok(version)
        } else {
            Err(EngineError::call(result, "engine_get_runtime_api_version"))
        }
    }

    fn last_error(&self, handle: *mut ffi::c_void) -> String {
        let pointer = unsafe { (self.functions.get_last_error)(handle) };
        if pointer.is_null() {
            return String::new();
        }
        unsafe { ffi::CStr::from_ptr(pointer) }
            .to_string_lossy()
            .into_owned()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineError {
    pub result: Option<i32>,
    pub message: String,
}

impl EngineError {
    fn call(result: i32, operation: &str) -> Self {
        Self {
            result: Some(result),
            message: format!("{operation} failed: result={result}"),
        }
    }

    pub fn with_last_error(mut self, message: String) -> Self {
        if !message.is_empty() {
            let prefix = operation_prefix(&self.message);
            self.message = format!("{prefix}{message}");
        }
        self
    }
}

fn operation_prefix(message: &str) -> String {
    message
        .split_once("error=")
        .map(|(prefix, _)| format!("{prefix}error="))
        .unwrap_or_else(|| format!("{message}, error="))
}

pub struct EngineSession {
    api: EngineApiLibrary,
    handle: *mut ffi::c_void,
    published_frame: Vec<u8>,
}

impl EngineSession {
    pub fn create(path: &Path) -> Result<Self, EngineError> {
        let api = EngineApiLibrary::load(path).map_err(|message| EngineError {
            result: None,
            message,
        })?;
        api.runtime_api_version().map_err(|mut error| {
            error.message = format!(
                "engine_get_runtime_api_version failed: result={}, error={}",
                error.result.unwrap_or_default(),
                api.last_error(std::ptr::null_mut())
            );
            error
        })?;
        let desc = EngineCreateDesc {
            struct_size: std::mem::size_of::<EngineCreateDesc>() as u32,
            api_version: ENGINE_API_VERSION,
            writable_path_utf8: std::ptr::null(),
            cache_path_utf8: std::ptr::null(),
            user_data: std::ptr::null_mut(),
            reserved_u64: [0; 4],
            reserved_ptr: [std::ptr::null_mut(); 4],
        };
        let mut handle = std::ptr::null_mut();
        let result = unsafe { (api.functions.create)(&desc, &mut handle) };
        if result != 0 || handle.is_null() {
            return Err(EngineError {
                result: Some(result),
                message: format!(
                    "engine_create failed: result={result}, error={}",
                    api.last_error(std::ptr::null_mut())
                ),
            });
        }
        Ok(Self {
            api,
            handle,
            published_frame: Vec::new(),
        })
    }

    fn touch_last_error(&self, error: EngineError) -> EngineError {
        error.with_last_error(self.api.last_error(self.handle))
    }

    pub fn set_option(&self, key: &str, value: &str) -> Result<(), EngineError> {
        let key = ffi::CString::new(key).map_err(|error| EngineError {
            result: None,
            message: format!("engine_set_option key invalid: {error}"),
        })?;
        let value = ffi::CString::new(value).map_err(|error| EngineError {
            result: None,
            message: format!("engine_set_option value invalid: {error}"),
        })?;
        let option = EngineOption {
            key_utf8: key.as_ptr(),
            value_utf8: value.as_ptr(),
            reserved_u64: [0; 2],
            reserved_ptr: [std::ptr::null_mut(); 2],
        };
        let result = unsafe { (self.api.functions.set_option)(self.handle, &option) };
        if result == 0 {
            Ok(())
        } else {
            Err(self.touch_last_error(EngineError::call(result, "engine_set_option")))
        }
    }

    pub fn open_game_async(&self, game_path: &Path) -> Result<(), EngineError> {
        let path = ffi::CString::new(game_path.to_string_lossy().as_bytes()).map_err(|error| {
            EngineError {
                result: None,
                message: format!("游戏路径包含无效字符：{error}"),
            }
        })?;
        let result = unsafe {
            (self.api.functions.open_game_async)(self.handle, path.as_ptr(), std::ptr::null())
        };
        if result == 0 {
            Ok(())
        } else {
            Err(self.touch_last_error(EngineError::call(result, "engine_open_game_async")))
        }
    }

    pub fn drain_startup_logs(&self) -> String {
        let mut buffer = vec![0_u8; 65_536];
        let mut written = 0_u32;
        let result = unsafe {
            (self.api.functions.drain_startup_logs)(
                self.handle,
                buffer.as_mut_ptr().cast::<ffi::c_char>(),
                buffer.len() as u32,
                &mut written,
            )
        };
        if result != 0 || written == 0 {
            return String::new();
        }
        String::from_utf8_lossy(&buffer[..written as usize]).into_owned()
    }

    /// Returns 0 idle, 1 running, 2 succeeded, 3 failed.
    pub fn startup_state(&self) -> Option<u32> {
        let mut state = 0_u32;
        let result = unsafe { (self.api.functions.get_startup_state)(self.handle, &mut state) };
        if result != 0 {
            return None;
        }
        matches!(
            state,
            STARTUP_IDLE | STARTUP_RUNNING | STARTUP_SUCCEEDED | STARTUP_FAILED
        )
        .then_some(state)
    }

    pub fn is_startup_succeeded(state: u32) -> bool {
        state == STARTUP_SUCCEEDED
    }

    pub fn is_startup_failed(state: u32) -> bool {
        state == STARTUP_FAILED
    }

    pub fn tick(&self, delta_ms: u32) -> Result<(), EngineError> {
        let result = unsafe { (self.api.functions.tick)(self.handle, delta_ms) };
        if result == 0 {
            Ok(())
        } else {
            Err(self.touch_last_error(EngineError::call(result, "engine_tick")))
        }
    }

    #[cfg(target_os = "android")]
    pub fn pause(&self) -> Result<(), EngineError> {
        let result = unsafe { (self.api.functions.pause)(self.handle) };
        if result == 0 {
            Ok(())
        } else {
            Err(self.touch_last_error(EngineError::call(result, "engine_pause")))
        }
    }

    pub fn resume(&self) -> Result<(), EngineError> {
        let result = unsafe { (self.api.functions.resume)(self.handle) };
        if result == 0 {
            Ok(())
        } else {
            Err(self.touch_last_error(EngineError::call(result, "engine_resume")))
        }
    }

    pub fn set_surface_size(&self, width: u32, height: u32) -> Result<(), EngineError> {
        let result = unsafe { (self.api.functions.set_surface_size)(self.handle, width, height) };
        if result == 0 {
            Ok(())
        } else {
            Err(self.touch_last_error(EngineError::call(result, "engine_set_surface_size")))
        }
    }

    pub fn frame_rendered(&self) -> bool {
        let mut flag = 0_u32;
        let result =
            unsafe { (self.api.functions.get_frame_rendered_flag)(self.handle, &mut flag) };
        result == 0 && flag != 0
    }

    pub fn renderer_info(&self) -> String {
        let mut buffer = [0 as ffi::c_char; 512];
        let result = unsafe {
            (self.api.functions.get_renderer_info)(
                self.handle,
                buffer.as_mut_ptr(),
                buffer.len() as u32,
            )
        };
        if result != 0 || buffer[0] == 0 {
            return String::new();
        }
        unsafe { ffi::CStr::from_ptr(buffer.as_ptr()) }
            .to_string_lossy()
            .into_owned()
    }

    pub fn last_error(&self) -> String {
        self.api.last_error(self.handle)
    }

    pub fn read_frame(&mut self) -> Result<Option<EngineFrame>, EngineError> {
        for attempt in 0..2 {
            let mut desc = EngineFrameDesc {
                struct_size: std::mem::size_of::<EngineFrameDesc>() as u32,
                width: 0,
                height: 0,
                stride_bytes: 0,
                pixel_format: 0,
                frame_serial: 0,
                reserved_u64: [0; 4],
                reserved_ptr: [std::ptr::null_mut(); 4],
            };
            let result = unsafe { (self.api.functions.get_frame_desc)(self.handle, &mut desc) };
            if result != 0 {
                if result == -1 && attempt == 0 {
                    continue;
                }
                return Err(
                    self.touch_last_error(EngineError::call(result, "engine_get_frame_desc"))
                );
            }
            if desc.width == 0
                || desc.height == 0
                || desc.width > 16_384
                || desc.height > 16_384
                || desc.stride_bytes < desc.width.saturating_mul(4)
                || desc.pixel_format != 1
            {
                return Err(EngineError {
                    result: None,
                    message: format!(
                        "engine_get_frame_desc returned invalid frame: {}x{} stride={} format={}",
                        desc.width, desc.height, desc.stride_bytes, desc.pixel_format
                    ),
                });
            }
            let byte_len = (desc.stride_bytes as usize)
                .checked_mul(desc.height as usize)
                .ok_or_else(|| EngineError {
                    result: None,
                    message: "engine frame byte length overflow".into(),
                })?;
            self.published_frame.resize(byte_len, 0);
            let result = unsafe {
                (self.api.functions.read_frame_rgba)(
                    self.handle,
                    self.published_frame.as_mut_ptr().cast(),
                    self.published_frame.len(),
                )
            };
            if result != 0 {
                if result == -1 && attempt == 0 {
                    continue;
                }
                return Err(
                    self.touch_last_error(EngineError::call(result, "engine_read_frame_rgba"))
                );
            }
            let pixels = pack_frame_rgba(
                desc.width as usize,
                desc.height as usize,
                desc.stride_bytes as usize,
                &self.published_frame,
            )?;
            return Ok(Some(EngineFrame {
                width: desc.width as u16,
                height: desc.height as u16,
                frame_serial: desc.frame_serial,
                rgba: Arc::from(pixels),
            }));
        }
        Ok(None)
    }

    pub fn send_input(&self, event: EngineInputEvent) -> Result<(), EngineError> {
        let result = unsafe { (self.api.functions.send_input)(self.handle, &event) };
        if result == 0 {
            Ok(())
        } else {
            Err(self.touch_last_error(EngineError::call(result, "engine_send_input")))
        }
    }
}

impl Drop for EngineSession {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            let _ = unsafe { (self.api.functions.destroy)(self.handle) };
            self.handle = std::ptr::null_mut();
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineFrame {
    pub width: u16,
    pub height: u16,
    pub frame_serial: u64,
    pub rgba: Arc<[u8]>,
}

fn pack_frame_rgba(
    width: usize,
    height: usize,
    stride_bytes: usize,
    source: &[u8],
) -> Result<Vec<u8>, EngineError> {
    let row_bytes = width * 4;
    let required = stride_bytes * height;
    if source.len() < required || stride_bytes < row_bytes {
        return Err(EngineError {
            result: None,
            message: format!(
                "engine_read_frame_rgba returned insufficient data: len={}, required={required}",
                source.len()
            ),
        });
    }
    if stride_bytes == row_bytes {
        return Ok(source[..required].to_vec());
    }
    let mut packed = vec![0_u8; row_bytes * height];
    for row in 0..height {
        let source_start = row * stride_bytes;
        let target_start = row * row_bytes;
        packed[target_start..target_start + row_bytes]
            .copy_from_slice(&source[source_start..source_start + row_bytes]);
    }
    Ok(packed)
}

pub fn pointer_input(
    event_type: u32,
    x: f64,
    y: f64,
    delta_x: f64,
    delta_y: f64,
    pointer_id: i32,
    button: i32,
    modifiers: i32,
) -> EngineInputEvent {
    EngineInputEvent {
        struct_size: std::mem::size_of::<EngineInputEvent>() as u32,
        event_type,
        timestamp_micros: now_micros(),
        x,
        y,
        delta_x,
        delta_y,
        pointer_id,
        button,
        key_code: 0,
        modifiers,
        unicode_codepoint: 0,
        reserved_u32: 0,
        reserved_u64: [0; 2],
        reserved_ptr: [std::ptr::null_mut(); 2],
    }
}

pub fn key_input(event_type: u32, key_code: i32, unicode_codepoint: u32) -> EngineInputEvent {
    EngineInputEvent {
        struct_size: std::mem::size_of::<EngineInputEvent>() as u32,
        event_type,
        timestamp_micros: now_micros(),
        x: 0.0,
        y: 0.0,
        delta_x: 0.0,
        delta_y: 0.0,
        pointer_id: 0,
        button: 0,
        key_code,
        modifiers: 0,
        unicode_codepoint,
        reserved_u32: 0,
        reserved_u64: [0; 2],
        reserved_ptr: [std::ptr::null_mut(); 2],
    }
}

fn now_micros() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|duration| duration.as_micros() as u64)
        .unwrap_or_default()
}

/// Resolves the KRKR engine_api library bundled in the Android APK.
#[cfg(target_os = "android")]
pub fn resolve_bundled_krkr_engine() -> Option<PathBuf> {
    let directory = crate::android_host::native_library_dir().ok()?;
    let path = directory.join("libengine_api.so");
    path.is_file().then_some(path)
}

/// Resolves a real `engine_api.dll` either from an explicit host override or
/// from the installed KRKR runtime component directories.
pub fn resolve_installed_krkr_engine(
    additional_search_roots: &[PathBuf],
    include_default_search_roots: bool,
) -> Option<PathBuf> {
    if let Some(explicit) =
        env::var_os("GAMELAUNCHER_KRKR_ENGINE_API").filter(|value| !value.is_empty())
    {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Some(crate::windows_engine_launcher::absolute_path(&path));
        }
    }
    for root in crate::windows_engine_launcher::runtime_search_roots(
        additional_search_roots,
        include_default_search_roots,
    ) {
        for relative in [
            "engine_api.dll",
            "engines/windows/krkr/engine_api.dll",
            "release/engines/windows/krkr/engine_api.dll",
        ] {
            let candidate = root.join(relative);
            if candidate.is_file() {
                return Some(crate::windows_engine_launcher::absolute_path(&candidate));
            }
        }
        let component_root = root.join("components").join("engine").join("krkr");
        if component_root.is_dir()
            && let Some(found) = find_installed_krkr_artifact(&component_root)
        {
            return Some(found);
        }
    }
    None
}

fn find_installed_krkr_artifact(component_root: &Path) -> Option<PathBuf> {
    let mut manifests = Vec::new();
    collect_installed_manifests(component_root, &mut manifests, 0);
    manifests.sort_by(|left, right| {
        modified(right)
            .cmp(&modified(left))
            .then_with(|| right.cmp(left))
    });
    for manifest in manifests {
        let Ok(data) = fs::read(&manifest) else {
            continue;
        };
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&data) else {
            continue;
        };
        let valid = value.get("schemaVersion").and_then(|v| v.as_u64()) == Some(2)
            && value.get("id").and_then(|v| v.as_str()) == Some("krkr")
            && value.get("kind").and_then(|v| v.as_str()) == Some("engine")
            && value.get("platform").and_then(|v| v.as_str()) == Some("windows")
            && value.get("abi").and_then(|v| v.as_str()) == Some("x64");
        if !valid {
            continue;
        }
        let Some(directory) = manifest.parent() else {
            continue;
        };
        let dll = directory.join("engine_api.dll");
        if dll.is_file() {
            return Some(crate::windows_engine_launcher::absolute_path(&dll));
        }
        if let Some(found) = find_file_recursive(directory, "engine_api.dll", 0) {
            return Some(found);
        }
    }
    None
}

fn collect_installed_manifests(directory: &Path, output: &mut Vec<PathBuf>, depth: usize) {
    if depth > 8 {
        return;
    }
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            collect_installed_manifests(&path, output, depth + 1);
        } else if file_type.is_file() && entry.file_name() == "installed-manifest.json" {
            output.push(path);
        }
    }
}

fn find_file_recursive(directory: &Path, name: &str, depth: usize) -> Option<PathBuf> {
    if depth > 8 {
        return None;
    }
    let entries = fs::read_dir(directory).ok()?;
    let mut directories = Vec::new();
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_file() && entry.file_name() == name {
            return Some(crate::windows_engine_launcher::absolute_path(&entry.path()));
        }
        if file_type.is_dir() {
            directories.push(entry.path());
        }
    }
    directories.sort();
    directories
        .into_iter()
        .find_map(|directory| find_file_recursive(&directory, name, depth + 1))
}

fn modified(path: &Path) -> SystemTime {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

/// Converts a Windows virtual-key code from the shared overlay controls into
/// the Flutter `LogicalKeyboardKey.keyId` consumed by `engine_send_input`.
pub fn logical_key_from_virtual_key(vk: i32) -> i32 {
    match vk {
        0x0D => 0x0D,
        0x1B => 0x1B,
        0x20 => 0x20,
        0x09 => 0x09,
        0x08 => 0x08,
        0x2E => 0x7F,
        0x2D => 0x407,
        0x23 => 0x305,
        0x24 => 0x306,
        0x22 => 0x307,
        0x21 => 0x308,
        0x2C => 0x608,
        0x91 => 0x10C,
        0x13 => 0x509,
        0x61..=0x67 => 0x231 + (vk - 0x61),
        0x25 => 0x302,
        0x26 => 0x304,
        0x27 => 0x303,
        0x28 => 0x301,
        0x10 => 0x102,
        0x11 => 0x100,
        0x12 => 0x104,
        0x5B => 0x106,
        0xC0 => 0x60,
        0xBD => b'-' as i32,
        0xBB => b'=' as i32,
        0xDB => b'[' as i32,
        0xDD => b']' as i32,
        0xDC => b'\\' as i32,
        0xBA => b';' as i32,
        0xDE => b'\'' as i32,
        0xBC => b',' as i32,
        0xBE => b'.' as i32,
        0xBF => b'/' as i32,
        0x70..=0x7B => 0x801 + (vk - 0x70),
        value if (0x41..=0x5A).contains(&value) => value + 32,
        value if (0x30..=0x39).contains(&value) => value,
        _ => 0,
    }
}

/// Maps winit's physical key debug spelling to the same logical key ids used
/// by Flutter's embedded `GamePage`.
pub fn logical_key_from_physical_name(name: &str) -> i32 {
    let inner = name
        .strip_prefix("Code(")
        .and_then(|value| value.strip_suffix(')'))
        .unwrap_or(name);
    match inner {
        "Space" => 0x20,
        "Enter" | "NumpadEnter" => 0x0D,
        "Escape" => 0x1B,
        "Backspace" => 0x08,
        "Tab" => 0x09,
        "Delete" => 0x7F,
        "Insert" => logical_key_from_virtual_key(0x2D),
        "End" => logical_key_from_virtual_key(0x23),
        "Home" => logical_key_from_virtual_key(0x24),
        "PageDown" => logical_key_from_virtual_key(0x22),
        "PageUp" => logical_key_from_virtual_key(0x21),
        "PrintScreen" => logical_key_from_virtual_key(0x2C),
        "ScrollLock" => logical_key_from_virtual_key(0x91),
        "Pause" => logical_key_from_virtual_key(0x13),
        "Numpad1" | "Numpad2" | "Numpad3" | "Numpad4" | "Numpad5" | "Numpad6" | "Numpad7" => {
            logical_key_from_virtual_key(0x60 + i32::from(inner.as_bytes()[6] - b'0'))
        }
        "ArrowLeft" => 0x302,
        "ArrowUp" => 0x304,
        "ArrowRight" => 0x303,
        "ArrowDown" => 0x301,
        "ShiftLeft" => 0x102,
        "ShiftRight" => 0x103,
        "ControlLeft" => 0x100,
        "ControlRight" => 0x101,
        "AltLeft" => 0x104,
        "AltRight" => 0x105,
        "SuperLeft" => 0x106,
        "Minus" => b'-' as i32,
        "Equal" => b'=' as i32,
        "BracketLeft" => b'[' as i32,
        "BracketRight" => b']' as i32,
        "Backslash" => b'\\' as i32,
        "Semicolon" => b';' as i32,
        "Quote" => b'\'' as i32,
        "Comma" => b',' as i32,
        "Period" => b'.' as i32,
        "Slash" => b'/' as i32,
        "Backquote" => b'`' as i32,
        "Digit0" | "Digit1" | "Digit2" | "Digit3" | "Digit4" | "Digit5" | "Digit6" | "Digit7"
        | "Digit8" | "Digit9" => b'0' as i32 + i32::from(inner.as_bytes()[5] - b'0'),
        value if value.len() == 4 && value.starts_with("Key") => {
            let letter = value.as_bytes()[3].to_ascii_lowercase() as i32;
            if (b'a' as i32..=b'z' as i32).contains(&letter) {
                letter
            } else {
                0
            }
        }
        value
            if value.starts_with('F')
                && value[1..]
                    .parse::<i32>()
                    .is_ok_and(|n| (1..=12).contains(&n)) =>
        {
            0x801 + value[1..].parse::<i32>().unwrap_or(1) - 1
        }
        _ => 0,
    }
}

pub fn is_termination_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("termination") || lower.contains("terminated")
}

pub struct PressedInputs {
    pub keys: HashSet<i32>,
    pub buttons: HashSet<i32>,
}

impl PressedInputs {
    pub fn mouse_button_bit(button: i32) -> i32 {
        match button {
            0 => 0x08,
            1 => 0x10,
            2 => 0x20,
            _ => 0,
        }
    }

    pub fn modifiers(&self) -> i32 {
        self.buttons
            .iter()
            .map(|button| Self::mouse_button_bit(*button))
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let root = env::temp_dir().join(format!(
            "must-you-krkr-engine-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn packs_strided_rgba_rows() {
        let source = vec![1, 2, 3, 4, 0, 0, 5, 6, 7, 8, 0, 0];
        let packed = pack_frame_rgba(1, 2, 6, &source).unwrap();
        assert_eq!(packed, vec![1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn resolves_manifest_verified_installed_engine() {
        let root = temp_root("installed");
        let target = root.join("components/engine/krkr/1.1.0/windows/x64");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("engine_api.dll"), b"fixture").unwrap();
        fs::write(
            target.join("installed-manifest.json"),
            br#"{"schemaVersion":2,"id":"krkr","kind":"engine","platform":"windows","abi":"x64","version":"1.1.0"}"#,
        )
        .unwrap();
        assert_eq!(
            resolve_installed_krkr_engine(&[root.clone()], false),
            Some(crate::windows_engine_launcher::absolute_path(
                &target.join("engine_api.dll")
            ))
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn maps_virtual_and_physical_keys_to_flutter_logical_ids() {
        for (vk, name, logical) in [
            (0x2D, "Insert", 0x407),
            (0x23, "End", 0x305),
            (0x24, "Home", 0x306),
            (0x22, "PageDown", 0x307),
            (0x21, "PageUp", 0x308),
            (0x2C, "PrintScreen", 0x608),
            (0x91, "ScrollLock", 0x10C),
            (0x13, "Pause", 0x509),
            (0x61, "Numpad1", 0x231),
            (0x67, "Numpad7", 0x237),
        ] {
            assert_eq!(logical_key_from_virtual_key(vk), logical);
            assert_eq!(logical_key_from_physical_name(name), logical);
        }
        assert_eq!(logical_key_from_virtual_key(0x41), 0x61);
        assert_eq!(logical_key_from_virtual_key(0x1B), 0x1B);
        assert_eq!(logical_key_from_physical_name("Code(KeyZ)"), 0x7A);
        assert_eq!(logical_key_from_physical_name("Code(ArrowDown)"), 0x301);
        assert_eq!(logical_key_from_physical_name("Code(Digit7)"), 0x37);
    }
}
