use std::{
    cell::Cell,
    mem::size_of,
    ptr::null_mut,
    rc::Rc,
    sync::{Arc, Weak},
};

use windows_sys::Win32::{
    Foundation::{GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{
        Dwm::{
            DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
            DWMWCP_ROUND, DwmDefWindowProc, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
        },
        Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
            ScreenToClient,
        },
    },
    System::Threading::GetCurrentThreadId,
    UI::{
        Controls::{HOVER_DEFAULT, MARGINS},
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetClientRect, GetSystemMenu, GetWindowRect, GetWindowThreadProcessId, HTBOTTOM,
            HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTCLOSE, HTLEFT, HTMAXBUTTON,
            HTMINBUTTON, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsIconic, IsWindow, IsZoomed,
            MINMAXINFO, PostMessageW, SPI_SETHIGHCONTRAST, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE,
            SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
            SWP_NOZORDER, SetWindowPos, ShowWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
            WM_CLOSE, WM_DWMCOMPOSITIONCHANGED, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_NCACTIVATE,
            WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP,
            WM_NCMOUSEHOVER, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_NCPAINT, WM_NCRBUTTONUP,
            WM_SETTINGCHANGE, WM_SIZE, WM_SYSCOMMAND, WM_THEMECHANGED,
        },
    },
};
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

use super::{ChromeCaptionButton, ChromeVisualState, WindowChromeError};

#[derive(Clone, Copy)]
struct CallbackError {
    operation: &'static str,
    code: u32,
}

struct Shared {
    window: Weak<Window>,
    state: Cell<ChromeVisualState>,
    error: Cell<Option<CallbackError>>,
    installed: Cell<bool>,
    dark: Cell<Option<bool>>,
    #[cfg(feature = "window-backdrop")]
    backdrop_change: Cell<Option<bool>>,
    caption_client_left: Cell<f64>,
    minimum_size: Cell<Option<(f64, f64)>>,
}

impl Shared {
    fn update(&self, state: ChromeVisualState) {
        if self.state.replace(state) != state {
            if let Some(window) = self.window.upgrade() {
                window.request_redraw();
            }
        }
    }
    fn report(&self, operation: &'static str) {
        self.report_code(operation, unsafe { GetLastError() });
    }
    fn report_code(&self, operation: &'static str, code: u32) {
        self.error.set(Some(CallbackError { operation, code }));
        if let Some(window) = self.window.upgrade() {
            window.request_redraw();
        }
    }
}

/// `Rc` makes this non-Send: subclass operations must remain on the window
/// event thread. One extra Rc belongs to the registered Win32 callback.
pub(super) struct NativeChrome {
    window: Arc<Window>,
    hwnd: HWND,
    id: usize,
    shared: Rc<Shared>,
}

impl NativeChrome {
    pub fn size_initial_client(&self, width: f64, height: f64) -> Result<(), WindowChromeError> {
        // winit initially allows room for the system caption and resize frame.
        // WM_NCCALCSIZE now makes the entire outer rectangle the client area.
        let size = winit::dpi::LogicalSize::new(width, height)
            .to_physical::<u32>(self.window.scale_factor());
        if self.window.inner_size() != size {
            let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOOWNERZORDER | SWP_NOZORDER;
            if unsafe {
                SetWindowPos(
                    self.hwnd,
                    null_mut(),
                    0,
                    0,
                    size.width as i32,
                    size.height as i32,
                    flags,
                )
            } == 0
            {
                return Err(last_error("SetWindowPos(initial client size)"));
            }
        }
        Ok(())
    }

    pub fn set_minimum_size(&self, width: f64, height: f64) {
        self.shared.minimum_size.set(Some((width, height)));
    }

    pub fn set_caption_client_left(&self, width: f64) {
        self.shared.caption_client_left.set(width);
    }

    pub fn install(window: Arc<Window>) -> Result<Self, WindowChromeError> {
        if !window.is_decorated() {
            return Err(WindowChromeError::Unsupported(
                "Win32 standard window styles are required",
            ));
        }
        let handle = window
            .window_handle()
            .map_err(|error| WindowChromeError::Platform(error.to_string()))?;
        let RawWindowHandle::Win32(raw) = handle.as_raw() else {
            return Err(WindowChromeError::Unsupported("not a Win32 window"));
        };
        let hwnd = raw.hwnd.get() as HWND;
        if unsafe { IsWindow(hwnd) } == 0 {
            return Err(WindowChromeError::Unsupported(
                "native window no longer exists",
            ));
        }
        let thread = unsafe { GetWindowThreadProcessId(hwnd, null_mut()) };
        if thread == 0 {
            return Err(last_error("GetWindowThreadProcessId"));
        }
        if thread != unsafe { GetCurrentThreadId() } {
            return Err(WindowChromeError::Unsupported(
                "install on the window event thread",
            ));
        }
        let shared = Rc::new(Shared {
            window: Arc::downgrade(&window),
            state: Cell::new(ChromeVisualState {
                maximized: window.is_maximized(),
                ..Default::default()
            }),
            error: Cell::new(None),
            installed: Cell::new(true),
            dark: Cell::new(None),
            #[cfg(feature = "window-backdrop")]
            backdrop_change: Cell::new(None),
            caption_client_left: Cell::new(0.0),
            minimum_size: Cell::new(None),
        });
        let id = Rc::as_ptr(&shared) as usize;
        let raw = Rc::into_raw(shared.clone()) as usize;
        if unsafe { SetWindowSubclass(hwnd, Some(subclass), id, raw) } == 0 {
            unsafe {
                drop(Rc::from_raw(raw as *const Shared));
            }
            return Err(last_error("SetWindowSubclass"));
        }
        let mut native = Self {
            window,
            hwnd,
            id,
            shared,
        };
        if let Err(error) = native.refresh_frame() {
            return match native.uninstall() {
                Ok(()) => Err(error),
                Err(cleanup) => Err(WindowChromeError::Platform(format!(
                    "{error}; cleanup: {cleanup}"
                ))),
            };
        }
        Ok(native)
    }

    #[cfg(feature = "window-backdrop")]
    pub fn take_backdrop_change(&self) -> Option<bool> {
        self.shared.backdrop_change.take()
    }

    pub fn visual_state(&self) -> ChromeVisualState {
        self.shared.state.get()
    }

    pub fn is_installed(&self) -> bool {
        self.shared.installed.get()
    }

    pub fn set_theme(&self, dark: bool) -> Result<(), WindowChromeError> {
        set_dark_mode(self.hwnd, dark)?;
        self.shared.dark.set(Some(dark));
        set_corner_preference(self.hwnd)
    }

    pub fn take_error(&self) -> Option<WindowChromeError> {
        self.shared
            .error
            .take()
            .map(|error| WindowChromeError::Native {
                operation: error.operation,
                code: Some(error.code),
            })
    }

    pub fn uninstall(&mut self) -> Result<(), WindowChromeError> {
        if !self.shared.installed.get() {
            return Ok(());
        }
        if unsafe { GetCurrentThreadId() }
            != unsafe { GetWindowThreadProcessId(self.hwnd, null_mut()) }
        {
            return Err(WindowChromeError::Unsupported(
                "remove on the window event thread",
            ));
        }
        if unsafe { RemoveWindowSubclass(self.hwnd, Some(subclass), self.id) } == 0 {
            return Err(last_error("RemoveWindowSubclass"));
        }
        self.shared.installed.set(false);
        unsafe {
            drop(Rc::from_raw(Rc::as_ptr(&self.shared)));
        }
        refresh_window_frame(self.hwnd)?;
        Ok(())
    }

    fn refresh_frame(&mut self) -> Result<(), WindowChromeError> {
        let margins = MARGINS {
            cxLeftWidth: 0,
            cxRightWidth: 0,
            cyTopHeight: 1,
            cyBottomHeight: 0,
        };
        let result = unsafe { DwmExtendFrameIntoClientArea(self.hwnd, &margins) };
        if result < 0 {
            return Err(WindowChromeError::Platform(format!(
                "DwmExtendFrameIntoClientArea HRESULT {result:#x}"
            )));
        }
        refresh_window_frame(self.hwnd)
    }
}

impl Drop for NativeChrome {
    fn drop(&mut self) {
        if let Err(error) = self.uninstall() {
            eprintln!("window chrome cleanup: {error}");
        }
        let _ = &self.window;
    }
}

fn refresh_window_frame(hwnd: HWND) -> Result<(), WindowChromeError> {
    let flags = SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED;
    if unsafe { SetWindowPos(hwnd, null_mut(), 0, 0, 0, 0, flags) } == 0 {
        return Err(last_error("SetWindowPos"));
    }
    Ok(())
}

fn last_error(operation: &'static str) -> WindowChromeError {
    WindowChromeError::Native {
        operation,
        code: Some(unsafe { GetLastError() }),
    }
}

fn set_dark_mode(hwnd: HWND, dark: bool) -> Result<(), WindowChromeError> {
    let value: i32 = i32::from(dark);
    set_dwm_attribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
        value,
        "DwmSetWindowAttribute(dark mode)",
    )
}

fn set_corner_preference(hwnd: HWND) -> Result<(), WindowChromeError> {
    let value = if unsafe { IsZoomed(hwnd) } != 0 {
        DWMWCP_DONOTROUND
    } else {
        DWMWCP_ROUND
    };
    set_dwm_attribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE as u32,
        value,
        "DwmSetWindowAttribute(corner preference)",
    )
}

fn set_dwm_attribute(
    hwnd: HWND,
    attribute: u32,
    value: i32,
    operation: &'static str,
) -> Result<(), WindowChromeError> {
    let result = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attribute,
            (&value as *const i32).cast(),
            size_of::<i32>() as u32,
        )
    };
    if result < 0 {
        Err(WindowChromeError::Native {
            operation,
            code: Some(result as u32),
        })
    } else {
        Ok(())
    }
}

fn report_dwm_error(shared: &Shared, result: Result<(), WindowChromeError>) {
    if let Err(WindowChromeError::Native {
        operation,
        code: Some(code),
    }) = result
    {
        shared.report_code(operation, code);
    }
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let shared = unsafe { &*(data as *const Shared) };
    if message == WM_NCDESTROY {
        if shared.installed.replace(false) {
            if unsafe { RemoveWindowSubclass(hwnd, Some(subclass), id) } == 0 {
                shared.report("RemoveWindowSubclass(WM_NCDESTROY)");
            }
            let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
            unsafe {
                drop(Rc::from_raw(data as *const Shared));
            }
            return result;
        }
        return unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
    }
    if message == WM_NCHITTEST {
        return hit_test(hwnd, lparam, shared).map_or_else(
            || unsafe { DefSubclassProc(hwnd, message, wparam, lparam) },
            |hit| hit as LRESULT,
        );
    }
    let caption = caption_button(wparam as u32);
    match message {
        WM_NCMOUSEMOVE | WM_NCMOUSEHOVER => {
            let mut tracking = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_NONCLIENT | TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: HOVER_DEFAULT,
            };
            if unsafe { TrackMouseEvent(&mut tracking) } == 0 {
                shared.report("TrackMouseEvent");
            }
            let mut state = shared.state.get();
            state.hovered = caption;
            if state.pressed != caption {
                state.pressed = None;
            }
            shared.update(state);
        }
        WM_NCLBUTTONDOWN if caption.is_some() => {
            let mut state = shared.state.get();
            state.hovered = caption;
            state.pressed = caption;
            shared.update(state);
            return 0;
        }
        WM_NCLBUTTONUP => {
            let mut state = shared.state.get();
            let pressed = state.pressed.take();
            state.hovered = caption;
            shared.update(state);
            if pressed.is_some() && pressed == caption {
                match pressed.expect("pressed caption was checked") {
                    ChromeCaptionButton::Minimize => unsafe {
                        ShowWindow(hwnd, SW_MINIMIZE);
                    },
                    ChromeCaptionButton::Maximize => unsafe {
                        ShowWindow(
                            hwnd,
                            if IsZoomed(hwnd) != 0 {
                                SW_RESTORE
                            } else {
                                SW_MAXIMIZE
                            },
                        );
                    },
                    ChromeCaptionButton::Close => {
                        if unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) } == 0 {
                            shared.report("PostMessageW(WM_CLOSE)");
                        }
                    }
                }
                return 0;
            }
        }
        WM_NCMOUSELEAVE => {
            let mut state = shared.state.get();
            state.hovered = None;
            state.pressed = None;
            shared.update(state);
        }
        WM_NCRBUTTONUP if wparam as u32 == HTCAPTION => {
            let menu = unsafe { GetSystemMenu(hwnd, 0) };
            if menu.is_null() {
                shared.report("GetSystemMenu");
                return 0;
            }
            let (x, y) = point_from_lparam(lparam);
            let command = unsafe {
                TrackPopupMenu(
                    menu,
                    TPM_RETURNCMD | TPM_RIGHTBUTTON,
                    x,
                    y,
                    0,
                    hwnd,
                    std::ptr::null(),
                )
            };
            if command != 0
                && unsafe { PostMessageW(hwnd, WM_SYSCOMMAND, command as usize, 0) } == 0
            {
                shared.report("PostMessageW(WM_SYSCOMMAND)");
            }
            return 0;
        }
        WM_SIZE => {
            let mut state = shared.state.get();
            let maximized = unsafe { IsZoomed(hwnd) } != 0;
            if state.maximized != maximized && shared.dark.get().is_some() {
                report_dwm_error(shared, set_corner_preference(hwnd));
            }
            state.maximized = maximized;
            shared.update(state);
        }
        WM_THEMECHANGED | WM_SETTINGCHANGE | WM_DWMCOMPOSITIONCHANGED => {
            if (message == WM_THEMECHANGED || wparam as u32 == SPI_SETHIGHCONTRAST)
                && let Some(dark) = shared.dark.get()
            {
                report_dwm_error(shared, set_dark_mode(hwnd, dark));
                report_dwm_error(shared, set_corner_preference(hwnd));
            }
            // The window proc is re-entrant. Coalesce broadcasts and defer
            // probing and reconfiguration until the next host frame.
            #[cfg(feature = "window-backdrop")]
            {
                let reset = message != WM_SETTINGCHANGE;
                shared
                    .backdrop_change
                    .set(Some(reset || shared.backdrop_change.get() == Some(true)));
                if let Some(window) = shared.window.upgrade() {
                    window.request_redraw();
                }
            }
        }
        _ => (),
    }
    let mut dwm_result: LRESULT = 0;
    if message != WM_GETMINMAXINFO
        && unsafe { DwmDefWindowProc(hwnd, message, wparam, lparam, &mut dwm_result) } != 0
    {
        return dwm_result;
    }
    match message {
        WM_GETMINMAXINFO => {
            // Preserve winit's tracking limits while fitting the collapsed
            // non-client frame to this monitor's work area.
            let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
            // Our WM_NCCALCSIZE removes the native frame. Use the actual
            // per-monitor DPI and the window's own logical minimum, including
            // detached windows that specify smaller constraints.
            let info = unsafe { &mut *(lparam as *mut MINMAXINFO) };
            if let Some((width, height)) = shared.minimum_size.get() {
                let dpi = unsafe { GetDpiForWindow(hwnd) };
                if dpi != 0 {
                    let physical = |dp: f64| (dp * f64::from(dpi) / 96.0).ceil() as i32;
                    info.ptMinTrackSize.x = physical(width);
                    info.ptMinTrackSize.y = physical(height);
                } else {
                    shared.report("GetDpiForWindow");
                }
            }
            let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
            let mut bounds = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !monitor.is_null() && unsafe { GetMonitorInfoW(monitor, &mut bounds) } != 0 {
                info.ptMaxPosition.x = bounds.rcWork.left - bounds.rcMonitor.left;
                info.ptMaxPosition.y = bounds.rcWork.top - bounds.rcMonitor.top;
                info.ptMaxSize.x = bounds.rcWork.right - bounds.rcWork.left;
                info.ptMaxSize.y = bounds.rcWork.bottom - bounds.rcWork.top;
            } else {
                shared.report("GetMonitorInfoW");
            }
            result
        }
        WM_NCCALCSIZE => 0,
        WM_NCACTIVATE if unsafe { IsIconic(hwnd) } == 0 => 1,
        WM_NCPAINT | 0x00ae | 0x00af => 0,
        WM_ERASEBKGND => 1,
        _ => unsafe { DefSubclassProc(hwnd, message, wparam, lparam) },
    }
}

fn caption_button(hit: u32) -> Option<ChromeCaptionButton> {
    match hit {
        HTMINBUTTON => Some(ChromeCaptionButton::Minimize),
        HTMAXBUTTON => Some(ChromeCaptionButton::Maximize),
        HTCLOSE => Some(ChromeCaptionButton::Close),
        _ => None,
    }
}

fn point_from_lparam(value: LPARAM) -> (i32, i32) {
    let value = value as u32;
    (
        (value as u16 as i16) as i32,
        ((value >> 16) as u16 as i16) as i32,
    )
}

fn hit_test(hwnd: HWND, position: LPARAM, shared: &Shared) -> Option<u32> {
    let (x, y) = point_from_lparam(position);
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
        shared.report("GetWindowRect");
        return None;
    }
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        shared.report("GetDpiForWindow");
        return None;
    }
    let scale = f64::from(dpi) / 96.0;
    if unsafe { IsZoomed(hwnd) } == 0 {
        let border = (8.0 * scale) as i32;
        let left = x >= rect.left && x < rect.left + border;
        let right = x < rect.right && x >= rect.right - border;
        let top = y >= rect.top && y < rect.top + border;
        let bottom = y < rect.bottom && y >= rect.bottom - border;
        let hit = match (left, right, top, bottom) {
            (true, _, true, _) => Some(HTTOPLEFT),
            (_, true, true, _) => Some(HTTOPRIGHT),
            (true, _, _, true) => Some(HTBOTTOMLEFT),
            (_, true, _, true) => Some(HTBOTTOMRIGHT),
            (true, _, _, _) => Some(HTLEFT),
            (_, true, _, _) => Some(HTRIGHT),
            (_, _, true, _) => Some(HTTOP),
            (_, _, _, true) => Some(HTBOTTOM),
            _ => None,
        };
        if hit.is_some() {
            return hit;
        }
    }
    let mut point = POINT { x, y };
    if unsafe { ScreenToClient(hwnd, &mut point) } == 0 {
        shared.report("ScreenToClient");
        return None;
    }
    let mut client = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut client) } == 0 {
        shared.report("GetClientRect");
        return None;
    }
    if point.y < 0 || point.y >= (32.0 * scale) as i32 || point.x < 0 {
        return Some(HTCLIENT);
    }
    let width = (46.0 * scale) as i32;
    let first = client.right - width * 3;
    if point.x >= first && point.x < client.right {
        return Some(match (point.x - first) / width.max(1) {
            0 => HTMINBUTTON,
            1 => HTMAXBUTTON,
            _ => HTCLOSE,
        });
    }
    if point.x < (shared.caption_client_left.get() * scale) as i32 {
        return Some(HTCLIENT);
    }
    Some(HTCAPTION)
}
