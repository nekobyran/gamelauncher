use crate::ecosystem::{
    CapabilityState, ProviderDescriptor, RunnerDescriptor, FIRST_CLASS_PLATFORMS,
    PROVIDER_OPERATIONS, RUNNER_OPERATIONS,
};
use crate::engine_contract::{EngineError, LaunchPlan, RuntimePackageManifest};
use crate::platform::RuntimeAdapter;
use crate::session::{EngineSession, EngineSessionState};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::{c_char, CStr};
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

thread_local! {
    static LAST_ERROR: RefCell<String> = const { RefCell::new(String::new()) };
}

static NEXT_SESSION_HANDLE: AtomicU64 = AtomicU64::new(1);
static SESSIONS: OnceLock<Mutex<BTreeMap<u64, EngineSession>>> = OnceLock::new();

fn sessions() -> &'static Mutex<BTreeMap<u64, EngineSession>> {
    SESSIONS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn set_last_error(error: impl ToString) {
    LAST_ERROR.with(|slot| {
        *slot.borrow_mut() = error.to_string();
    });
}

fn clear_last_error() {
    LAST_ERROR.with(|slot| slot.borrow_mut().clear());
}

unsafe fn input_string(pointer: *const c_char) -> Result<String, EngineError> {
    if pointer.is_null() {
        return Err(EngineError::invalid_launch(
            "transport input must not be null",
        ));
    }
    CStr::from_ptr(pointer)
        .to_str()
        .map(str::to_owned)
        .map_err(|error| {
            EngineError::invalid_launch(format!("transport input is not UTF-8: {error}"))
        })
}

unsafe fn write_string(text: &str, buffer: *mut c_char, capacity: usize) -> usize {
    let bytes = text.as_bytes();
    let required = bytes.len() + 1;
    if buffer.is_null() || capacity < required {
        return required;
    }
    ptr::copy_nonoverlapping(bytes.as_ptr(), buffer.cast::<u8>(), bytes.len());
    *buffer.add(bytes.len()) = 0;
    required
}

fn with_session(
    handle: u64,
    action: impl FnOnce(&mut EngineSession) -> Result<(), EngineError>,
) -> i32 {
    let mut guard = sessions()
        .lock()
        .expect("engine transport session mutex poisoned");
    let Some(session) = guard.get_mut(&handle) else {
        set_last_error(format!("unknown engine session handle: {handle}"));
        return -1;
    };
    match action(session) {
        Ok(()) => {
            clear_last_error();
            0
        }
        Err(error) => {
            set_last_error(&error);
            -1
        }
    }
}

fn state_code(state: EngineSessionState) -> i32 {
    match state {
        EngineSessionState::Created => 0,
        EngineSessionState::Starting => 1,
        EngineSessionState::Running => 2,
        EngineSessionState::Cancelling => 3,
        EngineSessionState::Completed => 4,
        EngineSessionState::Failed => 5,
        EngineSessionState::TimedOut => 6,
        EngineSessionState::Cancelled => 7,
        EngineSessionState::CleaningUp => 8,
        EngineSessionState::CleanupFailed => 9,
        EngineSessionState::Cleaned => 10,
    }
}

#[derive(Default)]
struct CleanupAckRuntime;

impl RuntimeAdapter for CleanupAckRuntime {
    fn prepare_runtime(&mut self, _manifest: &RuntimePackageManifest) -> Result<(), EngineError> {
        Ok(())
    }

    fn cleanup_runtime(&mut self, _session_id: &str) -> Result<(), EngineError> {
        Ok(())
    }
}

/// # Safety
///
/// Any incoming C string pointer must be null-terminated and valid for reads for the
/// duration of this call. Any output buffer pointer must either be null or valid for
/// writes of `capacity` bytes. Callers must obey the per-function pointer contract.
#[no_mangle]
pub unsafe extern "C" fn gamelaucher_transport_validate_launch_plan_json(
    input: *const c_char,
) -> i32 {
    let result = input_string(input)
        .and_then(|input| {
            serde_json::from_str::<LaunchPlan>(&input).map_err(|error| {
                EngineError::invalid_launch(format!("launch plan JSON decode failed: {error}"))
            })
        })
        .and_then(|plan| plan.validate());
    match result {
        Ok(()) => {
            clear_last_error();
            0
        }
        Err(error) => {
            set_last_error(&error);
            -1
        }
    }
}

/// # Safety
///
/// Any incoming C string pointer must be null-terminated and valid for reads for the
/// duration of this call. Any output buffer pointer must either be null or valid for
/// writes of `capacity` bytes. Callers must obey the per-function pointer contract.
#[no_mangle]
pub unsafe extern "C" fn gamelaucher_transport_validate_runtime_manifest_json(
    input: *const c_char,
) -> i32 {
    let result = input_string(input).and_then(|input| RuntimePackageManifest::from_json(&input));
    match result {
        Ok(_) => {
            clear_last_error();
            0
        }
        Err(error) => {
            set_last_error(&error);
            -1
        }
    }
}

/// # Safety
///
/// `input` must be a valid null-terminated UTF-8 C string for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn gamelaucher_transport_validate_provider_json(input: *const c_char) -> i32 {
    let result = input_string(input)
        .and_then(|input| {
            serde_json::from_str::<ProviderDescriptor>(&input).map_err(|error| {
                EngineError::invalid_manifest(format!("provider JSON decode failed: {error}"))
            })
        })
        .and_then(|provider| provider.validate());
    match result {
        Ok(()) => {
            clear_last_error();
            0
        }
        Err(error) => {
            set_last_error(&error);
            -1
        }
    }
}

/// # Safety
///
/// `input` must be a valid null-terminated UTF-8 C string for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn gamelaucher_transport_validate_runner_json(input: *const c_char) -> i32 {
    let result = input_string(input)
        .and_then(|input| {
            serde_json::from_str::<RunnerDescriptor>(&input).map_err(|error| {
                EngineError::invalid_manifest(format!("runner JSON decode failed: {error}"))
            })
        })
        .and_then(|runner| runner.validate());
    match result {
        Ok(()) => {
            clear_last_error();
            0
        }
        Err(error) => {
            set_last_error(&error);
            -1
        }
    }
}

/// # Safety
///
/// `buffer` must either be null or point to writable memory of at least `capacity` bytes.
#[no_mangle]
pub unsafe extern "C" fn gamelaucher_transport_ecosystem_contract_json(
    buffer: *mut c_char,
    capacity: usize,
) -> usize {
    let value = serde_json::json!({
        "platforms": FIRST_CLASS_PLATFORMS,
        "capability_states": [
            CapabilityState::Implemented,
            CapabilityState::UnsupportedWithReason,
            CapabilityState::BlockedByEnvironment,
        ],
        "provider_operations": PROVIDER_OPERATIONS,
        "runner_operations": RUNNER_OPERATIONS,
    });
    match serde_json::to_string(&value) {
        Ok(json) => {
            clear_last_error();
            write_string(&json, buffer, capacity)
        }
        Err(error) => {
            set_last_error(error);
            0
        }
    }
}

/// # Safety
///
/// Any incoming C string pointer must be null-terminated and valid for reads for the
/// duration of this call. Any output buffer pointer must either be null or valid for
/// writes of `capacity` bytes. Callers must obey the per-function pointer contract.
#[no_mangle]
pub unsafe extern "C" fn gamelaucher_transport_session_create(
    launch_plan_json: *const c_char,
) -> u64 {
    let result = input_string(launch_plan_json)
        .and_then(|input| {
            serde_json::from_str::<LaunchPlan>(&input).map_err(|error| {
                EngineError::invalid_launch(format!("launch plan JSON decode failed: {error}"))
            })
        })
        .and_then(|plan| {
            plan.validate()?;
            EngineSession::new(plan.session_id)
        });
    match result {
        Ok(session) => {
            let handle = NEXT_SESSION_HANDLE.fetch_add(1, Ordering::Relaxed);
            sessions()
                .lock()
                .expect("engine transport session mutex poisoned")
                .insert(handle, session);
            clear_last_error();
            handle
        }
        Err(error) => {
            set_last_error(&error);
            0
        }
    }
}

#[no_mangle]
pub extern "C" fn gamelaucher_transport_session_start(handle: u64) -> i32 {
    with_session(handle, EngineSession::start)
}

#[no_mangle]
pub extern "C" fn gamelaucher_transport_session_mark_running(handle: u64) -> i32 {
    with_session(handle, EngineSession::mark_running)
}

#[no_mangle]
pub extern "C" fn gamelaucher_transport_session_request_cancel(handle: u64) -> i32 {
    with_session(handle, EngineSession::request_cancel)
}

#[no_mangle]
pub extern "C" fn gamelaucher_transport_session_mark_cancelled(handle: u64) -> i32 {
    with_session(handle, EngineSession::mark_cancelled)
}

#[no_mangle]
pub extern "C" fn gamelaucher_transport_session_complete(handle: u64) -> i32 {
    with_session(handle, EngineSession::complete)
}

#[no_mangle]
pub extern "C" fn gamelaucher_transport_session_mark_timeout(handle: u64, timeout_ms: u64) -> i32 {
    with_session(handle, |session| session.mark_timeout(timeout_ms))
}

/// # Safety
///
/// Any incoming C string pointer must be null-terminated and valid for reads for the
/// duration of this call. Any output buffer pointer must either be null or valid for
/// writes of `capacity` bytes. Callers must obey the per-function pointer contract.
#[no_mangle]
pub unsafe extern "C" fn gamelaucher_transport_session_fail(
    handle: u64,
    message: *const c_char,
) -> i32 {
    let message = match input_string(message) {
        Ok(message) => message,
        Err(error) => {
            set_last_error(error);
            return -1;
        }
    };
    with_session(handle, |session| {
        session.fail(EngineError::platform(message))
    })
}

#[no_mangle]
pub extern "C" fn gamelaucher_transport_session_cleanup_ack(handle: u64) -> i32 {
    with_session(handle, |session| session.cleanup(&mut CleanupAckRuntime))
}

#[no_mangle]
pub extern "C" fn gamelaucher_transport_session_state(handle: u64) -> i32 {
    let guard = sessions()
        .lock()
        .expect("engine transport session mutex poisoned");
    let Some(session) = guard.get(&handle) else {
        set_last_error(format!("unknown engine session handle: {handle}"));
        return -1;
    };
    clear_last_error();
    state_code(session.state())
}

/// # Safety
///
/// Any incoming C string pointer must be null-terminated and valid for reads for the
/// duration of this call. Any output buffer pointer must either be null or valid for
/// writes of `capacity` bytes. Callers must obey the per-function pointer contract.
#[no_mangle]
pub unsafe extern "C" fn gamelaucher_transport_session_snapshot_json(
    handle: u64,
    buffer: *mut c_char,
    capacity: usize,
) -> usize {
    let guard = sessions()
        .lock()
        .expect("engine transport session mutex poisoned");
    let Some(session) = guard.get(&handle) else {
        set_last_error(format!("unknown engine session handle: {handle}"));
        return 0;
    };
    let value = serde_json::json!({
        "session_id": session.id(),
        "state": session.state(),
        "events": session.events(),
    });
    match serde_json::to_string(&value) {
        Ok(json) => {
            clear_last_error();
            write_string(&json, buffer, capacity)
        }
        Err(error) => {
            set_last_error(error);
            0
        }
    }
}

#[no_mangle]
pub extern "C" fn gamelaucher_transport_session_destroy(handle: u64) -> i32 {
    let removed = sessions()
        .lock()
        .expect("engine transport session mutex poisoned")
        .remove(&handle);
    if removed.is_some() {
        clear_last_error();
        0
    } else {
        set_last_error(format!("unknown engine session handle: {handle}"));
        -1
    }
}

/// # Safety
///
/// Any incoming C string pointer must be null-terminated and valid for reads for the
/// duration of this call. Any output buffer pointer must either be null or valid for
/// writes of `capacity` bytes. Callers must obey the per-function pointer contract.
#[no_mangle]
pub unsafe extern "C" fn gamelaucher_transport_last_error(
    buffer: *mut c_char,
    capacity: usize,
) -> usize {
    LAST_ERROR.with(|slot| write_string(&slot.borrow(), buffer, capacity))
}
