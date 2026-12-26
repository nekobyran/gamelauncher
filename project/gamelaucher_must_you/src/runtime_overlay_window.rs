//! Own-process Win32 layered window for the game runtime overlay.
//!
//! The game launcher starts this same executable with
//! `--gamelaucher-runtime-overlay`. This module owns the transparent topmost
//! window, per-pixel alpha presentation, pointer input, dragging, focus and
//! fullscreen actions while reusing RustUI views and CPU rendering.

use std::{
    cell::RefCell,
    ffi::c_void,
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc::{self, TryRecvError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use rustui::{
    core::{Command as UiCommand, Input, Phase, Size, UiTree},
    material::{self, Theme, measure_styled},
    render::{CpuRenderer, Scene},
};

use crate::runtime_overlay::{
    OVERLAY_MODE_FLAG, RuntimeOverlayAction, RuntimeOverlayInfo, RuntimeOverlayMetrics,
    RuntimeOverlayState, RuntimeTranslationRegion, RuntimeTranslationResult,
};
use crate::screen_translation::{TranslationOutcome, translate_screen_rgba};

pub use crate::runtime_overlay_launch::{parse_overlay_info, spawn_runtime_overlay};

#[cfg(not(windows))]
pub fn run_runtime_overlay(_info: RuntimeOverlayInfo) -> Result<(), String> {
    Err("运行悬浮层仅支持 Windows".into())
}

#[cfg(windows)]
pub fn run_runtime_overlay(info: RuntimeOverlayInfo) -> Result<(), String> {
    win32::run(info)
}

#[cfg(windows)]
mod win32 {
    use super::*;
    use crate::{
        runtime_media_control::RuntimeMediaControl,
        runtime_overlay::{virtual_keys_for_action, virtual_keys_from_command},
        virtual_control_macro_runtime::{execute_macro, spawn_cancel_token},
        virtual_controls::{VirtualControlElementType, VirtualControlMacro},
        windows_runtime_targets::terminate_process_tree,
    };
    thread_local! {
        static ACTIVE: RefCell<Option<OverlayWindow>> = const { RefCell::new(None) };
        static TRANSLATION_ACTIVE: RefCell<Option<TranslationOverlayState>> =
            const { RefCell::new(None) };
    }
    use std::{
        collections::HashMap,
        mem::size_of,
        os::windows::ffi::OsStringExt,
        ptr,
        sync::{
            Arc, Once,
            atomic::{AtomicU32, Ordering},
        },
        thread::{self, JoinHandle},
    };
    use rustui::core::Bounds;
    use windows_sys::Win32::{
        Foundation::{
            CloseHandle, ERROR_SUCCESS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, SIZE,
            SetLastError, WPARAM,
        },
        Graphics::Dwm::DwmFlush,
        Graphics::Gdi::{
            AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
            BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDIBSection, CreateFontW,
            CreateSolidBrush, DIB_RGB_COLORS, DT_CENTER, DT_END_ELLIPSIS, DT_NOPREFIX, DT_VCENTER,
            DT_WORDBREAK, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, FrameRect,
            GetDC, GetMonitorInfoW, InvalidateRect, MapWindowPoints, MONITORINFO, MONITOR_DEFAULTTONEAREST,
            MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint, MonitorFromWindow, PAINTSTRUCT, ReleaseDC,
            SRCCOPY, SelectObject, SetBkMode, SetTextColor, TRANSPARENT, BeginPaint,
        },
        System::{
            Com::CoTaskMemFree,
            LibraryLoader::GetModuleHandleW,
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            Threading::{
                ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetProcessTimes,
                GetProcessWorkingSetSize, HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS,
                NORMAL_PRIORITY_CLASS, OpenProcess, PROCESS_QUERY_INFORMATION,
                PROCESS_SET_INFORMATION, PROCESS_VM_READ, SetPriorityClass,
            },
        },
        UI::{
            HiDpi::{GetDpiForSystem, GetDpiForWindow},
            Input::KeyboardAndMouse::{
                GetCapture, INPUT, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP,
                MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEINPUT,
                ReleaseCapture, SendInput, SetCapture,
            },
            WindowsAndMessaging::{
                CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow,
                DispatchMessageW, GWLP_HWNDPARENT, GWL_EXSTYLE, GWL_STYLE, GetClientRect,
                GetCursorPos, GetMessageW, GetWindowLongPtrW, GetWindowPlacement, GetWindowRect,
                HTTRANSPARENT,
                HWND_TOP, HWND_TOPMOST, IsIconic, IsWindow, IsWindowVisible, KillTimer,
                LWA_COLORKEY, MA_NOACTIVATE, MSG, PostQuitMessage,
                RegisterClassExW, SW_MAXIMIZE, SW_RESTORE, SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE,
                SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
                SWP_SHOWWINDOW, SetCursorPos, SetForegroundWindow, SetLayeredWindowAttributes,
                SetProcessDPIAware, SetTimer, SetWindowLongPtrW, SetWindowPlacement, SetWindowPos,
                ShowWindow, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow, WINDOWPLACEMENT,
                WM_ACTIVATE, WM_CAPTURECHANGED, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND,
                WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
                WM_NCCREATE, WM_NCHITTEST, WM_MOUSEACTIVATE, WM_PAINT, WM_TIMER, WNDCLASSEXW,
                WS_CAPTION,
                WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
                WS_EX_TRANSPARENT, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
                WS_THICKFRAME,
            },
            Shell::{FOLDERID_Pictures, SHGetKnownFolderPath},
        },
    };

    const TIMER_ID: usize = 1;
    const MENU_ANIMATION_TIMER_ID: usize = 2;
    const TRANSLATION_TIMER_ID: usize = 1;
    const TRANSLATION_FOLLOW_INTERVAL_MS: u32 = 80;
    const OVERLAY_MARGIN: i32 = 8;
    const WM_MOUSELEAVE: u32 = 0x0000_02A3;
    const CLASS_NAME: &[u16] = &[
        b'M' as u16, b'u' as u16, b's' as u16, b't' as u16, b'Y' as u16, b'o' as u16,
        b'u' as u16, b'R' as u16, b'u' as u16, b'n' as u16, b't' as u16, b'i' as u16,
        b'm' as u16, b'e' as u16, b'O' as u16, b'v' as u16, b'e' as u16, b'r' as u16,
        b'l' as u16, b'a' as u16, b'y' as u16, 0,
    ];
    const TRANSLATION_CLASS_NAME: &[u16] = &[
        b'G' as u16, b'a' as u16, b'm' as u16, b'e' as u16, b'L' as u16, b'a' as u16,
        b'u' as u16, b'c' as u16, b'h' as u16, b'e' as u16, b'r' as u16, b'S' as u16,
        b'c' as u16, b'r' as u16, b'e' as u16, b'e' as u16, b'n' as u16, b'T' as u16,
        b'r' as u16, b'a' as u16, b'n' as u16, b's' as u16, b'l' as u16, b'a' as u16,
        b't' as u16, b'i' as u16, b'o' as u16, b'n' as u16, b'O' as u16, b'v' as u16,
        b'e' as u16, b'r' as u16, b'l' as u16, b'a' as u16, b'y' as u16, 0,
    ];
    const TRANSPARENT_KEY: u32 = 0x00FF_00FF;

    static CLASS_REGISTERED: Once = Once::new();
    static CLASS_REGISTRATION_ERROR: AtomicU32 = AtomicU32::new(0);
    static TRANSLATION_CLASS_REGISTERED: Once = Once::new();
    static TRANSLATION_CLASS_ERROR: AtomicU32 = AtomicU32::new(0);
    type TranslationReceiver =
        mpsc::Receiver<Result<(String, TranslationOutcome), String>>;

    struct DragState {
        start_screen: POINT,
        start_x: i32,
        start_y: i32,
        logical_x: f32,
        logical_y: f32,
        moved: bool,
    }

    struct FullscreenRestore {
        hwnd: HWND,
        style: isize,
        ex_style: isize,
        placement: WINDOWPLACEMENT,
        rect: RECT,
    }

    enum PointerGesture {
        Touchpad {
            last_x: f32,
            last_y: f32,
        },
        VirtualButton {
            bounds: Bounds,
            keys: Vec<i32>,
            macro_action: Option<(String, VirtualControlMacro)>,
        },
        MediaSlider {
            key: String,
        },
    }

    struct MacroHandle {
        token: u64,
        cancel: Arc<std::sync::atomic::AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    enum MacroEvent {
        Finished { element_id: String, token: u64 },
    }

    struct TranslationOverlayState {
        window: HWND,
        game_window: HWND,
        regions: Vec<RuntimeTranslationRegion>,
        suspended: bool,
    }

    struct OverlayWindow {
        info: RuntimeOverlayInfo,
        state: RuntimeOverlayState,
        hwnd: HWND,
        tree: UiTree,
        theme: Theme,
        renderer: CpuRenderer,
        pixels: Vec<u8>,
        width: u32,
        height: u32,
        scale: f64,
        frame: u64,
        drag: Option<DragState>,
        fullscreen: Option<FullscreenRestore>,
        previous_cpu: Option<(Instant, u64)>,
        media_control: RuntimeMediaControl,
        active_process_id: Arc<AtomicU32>,
        original_fullscreen_client_areas: HashMap<isize, i64>,
        auto_fullscreen_deadline: Instant,
        auto_fullscreen_stable_window: Option<HWND>,
        auto_fullscreen_confirmations: u8,
        auto_fullscreen_done: bool,
        auto_fullscreen_cancelled: bool,
        pointer_gesture: Option<PointerGesture>,
        macro_sender: mpsc::Sender<MacroEvent>,
        macro_receiver: mpsc::Receiver<MacroEvent>,
        macro_handles: HashMap<String, MacroHandle>,
        next_macro_token: u64,
        translation_receiver: Option<TranslationReceiver>,
        last_translation_hash: Option<String>,
        last_translation_result: Option<RuntimeTranslationResult>,
        auto_translate_last_at: Instant,
        menu_animation_last: Instant,
        menu_animation_active: bool,
    }

    pub fn run(info: RuntimeOverlayInfo) -> Result<(), String> {
        unsafe {
            let _ = SetProcessDPIAware();
        }
        let mut state = RuntimeOverlayState::load(info.clone());
        let media_control = RuntimeMediaControl::default();
        refresh_media_state(&mut state, &media_control, &info);
        let dpi = unsafe { GetDpiForSystem() }.max(96);
        let scale = f64::from(dpi) / 96.0;
        let (logical_width, logical_height) = state.logical_size();
        let width = (logical_width as f64 * scale).round().max(1.0) as i32;
        let height = (logical_height as f64 * scale).round().max(1.0) as i32;
        let (x, y) = initial_position(&state, width, height, dpi, scale);
        let hwnd = unsafe { create_overlay_window(&info.title, x, y, width, height) }
            .ok_or_else(|| {
                let registration = CLASS_REGISTRATION_ERROR.load(Ordering::SeqCst);
                if registration != 0 {
                    format!("RegisterClassExW failed: {registration}")
                } else {
                    format!("CreateWindowExW failed: {}", unsafe { GetLastError() })
                }
            })?;
        let (macro_sender, macro_receiver) = mpsc::channel();
        let auto_fullscreen_enabled = info.auto_fullscreen_enabled;
        let active_process_id = Arc::new(AtomicU32::new(runtime_process_id(&info)));
        let mut window = OverlayWindow {
            info,
            state,
            hwnd,
            tree: UiTree::default(),
            theme: Theme::new(crate::state::AppSettings::default().theme_config()),
            renderer: CpuRenderer::new().with_windows_ui_fonts(),
            pixels: Vec::new(),
            width: width as u32,
            height: height as u32,
            scale,
            frame: 0,
            drag: None,
            fullscreen: None,
            previous_cpu: None,
            media_control,
            active_process_id,
            original_fullscreen_client_areas: HashMap::new(),
            auto_fullscreen_deadline: Instant::now() + Duration::from_secs(30),
            auto_fullscreen_stable_window: None,
            auto_fullscreen_confirmations: 0,
            auto_fullscreen_done: !auto_fullscreen_enabled,
            auto_fullscreen_cancelled: false,
            pointer_gesture: None,
            macro_sender,
            macro_receiver,
            macro_handles: HashMap::new(),
            next_macro_token: 1,
            translation_receiver: None,
            last_translation_hash: None,
            last_translation_result: None,
            auto_translate_last_at: Instant::now(),
            menu_animation_last: Instant::now(),
            menu_animation_active: false,
        };
        window.rebuild()?;
        unsafe {
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        start_graphics_pipeline(&hwnd, &mut window);
        ACTIVE.with(|active| {
            *active.borrow_mut() = Some(window);
        });
        unsafe {
            let hwnd = ACTIVE.with(|active| active.borrow().as_ref().map(|window| window.hwnd));
            if let Some(hwnd) = hwnd {
                let _ = windows_sys::Win32::UI::WindowsAndMessaging::SetTimer(
                    hwnd,
                    TIMER_ID,
                    250,
                    None,
                );
            }
            let mut message = MSG::default();
            while GetMessageW(&mut message, ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        ACTIVE.with(|active| {
            if let Some(mut window) = active.borrow_mut().take() {
                window.shutdown();
            }
        });
        Ok(())
    }

    fn start_graphics_pipeline(hwnd: &HWND, window: &mut OverlayWindow) {
        let settings = &window.state.settings;
        if !crate::graphics_pipeline::is_enabled(
            &settings.upscale_mode,
            &settings.frame_interpolation_mode,
        ) {
            return;
        }
        let process_id = window.active_process_id.load(Ordering::SeqCst);
        let sharpness =
            (settings.upscale_sharpness_percent.clamp(0, 100) as f32 / 100.0).clamp(0.0, 1.0);
        match crate::graphics_pipeline::start(
            *hwnd as isize,
            process_id,
            &settings.upscale_mode,
            &settings.frame_interpolation_mode,
            sharpness,
            window.info.graphics_evidence_sampling,
        ) {
            Ok(state) => {
                window.state.graphics_pipeline = Some(state);
            }
            Err(error) => {
                window
                    .state
                    .set_error(format!("图形处理管线启动失败：{error}"));
            }
        }
    }

    fn initial_position(
        state: &RuntimeOverlayState,
        width: i32,
        height: i32,
        _dpi: u32,
        scale: f64,
    ) -> (i32, i32) {
        let margin = ((OVERLAY_MARGIN as f64) * scale).round() as i32;
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..MONITORINFO::default()
        };
        unsafe {
            let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let _ = GetMonitorInfoW(monitor, &mut info);
        }
        let x = if state.settings.runtime_menu_dock_side == "left" {
            info.rcWork.left + margin
        } else {
            info.rcWork.right - width - margin
        };
        (x, info.rcWork.top + margin)
    }

    unsafe fn create_overlay_window(
        title: &str,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> Option<HWND> {
        let module = unsafe { GetModuleHandleW(ptr::null()) };
        CLASS_REGISTERED.call_once(|| {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(window_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: module,
                hIcon: ptr::null_mut(),
                hCursor: unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::LoadCursorW(
                        ptr::null_mut(),
                        windows_sys::Win32::UI::WindowsAndMessaging::IDC_ARROW,
                    )
                },
                hbrBackground: ptr::null_mut(),
                lpszMenuName: ptr::null(),
                lpszClassName: CLASS_NAME.as_ptr(),
                hIconSm: ptr::null_mut(),
            };
            unsafe {
                if RegisterClassExW(&class) == 0 {
                    let error = GetLastError();
                    if error != 1410 {
                        CLASS_REGISTRATION_ERROR.store(error, Ordering::SeqCst);
                    }
                }
            }
        });
        let registration_error = CLASS_REGISTRATION_ERROR.load(Ordering::SeqCst);
        if registration_error != 0 {
            return None;
        }
        let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
        let ex_style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        unsafe {
            let hwnd = CreateWindowExW(
                ex_style,
                CLASS_NAME.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                x,
                y,
                width,
                height,
                ptr::null_mut(),
                ptr::null_mut(),
                module,
                ptr::null(),
            );
            (!hwnd.is_null()).then_some(hwnd)
        }
    }

    fn rgb_color(red: u8, green: u8, blue: u8) -> u32 {
        u32::from(red) | (u32::from(green) << 8) | (u32::from(blue) << 16)
    }

    fn clamp_unit(value: f64) -> f64 {
        if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    fn ensure_translation_window() -> Result<HWND, String> {
        let existing = TRANSLATION_ACTIVE.with(|active| {
            active
                .borrow()
                .as_ref()
                .map(|state| state.window)
                .filter(|window| unsafe { IsWindow(*window) } != 0)
        });
        if let Some(window) = existing {
            return Ok(window);
        }
        TRANSLATION_ACTIVE.with(|active| {
            *active.borrow_mut() = None;
        });
        let module = unsafe { GetModuleHandleW(ptr::null()) };
        TRANSLATION_CLASS_REGISTERED.call_once(|| {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(translation_window_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: module,
                hIcon: ptr::null_mut(),
                hCursor: ptr::null_mut(),
                hbrBackground: ptr::null_mut(),
                lpszMenuName: ptr::null(),
                lpszClassName: TRANSLATION_CLASS_NAME.as_ptr(),
                hIconSm: ptr::null_mut(),
            };
            unsafe {
                if RegisterClassExW(&class) == 0 {
                    let error = GetLastError();
                    if error != 1410 {
                        TRANSLATION_CLASS_ERROR.store(error, Ordering::SeqCst);
                    }
                }
            }
        });
        let registration = TRANSLATION_CLASS_ERROR.load(Ordering::SeqCst);
        if registration != 0 {
            return Err(format!(
                "无法注册屏幕翻译覆盖层窗口类：{registration}"
            ));
        }
        let window = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                TRANSLATION_CLASS_NAME.as_ptr(),
                ptr::null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                ptr::null_mut(),
                ptr::null_mut(),
                module,
                ptr::null(),
            )
        };
        if window.is_null() {
            return Err(format!(
                "无法创建屏幕翻译覆盖层窗口：{}",
                unsafe { GetLastError() }
            ));
        }
        unsafe {
            SetLayeredWindowAttributes(window, TRANSPARENT_KEY, 0, LWA_COLORKEY);
            let _ = windows_sys::Win32::UI::WindowsAndMessaging::SetTimer(
                window,
                TRANSLATION_TIMER_ID,
                TRANSLATION_FOLLOW_INTERVAL_MS,
                None,
            );
        }
        Ok(window)
    }

    fn sync_translation_state_bounds(state: &TranslationOverlayState) {
        if state.suspended
            || state.regions.is_empty()
            || state.game_window.is_null()
            || unsafe { IsWindow(state.game_window) } == 0
            || unsafe { IsWindowVisible(state.game_window) } == 0
            || unsafe { IsIconic(state.game_window) } != 0
        {
            unsafe {
                ShowWindow(state.window, SW_HIDE);
            }
            return;
        }
        let mut bounds = RECT::default();
        if unsafe { GetWindowRect(state.game_window, &mut bounds) } == 0
            || bounds.right <= bounds.left
            || bounds.bottom <= bounds.top
        {
            unsafe {
                ShowWindow(state.window, SW_HIDE);
            }
            return;
        }
        unsafe {
            SetWindowLongPtrW(
                state.window,
                GWLP_HWNDPARENT,
                state.game_window as isize,
            );
            SetWindowPos(
                state.window,
                HWND_TOPMOST,
                bounds.left,
                bounds.top,
                bounds.right - bounds.left,
                bounds.bottom - bounds.top,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            InvalidateRect(state.window, ptr::null(), 0);
        }
    }

    fn sync_translation_bounds() {
        TRANSLATION_ACTIVE.with(|active| {
            if let Some(state) = active.borrow().as_ref() {
                sync_translation_state_bounds(state);
            }
        });
    }

    fn clear_translation_regions() {
        TRANSLATION_ACTIVE.with(|active| {
            if let Some(state) = active.borrow_mut().as_mut() {
                state.regions.clear();
                state.game_window = ptr::null_mut();
                unsafe {
                    ShowWindow(state.window, SW_HIDE);
                    InvalidateRect(state.window, ptr::null(), 0);
                }
            }
        });
    }

    fn suspend_translation_overlay() {
        TRANSLATION_ACTIVE.with(|active| {
            if let Some(state) = active.borrow_mut().as_mut() {
                state.suspended = true;
                unsafe {
                    ShowWindow(state.window, SW_HIDE);
                }
            }
        });
    }

    fn resume_translation_overlay() {
        TRANSLATION_ACTIVE.with(|active| {
            if let Some(state) = active.borrow_mut().as_mut() {
                state.suspended = false;
            }
        });
        sync_translation_bounds();
    }

    fn shutdown_translation_overlay() {
        let state = TRANSLATION_ACTIVE.with(|active| active.borrow_mut().take());
        if let Some(state) = state {
            unsafe {
                DestroyWindow(state.window);
            }
        }
    }

    fn show_translation_regions(
        game_window: HWND,
        result: &RuntimeTranslationResult,
        replace_text_regions_enabled: bool,
        max_overlay_regions: i32,
    ) -> Result<(), String> {
        if !replace_text_regions_enabled {
            clear_translation_regions();
            return Ok(());
        }
        let mut regions = Vec::new();
        for region in result
            .regions
            .iter()
            .filter(|region| {
                matches!(
                    region.coordinate_source.as_str(),
                    "local-ocr" | "provider-bbox"
                ) && !region.source_text.is_empty()
                    && !region.translated_text.is_empty()
            })
            .take(max_overlay_regions.clamp(1, 32) as usize)
        {
            let x = clamp_unit(region.x);
            let y = clamp_unit(region.y);
            let width = if region.width.is_finite() {
                region.width.clamp(0.000_001, (1.0 - x).max(0.000_001))
            } else {
                0.000_001
            };
            let height = if region.height.is_finite() {
                region.height.clamp(0.000_001, (1.0 - y).max(0.000_001))
            } else {
                0.000_001
            };
            let mut normalized = region.clone();
            normalized.x = x;
            normalized.y = y;
            normalized.width = width;
            normalized.height = height;
            regions.push(normalized);
        }
        if regions.is_empty() {
            clear_translation_regions();
            return Ok(());
        }
        let window = ensure_translation_window()?;
        let existing = TRANSLATION_ACTIVE.with(|active| {
            let mut active = active.borrow_mut();
            if let Some(state) = active.as_mut() {
                state.game_window = game_window;
                state.regions = regions.clone();
                state.suspended = false;
                true
            } else {
                *active = Some(TranslationOverlayState {
                    window,
                    game_window,
                    regions: regions.clone(),
                    suspended: false,
                });
                false
            }
        });
        if existing {
            unsafe {
                SetLayeredWindowAttributes(window, TRANSPARENT_KEY, 0, LWA_COLORKEY);
            }
        }
        sync_translation_bounds();
        Ok(())
    }

    fn paint_translation_regions(window: HWND) {
        let mut paint = PAINTSTRUCT::default();
        let dc = unsafe { BeginPaint(window, &mut paint) };
        if dc.is_null() {
            return;
        }
        let mut client = RECT::default();
        unsafe {
            GetClientRect(window, &mut client);
            let transparent = CreateSolidBrush(TRANSPARENT_KEY);
            FillRect(dc, &client, transparent);
            DeleteObject(transparent);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, rgb_color(250, 248, 244));
        }
        let client_width = (client.right - client.left).max(1);
        let client_height = (client.bottom - client.top).max(1);
        let regions = TRANSLATION_ACTIVE.with(|active| {
            active
                .borrow()
                .as_ref()
                .map(|state| state.regions.clone())
                .unwrap_or_default()
        });
        let font_face: Vec<u16> = "Microsoft YaHei UI\0".encode_utf16().collect();
        for region in regions {
            if region.translated_text.is_empty() {
                continue;
            }
            let x = clamp_unit(region.x);
            let y = clamp_unit(region.y);
            let width = region.width.max(0.000_001).min(1.0 - x);
            let height = region.height.max(0.000_001).min(1.0 - y);
            let box_rect = RECT {
                left: ((x * f64::from(client_width)).round() as i32)
                    .clamp(0, client_width - 1),
                top: ((y * f64::from(client_height)).round() as i32)
                    .clamp(0, client_height - 1),
                right: (((x + width) * f64::from(client_width)).round() as i32)
                    .clamp(1, client_width),
                bottom: (((y + height) * f64::from(client_height)).round() as i32)
                    .clamp(1, client_height),
            };
            if box_rect.right <= box_rect.left || box_rect.bottom <= box_rect.top {
                continue;
            }
            let padding = ((box_rect.bottom - box_rect.top) / 16).clamp(1, 3);
            unsafe {
                let surface = CreateSolidBrush(rgb_color(18, 19, 23));
                FillRect(dc, &box_rect, surface);
                DeleteObject(surface);
                let border = CreateSolidBrush(rgb_color(220, 184, 110));
                FrameRect(dc, &box_rect, border);
                DeleteObject(border);
            }
            let mut text_box = RECT {
                left: box_rect.left + padding,
                top: box_rect.top + padding,
                right: box_rect.right - padding,
                bottom: box_rect.bottom - padding,
            };
            let box_height = (text_box.bottom - text_box.top).max(1);
            let font_height = -((box_height * 3) / 4).clamp(8, 44);
            let font = unsafe {
                CreateFontW(
                    font_height,
                    0,
                    0,
                    0,
                    600,
                    0,
                    0,
                    0,
                    1,
                    0,
                    0,
                    5,
                    0,
                    font_face.as_ptr(),
                )
            };
            let previous = unsafe { SelectObject(dc, font) };
            let text: Vec<u16> = region
                .translated_text
                .encode_utf16()
                .chain(Some(0))
                .collect();
            unsafe {
                DrawTextW(
                    dc,
                    text.as_ptr(),
                    -1,
                    &mut text_box,
                    DT_CENTER | DT_VCENTER | DT_WORDBREAK | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                SelectObject(dc, previous);
                DeleteObject(font);
            }
        }
        unsafe {
            EndPaint(window, &paint);
        }
    }

    unsafe extern "system" fn translation_window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match message {
            WM_NCHITTEST => HTTRANSPARENT as LRESULT,
            WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
            WM_TIMER if wparam == TRANSLATION_TIMER_ID => {
                sync_translation_bounds();
                0
            }
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                paint_translation_regions(hwnd);
                0
            }
            WM_DESTROY => {
                unsafe {
                    KillTimer(hwnd, TRANSLATION_TIMER_ID);
                }
                TRANSLATION_ACTIVE.with(|active| {
                    let mut active = active.borrow_mut();
                    if active
                        .as_ref()
                        .is_some_and(|state| state.window == hwnd)
                    {
                        *active = None;
                    }
                });
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
        }
    }

    fn set_window_long_checked(hwnd: HWND, index: i32, value: isize) -> Result<(), String> {
        unsafe {
            SetLastError(ERROR_SUCCESS);
            let previous = SetWindowLongPtrW(hwnd, index, value);
            let error = GetLastError();
            if previous == 0 && error != ERROR_SUCCESS {
                return Err(format!(
                    "SetWindowLongPtr index {index} failed (Win32 {error})"
                ));
            }
        }
        Ok(())
    }

    fn restore_window_state(hwnd: HWND, state: &FullscreenRestore) -> Result<(), String> {
        let mut first_error = None;
        if let Err(error) = set_window_long_checked(hwnd, GWL_STYLE, state.style) {
            first_error = Some(error);
        }
        if let Err(error) = set_window_long_checked(hwnd, GWL_EXSTYLE, state.ex_style) {
            first_error.get_or_insert(error);
        }
        let mut placement = state.placement;
        placement.length = size_of::<WINDOWPLACEMENT>() as u32;
        unsafe {
            if SetWindowPlacement(hwnd, &placement) == 0 {
                first_error.get_or_insert_with(|| {
                    format!(
                        "Restore game window placement failed (Win32 {})",
                        GetLastError()
                    )
                });
            }
            if SetWindowPos(
                hwnd,
                HWND_TOP,
                state.rect.left,
                state.rect.top,
                state.rect.right - state.rect.left,
                state.rect.bottom - state.rect.top,
                SWP_FRAMECHANGED | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
            ) == 0
            {
                first_error.get_or_insert_with(|| {
                    format!(
                        "Restore game window bounds failed (Win32 {})",
                        GetLastError()
                    )
                });
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn covers_bounds(actual: &RECT, expected: &RECT) -> bool {
        const TOLERANCE: i32 = 2;
        actual.left <= expected.left + TOLERANCE
            && actual.top <= expected.top + TOLERANCE
            && actual.right >= expected.right - TOLERANCE
            && actual.bottom >= expected.bottom - TOLERANCE
    }

    fn verify_fullscreen_window(
        hwnd: HWND,
        monitor: &MONITORINFO,
        style_mask: isize,
        ex_style_mask: isize,
    ) -> Result<(), String> {
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            if style & style_mask != 0 || ex_style & ex_style_mask != 0 {
                return Err("Game window restored a framed style after fullscreen was applied".into());
            }
            let mut window_bounds = RECT::default();
            let mut client_bounds = RECT::default();
            if GetWindowRect(hwnd, &mut window_bounds) == 0
                || GetClientRect(hwnd, &mut client_bounds) == 0
            {
                return Err(format!(
                    "Read applied fullscreen bounds failed (Win32 {})",
                    GetLastError()
                ));
            }
            SetLastError(ERROR_SUCCESS);
            let mapped = MapWindowPoints(
                hwnd,
                ptr::null_mut(),
                (&mut client_bounds as *mut RECT).cast(),
                2,
            );
            if mapped == 0 && GetLastError() != ERROR_SUCCESS {
                return Err(format!(
                    "Map fullscreen client bounds failed (Win32 {})",
                    GetLastError()
                ));
            }
            if !covers_bounds(&window_bounds, &monitor.rcMonitor)
                || !covers_bounds(&client_bounds, &monitor.rcMonitor)
            {
                return Err(format!(
                    "Game window did not cover the selected monitor after fullscreen was applied window=[{},{},{},{}] client=[{},{},{},{}] monitor=[{},{},{},{}]",
                    window_bounds.left,
                    window_bounds.top,
                    window_bounds.right,
                    window_bounds.bottom,
                    client_bounds.left,
                    client_bounds.top,
                    client_bounds.right,
                    client_bounds.bottom,
                    monitor.rcMonitor.left,
                    monitor.rcMonitor.top,
                    monitor.rcMonitor.right,
                    monitor.rcMonitor.bottom
                ));
            }
        }
        Ok(())
    }

    fn wait_for_fullscreen_verification(
        hwnd: HWND,
        monitor: &MONITORINFO,
        style_mask: isize,
        ex_style_mask: isize,
    ) -> Result<(), String> {
        let started = Instant::now();
        let mut stable_started = None;
        let mut last_error = String::new();
        loop {
            let flush = unsafe { DwmFlush() };
            if flush < 0 {
                return Err(format!("DwmFlush failed (HRESULT 0x{:08X})", flush as u32));
            }
            let now = Instant::now();
            match verify_fullscreen_window(hwnd, monitor, style_mask, ex_style_mask) {
                Ok(()) => {
                    let stable = stable_started.get_or_insert(now);
                    if now.duration_since(*stable) >= Duration::from_millis(200) {
                        return Ok(());
                    }
                }
                Err(error) => {
                    stable_started = None;
                    last_error = error;
                }
            }
            if started.elapsed() >= Duration::from_millis(600) {
                return Err(if last_error.is_empty() {
                    "Fullscreen verification did not remain stable".into()
                } else {
                    format!("Fullscreen verification timed out: {last_error}")
                });
            }
            thread::sleep(Duration::from_millis(25));
        }
    }

    impl OverlayWindow {
        fn rebuild(&mut self) -> Result<(), String> {
            let (logical_width, logical_height) = self.state.logical_size();
            let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96);
            let scale = f64::from(dpi) / 96.0;
            let pixel_width = (f64::from(logical_width) * scale).round().max(1.0) as u32;
            let pixel_height = (f64::from(logical_height) * scale).round().max(1.0) as u32;
            let mut theme = Theme::new(self.state.settings.theme_config());
            theme.device_pixel_ratio = scale;
            self.theme = theme;
            self.scale = scale;
            self.width = pixel_width;
            self.height = pixel_height;
            let host = self
                .state
                .view(logical_width, logical_height, &self.theme, &mut self.renderer);
            self.tree
                .reconcile(host)
                .map_err(|error| format!("overlay tree reconcile failed: {error}"))?;
            let theme = self.theme.clone();
            let renderer = &mut self.renderer;
            self.tree
                .layout_styled(Size::new(logical_width, logical_height), |text, size, width, format| {
                    measure_styled(renderer, &theme, text, size, width, format)
                })
                .map_err(|error| format!("overlay tree layout failed: {error}"))?;
            let snapshot = self.tree.snapshot(self.frame);
            self.state.sync_priority_trigger(&snapshot);
            if self.state.priority_menu.overlay_visible() {
                let host = self.state.view(
                    logical_width,
                    logical_height,
                    &self.theme,
                    &mut self.renderer,
                );
                let mounted = self.state.mount_priority_overlay(
                    host,
                    logical_width,
                    logical_height,
                    &self.theme,
                    &mut self.renderer,
                );
                self.tree
                    .reconcile(mounted)
                    .map_err(|error| format!("overlay tree reconcile failed: {error}"))?;
                let theme = self.theme.clone();
                let renderer = &mut self.renderer;
                self.tree
                    .layout_styled(
                        Size::new(logical_width, logical_height),
                        |text, size, width, format| {
                            measure_styled(renderer, &theme, text, size, width, format)
                        },
                    )
                    .map_err(|error| format!("overlay tree layout failed: {error}"))?;
            }
            self.resize_to_state();
            let menu_animating = self.state.priority_menu.is_animating();
            if menu_animating && !self.menu_animation_active {
                self.menu_animation_active = true;
                self.menu_animation_last = Instant::now();
                unsafe {
                    SetTimer(self.hwnd, MENU_ANIMATION_TIMER_ID, 16, None);
                }
            } else if !menu_animating && self.menu_animation_active {
                self.menu_animation_active = false;
                unsafe {
                    KillTimer(self.hwnd, MENU_ANIMATION_TIMER_ID);
                }
            }
            self.render_current()
        }

        fn render_current(&mut self) -> Result<(), String> {
            let snapshot = self.tree.snapshot(self.frame);
            self.frame = self.frame.wrapping_add(1);
            let mut scene = Scene::default().with_windows_ui_fonts();
            material::paint_widgets(
                &mut scene,
                &snapshot.nodes,
                &self.theme,
                &mut self.renderer,
                |_, _, _, _| false,
            );
            self.renderer
                .render_premultiplied_bgra_into(
                    &mut self.pixels,
                    &scene,
                    self.width,
                    self.height,
                    self.scale,
                )
                .map_err(|error| format!("overlay render failed: {error}"))?;
            self.present()?;
            Ok(())
        }

        fn present(&self) -> Result<(), String> {
            unsafe {
                let screen_dc = GetDC(ptr::null_mut());
                if screen_dc.is_null() {
                    return Err("GetDC failed".into());
                }
                let memory_dc = CreateCompatibleDC(screen_dc);
                if memory_dc.is_null() {
                    ReleaseDC(ptr::null_mut(), screen_dc);
                    return Err("CreateCompatibleDC failed".into());
                }
                let mut bitmap_info = BITMAPINFO::default();
                bitmap_info.bmiHeader = BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: self.width as i32,
                    biHeight: -(self.height as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..BITMAPINFOHEADER::default()
                };
                let mut bits: *mut c_void = ptr::null_mut();
                let bitmap = CreateDIBSection(
                    memory_dc,
                    &bitmap_info,
                    DIB_RGB_COLORS,
                    &mut bits,
                    ptr::null_mut(),
                    0,
                );
                if bitmap.is_null() || bits.is_null() {
                    DeleteDC(memory_dc);
                    ReleaseDC(ptr::null_mut(), screen_dc);
                    return Err("CreateDIBSection failed".into());
                }
                let byte_count = self.pixels.len().min(
                    self.width as usize * self.height as usize * 4,
                );
                ptr::copy_nonoverlapping(self.pixels.as_ptr(), bits.cast::<u8>(), byte_count);
                let previous = SelectObject(memory_dc, bitmap);
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let result = UpdateLayeredWindow(
                    self.hwnd,
                    ptr::null_mut(),
                    ptr::null(),
                    &SIZE {
                        cx: self.width as i32,
                        cy: self.height as i32,
                    },
                    memory_dc,
                    &POINT { x: 0, y: 0 },
                    0,
                    &blend,
                    ULW_ALPHA,
                );
                if !previous.is_null() {
                    SelectObject(memory_dc, previous);
                }
                DeleteObject(bitmap);
                DeleteDC(memory_dc);
                ReleaseDC(ptr::null_mut(), screen_dc);
                if result == 0 {
                    return Err(format!("UpdateLayeredWindow failed: {}", GetLastError()));
                }
            }
            Ok(())
        }

        fn resize_to_state(&mut self) {
            let (logical_width, logical_height) = self.state.logical_size();
            let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96);
            let scale = f64::from(dpi) / 96.0;
            let width = (f64::from(logical_width) * scale).round().max(1.0) as i32;
            let height = (f64::from(logical_height) * scale).round().max(1.0) as i32;
            let mut rect = RECT::default();
            unsafe {
                GetWindowRect(self.hwnd, &mut rect);
            }
            let current_width = rect.right - rect.left;
            let current_height = rect.bottom - rect.top;
            if current_width == width && current_height == height {
                return;
            }
            let mut x = if self.state.settings.runtime_menu_dock_side == "left" {
                rect.left
            } else {
                rect.right - width
            };
            let mut y = rect.top;
            let mut monitor = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..MONITORINFO::default()
            };
            unsafe {
                let handle = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
                let _ = GetMonitorInfoW(handle, &mut monitor);
            }
            x = x.clamp(monitor.rcWork.left, (monitor.rcWork.right - width).max(monitor.rcWork.left));
            y = y.clamp(monitor.rcWork.top, (monitor.rcWork.bottom - height).max(monitor.rcWork.top));
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    x,
                    y,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }

        fn dpi_scale(&self) -> f64 {
            f64::from(unsafe { GetDpiForWindow(self.hwnd) }.max(96)) / 96.0
        }

        fn local_logical(&self, lparam: LPARAM) -> (f32, f32) {
            let x = (lparam & 0xffff) as u16 as i16 as f32;
            let y = ((lparam >> 16) & 0xffff) as u16 as i16 as f32;
            let scale = self.dpi_scale() as f32;
            (x / scale, y / scale)
        }

        fn is_drag_region(&self, x: f32, y: f32) -> bool {
            if self.state.expanded {
                let width = self.state.logical_size().0;
                y < 56.0 && x < width - 52.0
            } else {
                x >= 0.0 && y >= 0.0
            }
        }

        fn handle_input(&mut self, input: Input) -> Result<(), String> {
            let suppress_virtual_click =
                matches!(self.pointer_gesture, Some(PointerGesture::VirtualButton { .. }));
            let command = self.tree.input(input);
            let command = if suppress_virtual_click {
                command.filter(|command| {
                    !matches!(
                        command,
                        UiCommand::Click { key } if key.starts_with("windows-overlay-key-")
                    )
                })
            } else {
                command
            };
            if let Some(command) = command {
                if matches!(
                    &command,
                    UiCommand::Click { key } if key == "windows-overlay-translation-close"
                ) {
                    clear_translation_regions();
                }
                let action = self.state.handle_command(&command);
                self.perform_action(action)?;
                if unsafe { IsWindow(self.hwnd) } != 0 {
                    self.rebuild()?;
                }
            } else {
                let (logical_width, logical_height) = self.state.logical_size();
                let theme = self.theme.clone();
                let renderer = &mut self.renderer;
                self.tree
                    .layout_styled(
                        Size::new(logical_width, logical_height),
                        |text, size, width, format| {
                            measure_styled(renderer, &theme, text, size, width, format)
                        },
                    )
                    .map_err(|error| format!("overlay tree layout failed: {error}"))?;
                self.render_current()?;
            }
            Ok(())
        }

        fn apply_input(&mut self, input: Input) {
            if let Err(error) = self.handle_input(input) {
                self.state.set_error(error);
                let _ = self.rebuild();
            }
        }

        fn current_process_id(&self) -> u32 {
            let process_id = self.active_process_id.load(Ordering::SeqCst);
            if process_id == 0 {
                runtime_process_id(&self.info)
            } else {
                process_id
            }
        }

        fn begin_pointer_gesture(&mut self, x: f32, y: f32) {
            let snapshot = self.tree.snapshot(self.frame);
            let target = snapshot.nodes.iter().rev().find(|node| {
                if node.disabled
                    || node.input_excluded
                    || !node.bounds.contains(x, y)
                    || (node.clip.visible() && !node.clip.contains(x, y))
                {
                    return false;
                }
                let key = node.key.as_str();
                is_touchpad_node_key(key)
                    || matches!(
                        key,
                        "windows-overlay-game-volume-slider"
                            | "windows-overlay-game-brightness-slider"
                    )
                    || (key.starts_with("windows-overlay-key-")
                        && key
                            .rsplit_once('/')
                            .is_some_and(|(_, slot)| !slot.contains('.')))
            });
            let Some(node) = target else {
                self.pointer_gesture = None;
                return;
            };
            let key = node.key.as_str();
            if is_touchpad_node_key(key) {
                self.pointer_gesture = Some(PointerGesture::Touchpad {
                    last_x: x,
                    last_y: y,
                });
                return;
            }
            if key == "windows-overlay-game-volume-slider"
                || key == "windows-overlay-game-brightness-slider"
            {
                self.pointer_gesture = Some(PointerGesture::MediaSlider {
                    key: key.to_owned(),
                });
                return;
            }
            let full_key = node.key.clone();
            let bounds = node.bounds;
            let slot = full_key.rsplit_once('/').map(|(_, slot)| slot).unwrap_or("");
            let mut keys = virtual_keys_from_command(&full_key);
            let mut macro_action = None;
            if let Some(index) = slot
                .strip_prefix("custom-")
                .and_then(|rest| rest.split('-').next())
                .and_then(|index| index.parse::<usize>().ok())
                && self.state.virtual_profile_available
                && let Some(element) = self.state.virtual_profile.elements.get(index)
                && matches!(
                    element.r#type,
                    VirtualControlElementType::Button | VirtualControlElementType::Group
                )
            {
                if let Some(control_macro) = element
                    .r#macro
                    .as_ref()
                    .filter(|control_macro| !control_macro.steps.is_empty())
                {
                    keys = virtual_keys_for_action(&element.action);
                    macro_action = Some((element.id.clone(), control_macro.clone()));
                } else {
                    keys = virtual_keys_for_action(&element.action);
                }
            }
            if macro_action.is_none() {
                let process_id = self.current_process_id();
                let mut failed = false;
                for key_code in &keys {
                    failed |= !send_key_event(process_id, *key_code, true);
                }
                if failed {
                    self.state.set_error("无法向游戏窗口发送按键");
                }
            }
            self.pointer_gesture = Some(PointerGesture::VirtualButton {
                bounds,
                keys,
                macro_action,
            });
        }

        fn finish_pointer_gesture(&mut self, x: f32, y: f32) -> bool {
            let Some(gesture) = self.pointer_gesture.take() else {
                return false;
            };
            match gesture {
                PointerGesture::Touchpad { .. } => {
                    self.state.touchpad_active = false;
                    let process_id = self.current_process_id();
                    let active_process_id = Arc::clone(&self.active_process_id);
                    match thread::Builder::new()
                        .name("must-you-touchpad-click".into())
                        .spawn(move || {
                            thread::sleep(Duration::from_millis(140));
                            let current = active_process_id.load(Ordering::SeqCst);
                            let _ = send_pointer_click(if current == 0 {
                                process_id
                            } else {
                                current
                            });
                        }) {
                        Ok(_) => false,
                        Err(error) => {
                            self.state
                                .set_error(format!("无法发送触控板点击：{error}"));
                            true
                        }
                    }
                }
                PointerGesture::VirtualButton {
                    bounds,
                    keys,
                    macro_action,
                } => {
                    if let Some((element_id, control_macro)) = macro_action {
                        if bounds.contains(x, y) {
                            self.toggle_macro(&element_id, control_macro);
                            true
                        } else {
                            false
                        }
                    } else {
                        let process_id = self.current_process_id();
                        let mut failed = false;
                        for key_code in keys.iter().rev() {
                            failed |= !send_key_event(process_id, *key_code, false);
                        }
                        if failed {
                            self.state.set_error("无法向游戏窗口释放虚拟按键");
                        }
                        failed
                    }
                }
                PointerGesture::MediaSlider { key } => {
                    if self.state.media_controls_loading {
                        return true;
                    }
                    let action = if key == "windows-overlay-game-volume-slider"
                        && self.state.audio_state.available
                    {
                        Some(RuntimeOverlayAction::CommitAudioVolume(
                            self.state.audio_state.volume,
                        ))
                    } else if key == "windows-overlay-game-brightness-slider"
                        && self.state.brightness_state.available
                    {
                        Some(RuntimeOverlayAction::CommitBrightness(
                            self.state.brightness_state.brightness,
                        ))
                    } else {
                        None
                    };
                    let committed = action.is_some();
                    if let Some(action) = action
                        && let Err(error) = self.perform_action(action)
                    {
                        self.state.set_error(error);
                    }
                    committed
                }
            }
        }

        fn cancel_pointer_gesture(&mut self) -> bool {
            let Some(gesture) = self.pointer_gesture.take() else {
                return false;
            };
            match gesture {
                PointerGesture::Touchpad { .. } => {
                    self.state.touchpad_active = false;
                }
                PointerGesture::VirtualButton {
                    keys,
                    macro_action,
                    ..
                } => {
                    if macro_action.is_none() {
                        let process_id = self.current_process_id();
                        for key_code in keys.iter().rev() {
                            let _ = send_key_event(process_id, *key_code, false);
                        }
                    }
                }
                PointerGesture::MediaSlider { .. } => {}
            }
            true
        }

        fn toggle_macro(&mut self, element_id: &str, control_macro: VirtualControlMacro) {
            if let Some(handle) = self.macro_handles.remove(element_id) {
                handle.cancel.store(true, Ordering::SeqCst);
                if let Some(thread) = handle.thread {
                    let _ = thread.join();
                }
                self.state.running_macros.remove(element_id);
                if control_macro.infinite_loop {
                    return;
                }
            }
            if control_macro.steps.is_empty() {
                return;
            }
            let token = self.next_macro_token;
            self.next_macro_token = self.next_macro_token.wrapping_add(1);
            let cancel = spawn_cancel_token();
            let worker_cancel = Arc::clone(&cancel);
            let sender = self.macro_sender.clone();
            let element_id_owned = element_id.to_owned();
            let thread_element_id = element_id_owned.clone();
            let process_id = self.current_process_id();
            let active_process_id = Arc::clone(&self.active_process_id);
            let spawn = thread::Builder::new()
                .name("must-you-virtual-macro".into())
                .spawn(move || {
                    let target = || {
                        let current = active_process_id.load(Ordering::SeqCst);
                        if current == 0 { process_id } else { current }
                    };
                    execute_macro(
                        &control_macro,
                        &worker_cancel,
                        &|key, pressed| send_key_event(target(), key, pressed),
                        &|phase, dx, dy| send_pointer_input(target(), phase, dx, dy),
                        &|| send_pointer_click(target()),
                    );
                    let _ = sender.send(MacroEvent::Finished {
                        element_id: thread_element_id,
                        token,
                    });
                });
            match spawn {
                Ok(thread) => {
                    self.state.running_macros.insert(element_id_owned.clone());
                    self.macro_handles.insert(
                        element_id_owned,
                        MacroHandle {
                            token,
                            cancel,
                            thread: Some(thread),
                        },
                    );
                }
                Err(error) => self
                    .state
                    .set_error(format!("无法启动虚拟控制宏：{error}")),
            }
        }

        fn cancel_all_macros(&mut self) {
            for (_, handle) in self.macro_handles.drain() {
                handle.cancel.store(true, Ordering::SeqCst);
                if let Some(thread) = handle.thread {
                    let _ = thread.join();
                }
            }
            self.state.running_macros.clear();
        }

        fn drain_macro_events(&mut self) -> bool {
            let mut changed = false;
            while let Ok(MacroEvent::Finished { element_id, token }) =
                self.macro_receiver.try_recv()
            {
                if self
                    .macro_handles
                    .get(&element_id)
                    .is_none_or(|handle| handle.token != token)
                {
                    continue;
                }
                if let Some(handle) = self.macro_handles.remove(&element_id)
                    && let Some(thread) = handle.thread
                {
                    let _ = thread.join();
                }
                self.state.running_macros.remove(&element_id);
                changed = true;
            }
            changed
        }

        fn shutdown(&mut self) {
            self.cancel_all_macros();
            crate::graphics_pipeline::stop();
            let _ = self.media_control.restore_all();
            shutdown_translation_overlay();
        }

        fn sync_graphics_pipeline(&mut self) -> bool {
            let enabled = crate::graphics_pipeline::is_enabled(
                &self.state.settings.upscale_mode,
                &self.state.settings.frame_interpolation_mode,
            );
            let next = enabled.then(crate::graphics_pipeline::state);
            if self.state.graphics_pipeline == next {
                return false;
            }
            self.state.graphics_pipeline = next;
            true
        }

        fn perform_action(&mut self, action: RuntimeOverlayAction) -> Result<(), String> {
            match action {
                RuntimeOverlayAction::None | RuntimeOverlayAction::Resize => {}
                RuntimeOverlayAction::FocusGame => {
                    let window = current_game_window(&self.info);
                    if let Some(target) = window {
                        unsafe {
                            if IsIconic(target) != 0 {
                                ShowWindow(target, SW_RESTORE);
                            } else {
                                ShowWindow(target, SW_SHOW);
                            }
                            SetForegroundWindow(target);
                        }
                        self.state.set_feedback("已切回游戏窗口");
                    } else {
                        self.state.set_error("未找到可见的游戏窗口");
                    }
                }
                RuntimeOverlayAction::ToggleFullscreen => {
                    self.auto_fullscreen_cancelled = true;
                    match self.toggle_game_fullscreen() {
                        Ok(fullscreen) => {
                            self.state.set_game_fullscreen(fullscreen);
                            self.state.set_feedback(if fullscreen {
                                "游戏已进入全屏"
                            } else {
                                "游戏已恢复窗口"
                            });
                        }
                        Err(error) => self.state.set_error(error),
                    }
                }
                RuntimeOverlayAction::SaveScreenshot => match self.save_screenshot() {
                    Ok(path) => self.state.set_feedback(format!("截图已保存：{}", path.display())),
                    Err(error) => self.state.set_error(error),
                },
                RuntimeOverlayAction::TranslateScreen { force } => {
                    self.start_translation(force);
                }
                RuntimeOverlayAction::CopyText(text) => {
                    match crate::clipboard::set_text(&text) {
                        Ok(()) => self.state.set_feedback("译文已复制"),
                        Err(error) => self.state.set_error(error),
                    }
                }
                RuntimeOverlayAction::SetPriority(priority) => {
                    match set_priority(self.current_process_id(), &priority) {
                        Ok(()) => self.state.set_feedback(format!(
                            "游戏进程优先级已设为 {}",
                            priority_label(&priority)
                        )),
                        Err(error) => self.state.set_error(error),
                    }
                }
                RuntimeOverlayAction::SendKeys(keys) => {
                    if keys.is_empty() {
                        self.state.set_error("当前虚拟控制动作尚未映射到目标按键");
                    } else if send_keys(self.current_process_id(), &keys) {
                        self.state.set_feedback("已发送虚拟按键");
                    } else {
                        self.state.set_error("无法向游戏窗口发送按键");
                    }
                }
                RuntimeOverlayAction::RefreshMedia => {
                    refresh_media_state(
                        &mut self.state,
                        &self.media_control,
                        &self.info,
                    );
                }
                RuntimeOverlayAction::CommitAudioVolume(volume) => {
                    let process_id = self.current_process_id();
                    match self.media_control.set_audio_volume(process_id, volume) {
                        Ok(applied) if applied.available => {
                            let percent = (applied.volume * 100.0).round() as i32;
                            self.state.audio_state = applied;
                            self.state.set_feedback(format!("游戏音量已设为 {percent}%"));
                        }
                        Ok(applied) => {
                            let reason = if applied.reason.is_empty() {
                                "未检测到游戏音频会话".to_owned()
                            } else {
                                applied.reason.clone()
                            };
                            self.state.audio_state = applied;
                            self.state.set_error(reason);
                        }
                        Err(error) => self.state.set_error(error),
                    }
                }
                RuntimeOverlayAction::CommitBrightness(brightness) => {
                    let game_window = current_game_window(&self.info)
                        .map(|window| window as isize)
                        .unwrap_or(0);
                    match self
                        .media_control
                        .set_brightness(game_window, brightness)
                    {
                        Ok(applied) if applied.available => {
                            let percent = (applied.brightness * 100.0).round() as i32;
                            self.state.brightness_state = applied;
                            self.state
                                .set_feedback(format!("显示器亮度已设为 {percent}%"));
                        }
                        Ok(applied) => {
                            let reason = if applied.reason.is_empty() {
                                "当前游戏显示器不支持亮度控制".to_owned()
                            } else {
                                applied.reason.clone()
                            };
                            self.state.brightness_state = applied;
                            self.state.set_error(reason);
                        }
                        Err(error) => self.state.set_error(error),
                    }
                }
                RuntimeOverlayAction::RestoreMedia => {
                    match self.media_control.restore_all() {
                        Ok(()) => {
                            self.state
                                .set_feedback("会话音量与显示器亮度已恢复");
                            refresh_media_state(
                                &mut self.state,
                                &self.media_control,
                                &self.info,
                            );
                        }
                        Err(error) => self.state.set_error(error),
                    }
                }
                RuntimeOverlayAction::FocusLauncher => {
                    if let Some(launcher) = find_window_for_process(self.info.launcher_process_id) {
                        unsafe {
                            if IsIconic(launcher) != 0 {
                                ShowWindow(launcher, SW_RESTORE);
                            } else {
                                ShowWindow(launcher, SW_SHOW);
                            }
                            SetForegroundWindow(launcher);
                        }
                        self.state.set_feedback("已返回启动器");
                    } else {
                        self.state.set_launcher_available(false);
                        self.state.set_error("The launcher process has no visible window");
                    }
                }
                RuntimeOverlayAction::CloseSession => {
                    if let Err(error) = self.media_control.restore_all() {
                        self.state.set_error(error);
                        return Ok(());
                    }
                    self.cancel_all_macros();
                    let target_process = self.current_process_id();
                    if target_process != 0 && target_process != self.info.process_id {
                        terminate_process_tree(target_process);
                    }
                    if self.info.process_id != 0 {
                        terminate_process_tree(self.info.process_id);
                    }
                    unsafe {
                        PostQuitMessage(0);
                    }
                }
            }
            Ok(())
        }

        fn toggle_game_fullscreen(&mut self) -> Result<bool, String> {
            if let Some(restore) = self.fullscreen.take() {
                if let Err(error) = restore_window_state(restore.hwnd, &restore) {
                    self.fullscreen = Some(restore);
                    return Err(error);
                }
                self.original_fullscreen_client_areas
                    .remove(&(restore.hwnd as isize));
                unsafe {
                    SetForegroundWindow(restore.hwnd);
                }
                return Ok(false);
            }
            let target = crate::windows_runtime_targets::find_main_window_for_process(
                self.info.process_id,
                true,
                &self.original_fullscreen_client_areas,
            )
            .map(|handle| handle as HWND)
            .or_else(|| current_game_window(&self.info))
            .ok_or_else(|| "未找到可见的游戏窗口".to_owned())?;
            self.enter_fullscreen(target)?;
            Ok(true)
        }

        fn enter_fullscreen(&mut self, target: HWND) -> Result<(), String> {
            if self
                .fullscreen
                .as_ref()
                .is_some_and(|restore| restore.hwnd == target)
            {
                return Ok(());
            }
            if let Some(previous) = self.fullscreen.take() {
                if unsafe { IsWindow(previous.hwnd) } != 0 {
                    let _ = restore_window_state(previous.hwnd, &previous);
                }
                self.original_fullscreen_client_areas
                    .remove(&(previous.hwnd as isize));
            }
            let mut placement = WINDOWPLACEMENT::default();
            placement.length = size_of::<WINDOWPLACEMENT>() as u32;
            let mut rect = RECT::default();
            let mut client = RECT::default();
            let mut monitor = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..MONITORINFO::default()
            };
            unsafe {
                if GetWindowPlacement(target, &mut placement) == 0
                    || GetWindowRect(target, &mut rect) == 0
                    || GetClientRect(target, &mut client) == 0
                {
                    return Err("无法读取游戏窗口状态".into());
                }
                let monitor_handle = MonitorFromWindow(target, MONITOR_DEFAULTTONEAREST);
                if GetMonitorInfoW(monitor_handle, &mut monitor) == 0
                {
                    return Err("无法读取游戏显示器边界".into());
                }
                let style = GetWindowLongPtrW(target, GWL_STYLE);
                let ex_style = GetWindowLongPtrW(target, GWL_EXSTYLE);
                let restore = FullscreenRestore {
                    hwnd: target,
                    style,
                    ex_style,
                    placement,
                    rect,
                };
                self.original_fullscreen_client_areas.insert(
                    target as isize,
                    i64::from(client.right - client.left)
                        * i64::from(client.bottom - client.top),
                );
                let mask = (WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU)
                    as isize;
                let ex_mask = (windows_sys::Win32::UI::WindowsAndMessaging::WS_EX_DLGMODALFRAME
                    | windows_sys::Win32::UI::WindowsAndMessaging::WS_EX_WINDOWEDGE
                    | windows_sys::Win32::UI::WindowsAndMessaging::WS_EX_CLIENTEDGE
                    | windows_sys::Win32::UI::WindowsAndMessaging::WS_EX_STATICEDGE)
                    as isize;
                if let Err(error) = set_window_long_checked(target, GWL_STYLE, style & !mask)
                    .and_then(|_| {
                        set_window_long_checked(target, GWL_EXSTYLE, ex_style & !ex_mask)
                    })
                {
                    return Err(self.rollback_fullscreen(target, &restore, error));
                }
                ShowWindow(target, SW_MAXIMIZE);
                if SetWindowPos(
                    target,
                    HWND_TOP,
                    monitor.rcMonitor.left,
                    monitor.rcMonitor.top,
                    monitor.rcMonitor.right - monitor.rcMonitor.left,
                    monitor.rcMonitor.bottom - monitor.rcMonitor.top,
                    SWP_FRAMECHANGED | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
                ) == 0
                {
                    let error = format!(
                        "Set fullscreen window bounds failed (Win32 {})",
                        GetLastError()
                    );
                    return Err(self.rollback_fullscreen(target, &restore, error));
                }
                SetForegroundWindow(target);
                if wait_for_fullscreen_verification(
                    target,
                    &monitor,
                    mask,
                    ex_mask,
                )
                .is_err()
                {
                    ShowWindow(target, SW_RESTORE);
                    if SetWindowPos(
                        target,
                        HWND_TOP,
                        monitor.rcMonitor.left,
                        monitor.rcMonitor.top,
                        monitor.rcMonitor.right - monitor.rcMonitor.left,
                        monitor.rcMonitor.bottom - monitor.rcMonitor.top,
                        SWP_FRAMECHANGED | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
                    ) == 0
                    {
                        let error = format!(
                            "Set fallback fullscreen bounds failed (Win32 {})",
                            GetLastError()
                        );
                        return Err(self.rollback_fullscreen(target, &restore, error));
                    }
                    SetForegroundWindow(target);
                    if let Err(fallback_error) = wait_for_fullscreen_verification(
                        target,
                        &monitor,
                        mask,
                        ex_mask,
                    ) {
                        return Err(self.rollback_fullscreen(
                            target,
                            &restore,
                            fallback_error,
                        ));
                    }
                }
                self.fullscreen = Some(restore);
                Ok(())
            }
        }

        fn rollback_fullscreen(
            &mut self,
            target: HWND,
            restore: &FullscreenRestore,
            failure: String,
        ) -> String {
            let rollback_error = restore_window_state(target, restore);
            self.fullscreen = None;
            self.original_fullscreen_client_areas
                .remove(&(target as isize));
            match rollback_error {
                Ok(()) => failure,
                Err(error) => format!("{failure}; fullscreen rollback failed: {error}"),
            }
        }

        fn advance_auto_fullscreen(&mut self) -> bool {
            if self.auto_fullscreen_done || self.auto_fullscreen_cancelled {
                return false;
            }
            if Instant::now() >= self.auto_fullscreen_deadline {
                self.auto_fullscreen_done = true;
                return false;
            }
            let Some(target) = crate::windows_runtime_targets::find_main_window_for_process(
                self.info.process_id,
                true,
                &self.original_fullscreen_client_areas,
            )
            .map(|handle| handle as HWND) else {
                self.auto_fullscreen_stable_window = None;
                self.auto_fullscreen_confirmations = 0;
                return false;
            };
            if self.enter_fullscreen(target).is_err() {
                self.auto_fullscreen_stable_window = None;
                self.auto_fullscreen_confirmations = 0;
                return false;
            }
            let replaced = self
                .auto_fullscreen_stable_window
                .is_some_and(|stable| stable != target);
            if self.auto_fullscreen_stable_window == Some(target) {
                self.auto_fullscreen_confirmations =
                    self.auto_fullscreen_confirmations.saturating_add(1);
            } else {
                self.auto_fullscreen_stable_window = Some(target);
                self.auto_fullscreen_confirmations = 1;
            }
            let mut changed = false;
            if self.auto_fullscreen_confirmations == 1 {
                self.state.set_game_fullscreen(true);
                self.state.set_feedback(if replaced {
                    "游戏窗口已替换并重新全屏"
                } else {
                    "游戏窗口已自动全屏"
                });
                changed = true;
            }
            if self.auto_fullscreen_confirmations >= 7 {
                self.auto_fullscreen_done = true;
            }
            changed
        }

        fn start_translation(&mut self, force: bool) {
            if self.translation_receiver.is_some() {
                return;
            }
            let Some(profile) = self.state.settings.screen_translation.active_profile().cloned()
            else {
                self.state
                    .set_translation_error("请先在启动器设置中添加并启用屏幕翻译 API。");
                return;
            };
            let needs_api_key = profile.provider != "luna-http";
            let api_key = if needs_api_key {
                match crate::translation_secret_store::TranslationSecretStore::default_store()
                    .read_api_key(&profile.id)
                {
                    Ok(key) => key,
                    Err(error) => {
                        self.state.set_translation_error(error);
                        return;
                    }
                }
            } else {
                None
            };
            if needs_api_key
                && api_key
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or_default()
                    .is_empty()
            {
                self.state.set_translation_error("尚未保存 API 密钥。");
                return;
            }
            self.state.set_translation_loading();
            let (width, height, rgba) = match self.capture_game_pixels() {
                Ok(capture) => capture,
                Err(error) => {
                    self.state.set_translation_error(error);
                    return;
                }
            };
            let profile_name = profile.display_name();
            let last_hash = self.last_translation_hash.clone();
            let last_result = self.last_translation_result.clone();
            let (sender, receiver) = mpsc::channel();
            let spawn = std::thread::Builder::new()
                .name("must-you-screen-translation".into())
                .spawn(move || {
                    let outcome = translate_screen_rgba(
                        &profile,
                        api_key.as_deref(),
                        rgba,
                        width,
                        height,
                        force,
                        last_hash.as_deref(),
                        last_result.as_ref(),
                    )
                    .map(|outcome| (profile_name, outcome));
                    let _ = sender.send(outcome);
                });
            match spawn {
                Ok(_) => {
                    self.translation_receiver = Some(receiver);
                }
                Err(error) => {
                    self.state
                        .set_translation_error(format!("无法启动屏幕翻译：{error}"));
                }
            }
        }

        fn apply_translation_result(&mut self, profile_name: &str, result: RuntimeTranslationResult) {
            self.state.set_translation_result(result.clone());
            let replace = self
                .state
                .settings
                .screen_translation
                .replace_text_regions_enabled;
            let max_regions = self.state.settings.screen_translation.max_overlay_regions;
            if let Some(game_window) = current_game_window(&self.info)
                && let Err(error) = show_translation_regions(
                    game_window,
                    &result,
                    replace,
                    max_regions,
                )
            {
                self.state.set_translation_error(error);
                return;
            }
            self.state
                .set_feedback(format!("屏幕翻译完成 · {profile_name}"));
        }

        fn capture_game_pixels(&self) -> Result<(u32, u32, Vec<u8>), String> {
            let target = current_game_window(&self.info)
                .ok_or_else(|| "未找到可见的游戏窗口用于截图".to_owned())?;
            let mut rect = RECT::default();
            unsafe {
                if GetWindowRect(target, &mut rect) == 0 {
                    return Err("无法读取游戏窗口尺寸".into());
                }
            }
            let width = (rect.right - rect.left).max(1) as u32;
            let height = (rect.bottom - rect.top).max(1) as u32;
            let mut pixels = vec![0_u8; width as usize * height as usize * 4];
            let overlay_was_visible = unsafe { IsWindowVisible(self.hwnd) } != 0;
            suspend_translation_overlay();
            unsafe {
                if overlay_was_visible {
                    ShowWindow(self.hwnd, SW_HIDE);
                }
                if IsIconic(target) != 0 {
                    ShowWindow(target, SW_RESTORE);
                } else {
                    ShowWindow(target, SW_SHOW);
                }
                SetForegroundWindow(target);
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            let captured = unsafe {
                let screen_dc = GetDC(ptr::null_mut());
                if screen_dc.is_null() {
                    false
                } else {
                    let memory_dc = CreateCompatibleDC(screen_dc);
                    let mut info = BITMAPINFO::default();
                    info.bmiHeader = BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: width as i32,
                        biHeight: -(height as i32),
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB,
                        ..BITMAPINFOHEADER::default()
                    };
                    let mut bits: *mut c_void = ptr::null_mut();
                    let bitmap = CreateDIBSection(
                        memory_dc,
                        &mut info,
                        DIB_RGB_COLORS,
                        &mut bits,
                        ptr::null_mut(),
                        0,
                    );
                    let mut ok = false;
                    if !bitmap.is_null() && !bits.is_null() {
                        let previous = SelectObject(memory_dc, bitmap);
                        ok = BitBlt(
                            memory_dc,
                            0,
                            0,
                            width as i32,
                            height as i32,
                            screen_dc,
                            rect.left,
                            rect.top,
                            SRCCOPY | CAPTUREBLT,
                        ) != 0;
                        if !previous.is_null() {
                            SelectObject(memory_dc, previous);
                        }
                        if ok {
                            ptr::copy_nonoverlapping(
                                bits.cast::<u8>(),
                                pixels.as_mut_ptr(),
                                width as usize * height as usize * 4,
                            );
                            for pixel in pixels.chunks_exact_mut(4) {
                                pixel[3] = 0xFF;
                            }
                        }
                    }
                    if !bitmap.is_null() {
                        DeleteObject(bitmap);
                    }
                    if !memory_dc.is_null() {
                        DeleteDC(memory_dc);
                    }
                    ReleaseDC(ptr::null_mut(), screen_dc);
                    ok
                }
            };
            if overlay_was_visible {
                unsafe {
                    ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                    SetWindowPos(
                        self.hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                }
            }
            resume_translation_overlay();
            if !captured {
                return Err("截图失败：无法捕获游戏窗口画面".into());
            }
            let mut rgba = vec![0_u8; pixels.len()];
            for (source, target) in pixels.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
                target[0] = source[2];
                target[1] = source[1];
                target[2] = source[0];
                target[3] = 255;
            }
            Ok((width, height, rgba))
        }

        fn save_screenshot(&self) -> Result<PathBuf, String> {
            let (width, height, rgba) = self.capture_game_pixels()?;
            let directory = screenshot_directory()?;
            std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
            let now = time::OffsetDateTime::now_local()
                .unwrap_or_else(|_| time::OffsetDateTime::now_utc());
            let path = directory.join(format!(
                "gamelaucher-windows-{:04}{:02}{:02}-{:02}{:02}{:02}-{:03}-{}.png",
                now.year(),
                u8::from(now.month()),
                now.day(),
                now.hour(),
                now.minute(),
                now.second(),
                now.millisecond(),
                self.current_process_id(),
            ));
            image::save_buffer(
                &path,
                &rgba,
                width,
                height,
                image::ColorType::Rgba8,
            )
            .map_err(|error| format!("截图编码失败：{error}"))?;
            Ok(path)
        }
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message != WM_NCCREATE
            && ACTIVE.with(|active| active.try_borrow().is_err())
        {
            return 0;
        }
        match message {
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                unsafe {
                    let mut paint = windows_sys::Win32::Graphics::Gdi::PAINTSTRUCT::default();
                    windows_sys::Win32::Graphics::Gdi::BeginPaint(hwnd, &mut paint);
                    windows_sys::Win32::Graphics::Gdi::EndPaint(hwnd, &paint);
                }
                0
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                ACTIVE.with(|active| {
                    if let Some(window) = active.borrow_mut().as_mut() {
                        let (x, y) = window.local_logical(lparam);
                        if window.is_drag_region(x, y) {
                            let mut rect = RECT::default();
                            let mut point = POINT::default();
                            unsafe {
                                GetWindowRect(hwnd, &mut rect);
                                GetCursorPos(&mut point);
                                SetCapture(hwnd);
                            }
                            window.drag = Some(DragState {
                                start_screen: point,
                                start_x: rect.left,
                                start_y: rect.top,
                                logical_x: x,
                                logical_y: y,
                                moved: false,
                            });
                        } else {
                            unsafe {
                                SetCapture(hwnd);
                            }
                            window.begin_pointer_gesture(x, y);
                            window.apply_input(Input::PointerButton {
                                x,
                                y,
                                phase: Phase::Down,
                            });
                        }
                    }
                });
                0
            }
            WM_MOUSEMOVE => {
                ACTIVE.with(|active| {
                    if let Some(window) = active.borrow_mut().as_mut() {
                        if let Some(drag) = window.drag.as_mut() {
                            let mut point = POINT::default();
                            unsafe {
                                GetCursorPos(&mut point);
                            }
                            let dx = point.x - drag.start_screen.x;
                            let dy = point.y - drag.start_screen.y;
                            if dx.abs() > 4 || dy.abs() > 4 {
                                drag.moved = true;
                            }
                            let target_x = drag.start_x + dx;
                            let target_y = drag.start_y + dy;
                            let mut rect = RECT::default();
                            unsafe {
                                GetWindowRect(hwnd, &mut rect);
                            }
                            let width = rect.right - rect.left;
                            let height = rect.bottom - rect.top;
                            let mut monitor = MONITORINFO {
                                cbSize: size_of::<MONITORINFO>() as u32,
                                ..MONITORINFO::default()
                            };
                            unsafe {
                                let handle = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                                let _ = windows_sys::Win32::Graphics::Gdi::GetMonitorInfoW(
                                    handle,
                                    &mut monitor,
                                );
                                let x = target_x.clamp(
                                    monitor.rcWork.left,
                                    (monitor.rcWork.right - width).max(monitor.rcWork.left),
                                );
                                let y = target_y.clamp(
                                    monitor.rcWork.top,
                                    (monitor.rcWork.bottom - height).max(monitor.rcWork.top),
                                );
                                SetWindowPos(
                                    hwnd,
                                    HWND_TOPMOST,
                                    x,
                                    y,
                                    0,
                                    0,
                                    SWP_NOSIZE | SWP_NOACTIVATE,
                                );
                            }
                        } else {
                            let (x, y) = window.local_logical(lparam);
                            let touchpad_move = if let Some(PointerGesture::Touchpad {
                                last_x,
                                last_y,
                            }) = window.pointer_gesture.as_mut()
                            {
                                let dx = x - *last_x;
                                let dy = y - *last_y;
                                *last_x = x;
                                *last_y = y;
                                Some((dx.round() as i32, dy.round() as i32))
                            } else {
                                None
                            };
                            if let Some((dx, dy)) = touchpad_move {
                                let process_id = window.current_process_id();
                                if !send_pointer_input(process_id, 0, dx, dy) {
                                    window.state.set_error("无法向游戏窗口发送鼠标移动");
                                }
                            } else {
                                window.apply_input(Input::Pointer { x, y });
                            }
                        }
                    }
                });
                0
            }
            WM_LBUTTONUP => {
                let drag = ACTIVE.with(|active| {
                    active
                        .borrow_mut()
                        .as_mut()
                        .and_then(|window| window.drag.take())
                });
                if let Some(drag) = drag {
                    ACTIVE.with(|active| {
                        if let Some(window) = active.borrow_mut().as_mut()
                            && !drag.moved
                        {
                            window.apply_input(Input::Pointer {
                                x: drag.logical_x,
                                y: drag.logical_y,
                            });
                            window.apply_input(Input::PointerButton {
                                x: drag.logical_x,
                                y: drag.logical_y,
                                phase: Phase::Down,
                            });
                            window.apply_input(Input::PointerButton {
                                x: drag.logical_x,
                                y: drag.logical_y,
                                phase: Phase::Up,
                            });
                        }
                    });
                    unsafe {
                        if GetCapture() == hwnd {
                            ReleaseCapture();
                        }
                    }
                } else {
                    ACTIVE.with(|active| {
                        if let Some(window) = active.borrow_mut().as_mut() {
                            let (x, y) = window.local_logical(lparam);
                            let touchpad = matches!(
                                window.pointer_gesture,
                                Some(PointerGesture::Touchpad { .. })
                            );
                            if !touchpad {
                                window.apply_input(Input::PointerButton {
                                    x,
                                    y,
                                    phase: Phase::Up,
                                });
                            }
                            if window.finish_pointer_gesture(x, y) {
                                let _ = window.rebuild();
                            }
                        }
                    });
                    unsafe {
                        if GetCapture() == hwnd {
                            ReleaseCapture();
                        }
                    }
                }
                0
            }
            WM_CAPTURECHANGED => {
                ACTIVE.with(|active| {
                    if let Some(window) = active.borrow_mut().as_mut() {
                        window.drag = None;
                        if window.cancel_pointer_gesture() {
                            let _ = window.rebuild();
                        }
                    }
                });
                0
            }
            WM_MOUSEWHEEL => {
                ACTIVE.with(|active| {
                    if let Some(window) = active.borrow_mut().as_mut() {
                        let mut point = POINT {
                            x: (lparam & 0xffff) as u16 as i16 as i32,
                            y: ((lparam >> 16) & 0xffff) as u16 as i16 as i32,
                        };
                        unsafe {
                            windows_sys::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut point);
                        }
                        let scale = window.dpi_scale() as f32;
                        let delta = ((wparam >> 16) as u16 as i16) as f32 / 120.0;
                        window.apply_input(Input::Scroll {
                            x: point.x as f32 / scale,
                            y: point.y as f32 / scale,
                            delta: -delta * 48.0,
                        });
                    }
                });
                0
            }
            WM_MOUSELEAVE => {
                ACTIVE.with(|active| {
                    if let Some(window) = active.borrow_mut().as_mut() {
                        window.apply_input(Input::PointerLeft);
                    }
                });
                0
            }
            WM_TIMER if wparam == MENU_ANIMATION_TIMER_ID => {
                ACTIVE.with(|active| {
                    if let Some(window) = active.borrow_mut().as_mut() {
                        let elapsed = window.menu_animation_last.elapsed();
                        window.menu_animation_last = Instant::now();
                        window
                            .state
                            .advance_priority_menu(elapsed.as_secs_f64().min(1.0));
                        let _ = window.rebuild();
                    }
                });
                0
            }
            WM_TIMER if wparam == TIMER_ID => {
                ACTIVE.with(|active| {
                    if let Some(window) = active.borrow_mut().as_mut() {
                        if let Some(game_window) = current_game_window(&window.info) {
                            window.info.game_window = game_window as isize;
                            let current_process_id = runtime_process_id(&window.info);
                            if current_process_id != 0 {
                                window
                                    .active_process_id
                                    .store(current_process_id, Ordering::SeqCst);
                            }
                        }
                        let current_process_id =
                            window.active_process_id.load(Ordering::SeqCst);
                        let auto_fullscreen_changed = window.advance_auto_fullscreen();
                        let launcher_available =
                            find_window_for_process(window.info.launcher_process_id).is_some();
                        let launcher_changed =
                            window.state.set_launcher_available(launcher_available);
                        let metrics = read_process_metrics(
                            current_process_id,
                            &mut window.previous_cpu,
                        );
                        let metrics_changed = window.state.update_metrics(metrics);
                        let mut translation_changed = false;
                        if let Some(receiver) = window.translation_receiver.take() {
                            match receiver.try_recv() {
                                Ok(Ok((profile_name, TranslationOutcome::Fresh {
                                    image_hash,
                                    result,
                                }))) => {
                                    window.last_translation_hash = Some(image_hash);
                                    window.last_translation_result = Some(result.clone());
                                    window.apply_translation_result(&profile_name, result);
                                    translation_changed = true;
                                }
                                Ok(Ok((profile_name, TranslationOutcome::Deduped))) => {
                                    if let Some(result) = window.last_translation_result.clone() {
                                        window.apply_translation_result(&profile_name, result);
                                        translation_changed = true;
                                    }
                                }
                                Ok(Err(error)) => {
                                    window.state.set_translation_error(error);
                                    translation_changed = true;
                                }
                                Err(TryRecvError::Empty) => {
                                    window.translation_receiver = Some(receiver);
                                }
                                Err(TryRecvError::Disconnected) => {
                                    window
                                        .state
                                        .set_translation_error("屏幕翻译线程提前退出。");
                                    translation_changed = true;
                                }
                            }
                        }
                        let auto_enabled = window
                            .state
                            .settings
                            .screen_translation
                            .auto_translate_enabled
                            && window
                                .state
                                .settings
                                .screen_translation
                                .active_profile()
                                .is_some();
                        if !auto_enabled {
                            window.auto_translate_last_at = Instant::now();
                        } else if window.translation_receiver.is_none() {
                            let interval = window
                                .state
                                .settings
                                .screen_translation
                                .auto_translate_interval_seconds
                                .clamp(1, 15) as u64;
                            if window.auto_translate_last_at.elapsed()
                                >= Duration::from_secs(interval)
                            {
                                window.auto_translate_last_at = Instant::now();
                                let had_error = window.state.translation_error.is_some();
                                window.start_translation(false);
                                if had_error != window.state.translation_error.is_some() {
                                    translation_changed = true;
                                }
                            }
                        }
                        let macros_changed = window.drain_macro_events();
                        let graphics_changed = window.sync_graphics_pipeline();
                        if auto_fullscreen_changed
                            || launcher_changed
                            || metrics_changed
                            || translation_changed
                            || macros_changed
                            || graphics_changed
                        {
                            let _ = window.rebuild();
                        }
                    }
                });
                0
            }
            WM_CLOSE => {
                unsafe {
                    DestroyWindow(hwnd);
                }
                0
            }
            WM_DESTROY => {
                unsafe {
                    PostQuitMessage(0);
                }
                0
            }
            WM_NCCREATE => 1,
            WM_ACTIVATE => 0,
            _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
        }
    }

    fn screenshot_directory() -> Result<PathBuf, String> {
        let mut raw = ptr::null_mut();
        let result = unsafe {
            SHGetKnownFolderPath(
                &FOLDERID_Pictures,
                0x0000_8000,
                ptr::null_mut(),
                &mut raw,
            )
        };
        if result < 0 || raw.is_null() {
            return Err("Windows Pictures folder is unavailable".into());
        }
        let mut length = 0_usize;
        unsafe {
            while *raw.add(length) != 0 {
                length += 1;
            }
        }
        let path = unsafe {
            let wide = std::slice::from_raw_parts(raw, length);
            let value = std::ffi::OsString::from_wide(wide);
            CoTaskMemFree(raw.cast());
            PathBuf::from(value)
        };
        Ok(path.join("GameLaucher"))
    }

    fn priority_label(value: &str) -> &'static str {
        match value {
            "idle" => "低",
            "below_normal" => "低于普通",
            "above_normal" => "高于普通",
            "high" => "高",
            _ => "普通",
        }
    }

    fn refresh_media_state(
        state: &mut RuntimeOverlayState,
        media_control: &RuntimeMediaControl,
        info: &RuntimeOverlayInfo,
    ) {
        state.media_controls_loading = true;
        let process_id = runtime_process_id(info);
        let game_window = current_game_window(info)
            .map(|window| window as isize)
            .unwrap_or(0);
        let mut failure = None;
        match media_control.read_audio(process_id) {
            Ok(audio) => state.audio_state = audio,
            Err(error) => failure = Some(error),
        }
        match media_control.read_brightness(game_window) {
            Ok(brightness) => state.brightness_state = brightness,
            Err(error) => {
                if failure.is_none() {
                    failure = Some(error);
                }
            }
        }
        state.media_controls_loading = false;
        if let Some(error) = failure {
            state.set_error(error);
        }
    }

    fn set_priority(process_id: u32, priority: &str) -> Result<(), String> {
        let class = match priority {
            "idle" => IDLE_PRIORITY_CLASS,
            "below_normal" => BELOW_NORMAL_PRIORITY_CLASS,
            "normal" => NORMAL_PRIORITY_CLASS,
            "above_normal" => ABOVE_NORMAL_PRIORITY_CLASS,
            "high" => HIGH_PRIORITY_CLASS,
            _ => return Err("Unsupported process priority value".into()),
        };
        if process_id == 0 {
            return Err("游戏进程不可用".into());
        }
        unsafe {
            let process = OpenProcess(
                PROCESS_SET_INFORMATION | PROCESS_QUERY_INFORMATION,
                0,
                process_id,
            );
            if process.is_null() {
                return Err(format!("OpenProcess failed: {}", GetLastError()));
            }
            let ok = SetPriorityClass(process, class) != 0;
            let error = GetLastError();
            CloseHandle(process);
            if !ok {
                return Err(format!("SetPriorityClass failed: {error}"));
            }
        }
        Ok(())
    }

    fn read_process_metrics(
        process_id: u32,
        previous_cpu: &mut Option<(Instant, u64)>,
    ) -> RuntimeOverlayMetrics {
        if process_id == 0 {
            return RuntimeOverlayMetrics::default();
        }
        unsafe {
            let process = OpenProcess(
                PROCESS_QUERY_INFORMATION | PROCESS_VM_READ,
                0,
                process_id,
            );
            if process.is_null() {
                return RuntimeOverlayMetrics::default();
            }
            let mut creation = windows_sys::Win32::Foundation::FILETIME::default();
            let mut exit = windows_sys::Win32::Foundation::FILETIME::default();
            let mut kernel = windows_sys::Win32::Foundation::FILETIME::default();
            let mut user = windows_sys::Win32::Foundation::FILETIME::default();
            let mut cpu_percent = None;
            if GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) != 0 {
                let cpu = filetime_value(kernel).saturating_add(filetime_value(user));
                let now = Instant::now();
                if let Some((last_time, last_cpu)) = previous_cpu.as_ref() {
                    let wall = now.duration_since(*last_time).as_secs_f64();
                    if wall > 0.0 && cpu >= *last_cpu {
                        cpu_percent =
                            Some((cpu.saturating_sub(*last_cpu) as f64 / 1.0e7 / wall * 100.0) as f32);
                    }
                }
                *previous_cpu = Some((now, cpu));
            }
            let mut memory = PROCESS_MEMORY_COUNTERS {
                cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
                ..PROCESS_MEMORY_COUNTERS::default()
            };
            let ok_memory =
                GetProcessMemoryInfo(process, &mut memory, memory.cb) != 0;
            let mut min_set = 0usize;
            let mut max_set = 0usize;
            let _ = GetProcessWorkingSetSize(process, &mut min_set, &mut max_set);
            CloseHandle(process);
            RuntimeOverlayMetrics {
                running: true,
                cpu_percent,
                working_set_bytes: if ok_memory {
                    Some(memory.WorkingSetSize as u64)
                } else if max_set > 0 {
                    Some(max_set as u64)
                } else {
                    None
                },
                private_bytes: if ok_memory {
                    Some(memory.PagefileUsage as u64)
                } else {
                    None
                },
            }
        }
    }

    fn filetime_value(time: windows_sys::Win32::Foundation::FILETIME) -> u64 {
        (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
    }

    fn send_keys(process_id: u32, keys: &[i32]) -> bool {
        let mut sent = true;
        for key in keys {
            sent &= send_key_event(process_id, *key, true);
            sent &= send_key_event(process_id, *key, false);
        }
        sent
    }

    fn is_touchpad_node_key(key: &str) -> bool {
        let Some(rest) = key.strip_prefix("windows-overlay-touchpad-") else {
            return false;
        };
        rest == "default"
            || rest
                .strip_prefix("custom-")
                .is_some_and(|index| !index.is_empty() && index.chars().all(|ch| ch.is_ascii_digit()))
    }

    fn focus_process_window(process_id: u32) -> Option<HWND> {
        let target = find_process_window(process_id)?;
        unsafe {
            if IsIconic(target) != 0 {
                ShowWindow(target, SW_RESTORE);
            } else {
                ShowWindow(target, SW_SHOW);
            }
            SetForegroundWindow(target);
        }
        Some(target)
    }

    fn ensure_cursor_inside_window(target: HWND) -> bool {
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(target, &mut rect) } == 0 {
            return false;
        }
        let mut cursor = POINT::default();
        if unsafe { GetCursorPos(&mut cursor) } != 0
            && cursor.x >= rect.left
            && cursor.x < rect.right
            && cursor.y >= rect.top
            && cursor.y < rect.bottom
        {
            return true;
        }
        let center_x = rect.left + (rect.right - rect.left) / 2;
        let center_y = rect.top + (rect.bottom - rect.top) / 2;
        unsafe { SetCursorPos(center_x, center_y) != 0 }
    }

    fn move_cursor_to_window_center(target: HWND) -> bool {
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(target, &mut rect) } == 0 {
            return false;
        }
        let center_x = rect.left + (rect.right - rect.left) / 2;
        let center_y = rect.top + (rect.bottom - rect.top) / 2;
        unsafe { SetCursorPos(center_x, center_y) != 0 }
    }

    fn send_key_event(process_id: u32, key_code: i32, pressed: bool) -> bool {
        if key_code <= 0 || focus_process_window(process_id).is_none() {
            return false;
        }
        let mut input = INPUT {
            r#type: INPUT_KEYBOARD,
            ..INPUT::default()
        };
        input.Anonymous.ki = KEYBDINPUT {
            wVk: key_code as u16,
            wScan: 0,
            dwFlags: if pressed { 0 } else { KEYEVENTF_KEYUP },
            time: 0,
            dwExtraInfo: 0,
        };
        unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) == 1 }
    }

    fn send_mouse_flag(flag: u32) -> bool {
        let mut input = INPUT {
            r#type: INPUT_MOUSE,
            ..INPUT::default()
        };
        input.Anonymous.mi = MOUSEINPUT {
            dx: 0,
            dy: 0,
            mouseData: 0,
            dwFlags: flag,
            time: 0,
            dwExtraInfo: 0,
        };
        unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) == 1 }
    }

    fn send_pointer_input(process_id: u32, phase: u8, dx: i32, dy: i32) -> bool {
        let Some(target) = focus_process_window(process_id) else {
            return false;
        };
        if phase == 0 || phase == 1 {
            ensure_cursor_inside_window(target);
        }
        let mut input = INPUT {
            r#type: INPUT_MOUSE,
            ..INPUT::default()
        };
        input.Anonymous.mi = MOUSEINPUT {
            dx,
            dy,
            mouseData: 0,
            dwFlags: match phase {
                0 => MOUSEEVENTF_MOVE,
                1 => MOUSEEVENTF_LEFTDOWN,
                2 => MOUSEEVENTF_LEFTUP,
                _ => return false,
            },
            time: 0,
            dwExtraInfo: 0,
        };
        unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) == 1 }
    }

    fn send_pointer_click(process_id: u32) -> bool {
        let Some(target) = focus_process_window(process_id) else {
            return false;
        };
        if !move_cursor_to_window_center(target) {
            return false;
        }
        thread::sleep(Duration::from_millis(120));
        if !send_mouse_flag(MOUSEEVENTF_LEFTDOWN) {
            return false;
        }
        thread::sleep(Duration::from_millis(40));
        send_mouse_flag(MOUSEEVENTF_LEFTUP)
    }

    fn find_window_for_process(process_id: u32) -> Option<HWND> {
        crate::windows_runtime_targets::find_exact_process_window(process_id)
            .map(|handle| handle as HWND)
    }

    fn find_process_window(process_id: u32) -> Option<HWND> {
        crate::windows_runtime_targets::find_main_window_for_process(
            process_id,
            false,
            &HashMap::new(),
        )
        .map(|handle| handle as HWND)
    }

    fn current_game_window(info: &RuntimeOverlayInfo) -> Option<HWND> {
        let stored = info.game_window as HWND;
        if !stored.is_null()
            && unsafe { IsWindow(stored) } != 0
            && unsafe { IsWindowVisible(stored) } != 0
        {
            let process_id = crate::windows_runtime_targets::window_process_id(stored as isize);
            if crate::windows_runtime_targets::build_process_tree(info.process_id)
                .contains(&process_id)
            {
                return Some(stored);
            }
        }
        find_process_window(info.process_id)
    }

    fn runtime_process_id(info: &RuntimeOverlayInfo) -> u32 {
        if let Some(window) = current_game_window(info) {
            let process_id =
                crate::windows_runtime_targets::window_process_id(window as isize);
            if process_id != 0 {
                return process_id;
            }
        }
        crate::windows_runtime_targets::resolve_runtime_process_id(info.process_id)
    }

    fn terminate_process(process_id: u32) {
        terminate_process_tree(process_id);
    }
}

#[cfg(test)]
#[path = "runtime_overlay_window_tests.rs"]
mod tests;
