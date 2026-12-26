#![cfg(windows)]

//! Runtime Core Audio, DDC/CI and gamma-ramp control owned by one overlay
//! process. State snapshots are captured before the first write and restored
//! when the runtime menu ends or closes.

use std::{
    collections::{HashMap, HashSet},
    ffi::c_void,
    mem::size_of,
    ptr,
};

use windows::{
    Win32::{
        Media::Audio::{
            IAudioSessionControl2, IAudioSessionEnumerator, IAudioSessionManager2,
            IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eMultimedia, eRender,
        },
        System::Com::{
            CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
            CoUninitialize,
        },
    },
    core::{HRESULT, Interface},
};
use windows_sys::Win32::{
    Devices::Display::{
        DestroyPhysicalMonitors, GetMonitorBrightness,
        GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR,
        SetMonitorBrightness, PHYSICAL_MONITOR,
    },
    Foundation::{CloseHandle, HWND},
    Graphics::Gdi::{
        CreateDCW, DeleteDC, GetMonitorInfoW, HMONITOR, MONITORINFO, MONITORINFOEXW,
        MONITOR_DEFAULTTONEAREST, MonitorFromWindow,
    },
    System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    },
    System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    UI::ColorSystem::{GetDeviceGammaRamp, SetDeviceGammaRamp},
};

use crate::runtime_overlay::{
    RuntimeAudioState as AudioState, RuntimeBrightnessState as BrightnessState,
};

const RPC_E_CHANGED_MODE: HRESULT = HRESULT(0x8001_0106_u32 as i32);
const AUDIO_ENDPOINT_NOT_FOUND: HRESULT = HRESULT(0x8007_0490_u32 as i32);
const MINIMUM_GAMMA_BRIGHTNESS: f64 = 0.10;
const MAXIMUM_BRIGHTNESS: f64 = 1.0;

#[derive(Clone, Debug)]
struct AudioRestore {
    process_id: u32,
    volume: f32,
}

#[derive(Clone, Debug)]
struct PhysicalRestore {
    monitor: isize,
    physical_index: u32,
    value: u32,
}

#[derive(Clone, Debug)]
struct GammaRestore {
    device_name: String,
    ramp: Vec<u16>,
}

#[derive(Default)]
pub struct RuntimeMediaControl {
    audio_restore: HashMap<String, AudioRestore>,
    physical_restore: HashMap<String, PhysicalRestore>,
    gamma_restore: HashMap<String, GammaRestore>,
}

impl RuntimeMediaControl {
    pub fn read_audio(&self, process_id: u32) -> Result<AudioState, String> {
        let mut restore = self.audio_restore.clone();
        access_game_audio(process_id, None, &mut restore)
    }

    pub fn set_audio_volume(
        &mut self,
        process_id: u32,
        volume: f64,
    ) -> Result<AudioState, String> {
        access_game_audio(
            process_id,
            Some(volume.clamp(0.0, 1.0)),
            &mut self.audio_restore,
        )
    }

    pub fn read_brightness(&self, game_window: isize) -> Result<BrightnessState, String> {
        let mut physical = self.physical_restore.clone();
        let mut gamma = self.gamma_restore.clone();
        access_game_brightness(game_window, None, &mut physical, &mut gamma)
    }

    pub fn set_brightness(
        &mut self,
        game_window: isize,
        brightness: f64,
    ) -> Result<BrightnessState, String> {
        access_game_brightness(
            game_window,
            Some(brightness.clamp(0.0, 1.0)),
            &mut self.physical_restore,
            &mut self.gamma_restore,
        )
    }

    pub fn restore_all(&mut self) -> Result<(), String> {
        let audio = restore_audio(&mut self.audio_restore);
        let physical = restore_physical_brightness(&mut self.physical_restore);
        let gamma = restore_gamma_brightness(&mut self.gamma_restore);
        audio.and(physical).and(gamma)
    }
}

struct ComApartment {
    initialized: bool,
}

impl ComApartment {
    fn new() -> Result<Self, String> {
        let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if result.is_ok() {
            return Ok(Self { initialized: true });
        }
        if result == RPC_E_CHANGED_MODE {
            return Ok(Self { initialized: false });
        }
        Err(format!("CoInitializeEx failed (HRESULT 0x{:08X})", result.0 as u32))
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.initialized {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

fn hresult_error(operation: &str, error: windows::core::Error) -> String {
    format!("{operation} failed ({error})")
}

fn windows_error(operation: &str, error: u32) -> String {
    format!("{operation} failed (Win32 {error})")
}

fn build_process_tree(root_process_id: u32) -> HashSet<u32> {
    let mut process_ids = HashSet::new();
    if root_process_id == 0 {
        return process_ids;
    }
    process_ids.insert(root_process_id);
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot.is_null() {
        return process_ids;
    }
    let mut relationships: Vec<(u32, u32)> = Vec::new();
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    unsafe {
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                relationships.push((entry.th32ProcessID, entry.th32ParentProcessID));
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
    }
    let mut added = true;
    while added {
        added = false;
        for (child, parent) in &relationships {
            if process_ids.contains(parent) && process_ids.insert(*child) {
                added = true;
            }
        }
    }
    process_ids
}

fn session_identifier(control: &IAudioSessionControl2, fallback: String) -> String {
    unsafe {
        match control.GetSessionInstanceIdentifier() {
            Ok(identifier) if !identifier.is_null() => {
                let text = identifier.to_string().unwrap_or(fallback);
                CoTaskMemFree(Some(identifier.0.cast()));
                text
            }
            _ => fallback,
        }
    }
}

fn enumerate_audio_sessions() -> Result<Vec<(String, u32, ISimpleAudioVolume)>, String> {
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(|error| hresult_error("Create MMDeviceEnumerator", error))?;
    let endpoint = match unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia) } {
        Ok(endpoint) => endpoint,
        Err(error) if error.code() == AUDIO_ENDPOINT_NOT_FOUND => return Ok(Vec::new()),
        Err(error) => return Err(hresult_error("GetDefaultAudioEndpoint", error)),
    };
    let manager: IAudioSessionManager2 = unsafe { endpoint.Activate(CLSCTX_ALL, None) }
        .map_err(|error| hresult_error("Activate IAudioSessionManager2", error))?;
    let sessions: IAudioSessionEnumerator = unsafe { manager.GetSessionEnumerator() }
        .map_err(|error| hresult_error("GetSessionEnumerator", error))?;
    let count = unsafe { sessions.GetCount() }
        .map_err(|error| hresult_error("IAudioSessionEnumerator::GetCount", error))?;
    let mut result = Vec::with_capacity(count.max(0) as usize);
    for index in 0..count {
        let Ok(control) = (unsafe { sessions.GetSession(index) }) else {
            continue;
        };
        let Ok(control2) = control.cast::<IAudioSessionControl2>() else {
            continue;
        };
        let Ok(session_process_id) = (unsafe { control2.GetProcessId() }) else {
            continue;
        };
        if session_process_id == 0 {
            continue;
        }
        let Ok(volume) = control.cast::<ISimpleAudioVolume>() else {
            continue;
        };
        let fallback = format!("pid:{session_process_id}:{index}");
        let instance_id = session_identifier(&control2, fallback);
        result.push((instance_id, session_process_id, volume));
    }
    Ok(result)
}

fn access_game_audio(
    process_id: u32,
    requested_volume: Option<f64>,
    restore: &mut HashMap<String, AudioRestore>,
) -> Result<AudioState, String> {
    let _com = ComApartment::new()?;
    let process_ids = build_process_tree(process_id);
    let sessions = enumerate_audio_sessions()?;
    let mut volume_sum = 0.0_f64;
    let mut any_muted = false;
    let mut first_process_id = 0_u32;
    let mut matching_count = 0_i32;
    for (instance_id, session_process_id, volume) in sessions {
        if !process_ids.contains(&session_process_id) {
            continue;
        }
        let mut current_volume = unsafe { volume.GetMasterVolume() }
            .map_err(|error| hresult_error("ISimpleAudioVolume::GetMasterVolume", error))?;
        let current_muted = unsafe { volume.GetMute() }
            .map_err(|error| hresult_error("ISimpleAudioVolume::GetMute", error))?;
        if let Some(requested) = requested_volume {
            restore.entry(instance_id).or_insert(AudioRestore {
                process_id: session_process_id,
                volume: current_volume,
            });
            unsafe { volume.SetMasterVolume(requested as f32, ptr::null()) }
                .map_err(|error| hresult_error("ISimpleAudioVolume::SetMasterVolume", error))?;
            current_volume = unsafe { volume.GetMasterVolume() }
                .map_err(|error| hresult_error("Read back game audio volume", error))?;
        }
        if first_process_id == 0 {
            first_process_id = session_process_id;
        }
        volume_sum += f64::from(current_volume);
        any_muted |= current_muted.as_bool();
        matching_count += 1;
    }
    let mut state = AudioState::default();
    if matching_count == 0 {
        state.reason = "The game has not created a Core Audio session yet".into();
        return Ok(state);
    }
    state.available = true;
    state.process_id = first_process_id;
    state.session_count = matching_count;
    state.volume = (volume_sum / f64::from(matching_count)).clamp(0.0, 1.0);
    state.muted = any_muted;
    state.restorable = restore
        .values()
        .any(|entry| process_ids.contains(&entry.process_id));
    Ok(state)
}

fn restore_audio(restore: &mut HashMap<String, AudioRestore>) -> Result<(), String> {
    if restore.is_empty() {
        return Ok(());
    }
    let _com = ComApartment::new()?;
    let sessions = enumerate_audio_sessions()?;
    for (instance_id, session_process_id, volume) in sessions {
        let matched_key = if restore.contains_key(&instance_id) {
            Some(instance_id)
        } else {
            restore
                .iter()
                .find(|(_, entry)| entry.process_id == session_process_id)
                .map(|(key, _)| key.clone())
        };
        let Some(matched_key) = matched_key else {
            continue;
        };
        let Some(original) = restore.get(&matched_key) else {
            continue;
        };
        let original_volume = original.volume;
        unsafe { volume.SetMasterVolume(original_volume, ptr::null()) }
            .map_err(|error| hresult_error("Restore Core Audio session volume", error))?;
        let restored_volume = unsafe { volume.GetMasterVolume() }
            .map_err(|error| hresult_error("Read back restored Core Audio volume", error))?;
        if (restored_volume - original_volume).abs() > 0.01 {
            return Err(format!(
                "Restore Core Audio session volume readback mismatch: expected {original_volume:.3}, got {restored_volume:.3}"
            ));
        }
        restore.remove(&matched_key);
    }
    let live_unmatched: Vec<String> = restore
        .iter()
        .filter(|(_, entry)| {
            unsafe {
                let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.process_id);
                if process.is_null() {
                    false
                } else {
                    CloseHandle(process);
                    true
                }
            }
        })
        .map(|(key, _)| key.clone())
        .collect();
    if !live_unmatched.is_empty() {
        return Err(format!(
            "无法恢复 {} 个仍在运行的 Core Audio 会话",
            live_unmatched.len()
        ));
    }
    restore.clear();
    Ok(())
}

struct PhysicalMonitors(Vec<PHYSICAL_MONITOR>);

impl PhysicalMonitors {
    fn enumerate(monitor: HMONITOR) -> Result<Self, String> {
        let mut count = 0_u32;
        if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count) } == 0 {
            return Err(windows_error(
                "GetNumberOfPhysicalMonitorsFromHMONITOR",
                unsafe { windows::Win32::Foundation::GetLastError() }.0,
            ));
        }
        if count == 0 {
            return Ok(Self(Vec::new()));
        }
        let mut monitors = vec![PHYSICAL_MONITOR::default(); count as usize];
        if unsafe { GetPhysicalMonitorsFromHMONITOR(monitor, count, monitors.as_mut_ptr()) } == 0 {
            return Err(windows_error(
                "GetPhysicalMonitorsFromHMONITOR",
                unsafe { windows::Win32::Foundation::GetLastError() }.0,
            ));
        }
        Ok(Self(monitors))
    }
}

impl Drop for PhysicalMonitors {
    fn drop(&mut self) {
        if !self.0.is_empty() {
            unsafe {
                DestroyPhysicalMonitors(self.0.len() as u32, self.0.as_ptr());
            }
        }
    }
}

fn monitor_device_name(monitor: HMONITOR) -> Result<String, String> {
    let mut info: MONITORINFOEXW = unsafe { std::mem::zeroed() };
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(monitor, &mut info as *mut _ as *mut MONITORINFO) } == 0 {
        return Err(windows_error(
            "GetMonitorInfoW",
            unsafe { windows::Win32::Foundation::GetLastError() }.0,
        ));
    }
    let length = info
        .szDevice
        .iter()
        .position(|&value| value == 0)
        .unwrap_or(info.szDevice.len());
    Ok(String::from_utf16_lossy(&info.szDevice[..length]))
}

fn physical_restore_key(device_name: &str, physical_index: u32) -> String {
    format!("{device_name}#physical:{physical_index}")
}

fn try_access_physical_brightness(
    monitor: HMONITOR,
    device_name: &str,
    requested_brightness: Option<f64>,
    restore: &mut HashMap<String, PhysicalRestore>,
) -> Result<Option<BrightnessState>, String> {
    let Ok(monitors) = PhysicalMonitors::enumerate(monitor) else {
        return Ok(None);
    };
    for (index, physical) in monitors.0.iter().enumerate() {
        let mut minimum = 0_u32;
        let mut current = 0_u32;
        let mut maximum = 0_u32;
        if unsafe {
            GetMonitorBrightness(
                physical.hPhysicalMonitor,
                &mut minimum,
                &mut current,
                &mut maximum,
            )
        } == 0
            || maximum <= minimum
        {
            continue;
        }
        let restore_key = physical_restore_key(device_name, index as u32);
        if let Some(requested_brightness) = requested_brightness {
            restore.entry(restore_key.clone()).or_insert(PhysicalRestore {
                monitor: monitor as isize,
                physical_index: index as u32,
                value: current,
            });
            let normalized = requested_brightness.clamp(0.0, MAXIMUM_BRIGHTNESS);
            let requested = minimum
                + (normalized * f64::from(maximum - minimum)).round() as u32;
            if unsafe { SetMonitorBrightness(physical.hPhysicalMonitor, requested) } == 0 {
                return Err(windows_error(
                    "SetMonitorBrightness",
                    unsafe { windows::Win32::Foundation::GetLastError() }.0,
                ));
            }
            if unsafe {
                GetMonitorBrightness(
                    physical.hPhysicalMonitor,
                    &mut minimum,
                    &mut current,
                    &mut maximum,
                )
            } == 0
                || maximum <= minimum
            {
                return Err(windows_error(
                    "Read back monitor brightness",
                    unsafe { windows::Win32::Foundation::GetLastError() }.0,
                ));
            }
        }
        let mut state = BrightnessState::default();
        state.available = true;
        state.backend = "physical-monitor-ddc-ci".into();
        state.monitor_device = device_name.to_owned();
        state.minimum = 0.0;
        state.maximum = 1.0;
        state.brightness =
            (f64::from(current - minimum) / f64::from(maximum - minimum)).clamp(0.0, 1.0);
        state.restorable = restore.contains_key(&restore_key);
        return Ok(Some(state));
    }
    Ok(None)
}

fn gamma_ramp_brightness(ramp: &[u16]) -> f64 {
    let endpoint_sum =
        f64::from(ramp[255]) + f64::from(ramp[256 + 255]) + f64::from(ramp[512 + 255]);
    (endpoint_sum / (3.0 * 65535.0)).clamp(0.0, 1.0)
}

fn create_monitor_dc(device_name: &str) -> Result<windows_sys::Win32::Graphics::Gdi::HDC, String> {
    let driver: Vec<u16> = "DISPLAY".encode_utf16().chain(Some(0)).collect();
    let device: Vec<u16> = device_name.encode_utf16().chain(Some(0)).collect();
    let dc = unsafe { CreateDCW(driver.as_ptr(), device.as_ptr(), ptr::null(), ptr::null()) };
    if dc.is_null() {
        Err(windows_error(
            "CreateDC for current monitor",
            unsafe { windows::Win32::Foundation::GetLastError() }.0,
        ))
    } else {
        Ok(dc)
    }
}

fn access_gamma_brightness(
    device_name: &str,
    requested_brightness: Option<f64>,
    restore: &mut HashMap<String, GammaRestore>,
) -> Result<BrightnessState, String> {
    let dc = create_monitor_dc(device_name)?;
    let mut current = vec![0_u16; 3 * 256];
    if unsafe { GetDeviceGammaRamp(dc, current.as_mut_ptr().cast::<c_void>()) } == 0 {
        let error = unsafe { windows::Win32::Foundation::GetLastError() }.0;
        unsafe {
            DeleteDC(dc);
        }
        return Err(windows_error("GetDeviceGammaRamp", error));
    }
    if let Some(requested_brightness) = requested_brightness {
        let original = restore
            .entry(device_name.to_owned())
            .or_insert_with(|| GammaRestore {
                device_name: device_name.to_owned(),
                ramp: current.clone(),
            });
        let original_brightness = gamma_ramp_brightness(&original.ramp).max(MINIMUM_GAMMA_BRIGHTNESS);
        let requested = requested_brightness.clamp(MINIMUM_GAMMA_BRIGHTNESS, MAXIMUM_BRIGHTNESS);
        let scale = requested / original_brightness;
        let mut adjusted = vec![0_u16; original.ramp.len()];
        for (target, source) in adjusted.iter_mut().zip(&original.ramp) {
            *target = (f64::from(*source) * scale).round().clamp(0.0, 65535.0) as u16;
        }
        if unsafe { SetDeviceGammaRamp(dc, adjusted.as_ptr().cast::<c_void>()) } == 0 {
            let error = unsafe { windows::Win32::Foundation::GetLastError() }.0;
            unsafe {
                DeleteDC(dc);
            }
            return Err(windows_error("SetDeviceGammaRamp", error));
        }
        if unsafe { GetDeviceGammaRamp(dc, current.as_mut_ptr().cast::<c_void>()) } == 0 {
            let error = unsafe { windows::Win32::Foundation::GetLastError() }.0;
            unsafe {
                DeleteDC(dc);
            }
            return Err(windows_error("Read back monitor gamma ramp", error));
        }
    }
    unsafe {
        DeleteDC(dc);
    }
    let mut state = BrightnessState::default();
    state.available = true;
    state.backend = "monitor-gamma-ramp".into();
    state.monitor_device = device_name.to_owned();
    state.minimum = MINIMUM_GAMMA_BRIGHTNESS;
    state.maximum = MAXIMUM_BRIGHTNESS;
    state.brightness = gamma_ramp_brightness(&current)
        .clamp(MINIMUM_GAMMA_BRIGHTNESS, MAXIMUM_BRIGHTNESS);
    state.restorable = restore.contains_key(device_name);
    Ok(state)
}

fn access_game_brightness(
    game_window: isize,
    requested_brightness: Option<f64>,
    physical_restore: &mut HashMap<String, PhysicalRestore>,
    gamma_restore: &mut HashMap<String, GammaRestore>,
) -> Result<BrightnessState, String> {
    if game_window == 0 {
        let mut state = BrightnessState::default();
        state.reason = "No visible game window was found for monitor control".into();
        return Ok(state);
    }
    let monitor = unsafe { MonitorFromWindow(game_window as HWND, MONITOR_DEFAULTTONEAREST) };
    if monitor.is_null() {
        let mut state = BrightnessState::default();
        state.reason = "Windows could not resolve the game monitor".into();
        return Ok(state);
    }
    let device_name = monitor_device_name(monitor)?;
    if let Some(state) = try_access_physical_brightness(
        monitor,
        &device_name,
        requested_brightness,
        physical_restore,
    )? {
        return Ok(state);
    }
    access_gamma_brightness(&device_name, requested_brightness, gamma_restore)
}

fn restore_physical_brightness(
    restore: &mut HashMap<String, PhysicalRestore>,
) -> Result<(), String> {
    for entry in restore.values() {
        let monitors = PhysicalMonitors::enumerate(entry.monitor as HMONITOR)?;
        let Some(physical) = monitors.0.get(entry.physical_index as usize) else {
            return Err("The physical monitor changed before brightness restoration".into());
        };
        if unsafe { SetMonitorBrightness(physical.hPhysicalMonitor, entry.value) } == 0 {
            return Err(windows_error(
                "Restore physical monitor brightness",
                unsafe { windows::Win32::Foundation::GetLastError() }.0,
            ));
        }
    }
    restore.clear();
    Ok(())
}

fn restore_gamma_brightness(restore: &mut HashMap<String, GammaRestore>) -> Result<(), String> {
    for entry in restore.values() {
        let dc = create_monitor_dc(&entry.device_name)?;
        let restored = unsafe { SetDeviceGammaRamp(dc, entry.ramp.as_ptr().cast::<c_void>()) } != 0;
        let error = unsafe { windows::Win32::Foundation::GetLastError() }.0;
        unsafe {
            DeleteDC(dc);
        }
        if !restored {
            return Err(windows_error("Restore monitor gamma ramp", error));
        }
    }
    restore.clear();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gamma_brightness_uses_white_endpoints() {
        let mut ramp = vec![0_u16; 3 * 256];
        for channel in 0..3 {
            ramp[channel * 256 + 255] = 65_535;
        }
        assert!((gamma_ramp_brightness(&ramp) - 1.0).abs() < 1e-9);
        ramp[255] = 0;
        ramp[256 + 255] = 0;
        ramp[512 + 255] = 0;
        assert_eq!(gamma_ramp_brightness(&ramp), 0.0);
    }

    #[test]
    fn physical_restore_keys_include_device_and_index() {
        assert_eq!(
            physical_restore_key(r"\\.\DISPLAY1", 2),
            r"\\.\DISPLAY1#physical:2"
        );
    }
}
