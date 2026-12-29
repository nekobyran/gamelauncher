use std::{
    ffi::c_void,
    mem::{size_of, transmute},
    ptr::null_mut,
    sync::Arc,
};

use windows_sys::Win32::{
    Foundation::{GetLastError, HWND},
    Graphics::Dwm::{
        DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW,
        DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmExtendFrameIntoClientArea,
        DwmIsCompositionEnabled, DwmSetWindowAttribute,
    },
    System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        Controls::MARGINS,
        WindowsAndMessaging::{
            GetSystemMetrics, IsWindow, SM_REMOTESESSION, SPI_GETHIGHCONTRAST, SWP_FRAMECHANGED,
            SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
            SystemParametersInfoW,
        },
    },
};
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

use super::{
    WindowBackdropError, WindowBackdropKind, WindowBackdropPresentation, WindowBackdropReceipt,
    WindowBackdropRequest, WindowBackdropUnavailable, WindowSurfaceAlpha,
};

/// Keeps the window alive while native backdrop operations are in flight.
/// The host must explicitly release the material before dropping its window.
pub struct WindowBackdrop {
    window: Arc<Window>,
    configured: Option<WindowBackdropKind>,
    custom_chrome: bool,
}

impl WindowBackdrop {
    pub fn new(window: Arc<Window>) -> Self {
        Self {
            window,
            configured: None,
            custom_chrome: false,
        }
    }

    pub(crate) fn with_custom_chrome(mut self, enabled: bool) -> Self {
        self.custom_chrome = enabled;
        self
    }

    pub fn configured_kind(&self) -> Option<WindowBackdropKind> {
        self.configured
    }

    /// Read the OS preference on activation, never on the render path.
    pub fn transparency_enabled() -> Result<bool, WindowBackdropError> {
        use windows_sys::{
            Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS},
            Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
            core::w,
        };
        let mut enabled = 0u32;
        let mut size = size_of::<u32>() as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                w!("EnableTransparency"),
                RRF_RT_REG_DWORD,
                null_mut(),
                (&raw mut enabled).cast(),
                &mut size,
            )
        };
        match status {
            ERROR_SUCCESS => Ok(enabled != 0),
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(true),
            _ => Err(WindowBackdropError::NativeCall {
                operation: "RegGetValueW(EnableTransparency)",
                code: Some(i64::from(status)),
            }),
        }
    }

    pub fn probe(&self) -> Result<(), WindowBackdropError> {
        self.hwnd()?;
        Self::probe_environment()
    }

    /// Check the desktop environment on activation or a system notification,
    /// without creating a brush or changing the user's requested preference.
    pub fn probe_environment() -> Result<(), WindowBackdropError> {
        let version = windows_version()?;
        if version.major < 10 || version.build < 22621 {
            return Err(WindowBackdropError::Unavailable(
                WindowBackdropUnavailable::OsVersion {
                    build: version.build,
                },
            ));
        }
        let mut composition = 0;
        hresult("DwmIsCompositionEnabled", unsafe {
            DwmIsCompositionEnabled(&mut composition)
        })?;
        if composition == 0 {
            return Err(WindowBackdropError::Unavailable(
                WindowBackdropUnavailable::CompositionDisabled,
            ));
        }
        if unsafe { GetSystemMetrics(SM_REMOTESESSION) } != 0 {
            return Err(WindowBackdropError::Unavailable(
                WindowBackdropUnavailable::RemoteSession,
            ));
        }
        if !Self::transparency_enabled()? {
            return Err(WindowBackdropError::Unavailable(
                WindowBackdropUnavailable::TransparencyDisabled,
            ));
        }
        let mut contrast = HIGHCONTRASTW {
            cbSize: size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        let result = unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                contrast.cbSize,
                (&mut contrast as *mut HIGHCONTRASTW).cast::<c_void>(),
                0,
            )
        };
        if result == 0 {
            return Err(last_error("SystemParametersInfoW"));
        }
        if contrast.dwFlags & HCF_HIGHCONTRASTON != 0 {
            return Err(WindowBackdropError::Unavailable(
                WindowBackdropUnavailable::HighContrast,
            ));
        }
        Ok(())
    }

    pub fn apply(
        &mut self,
        request: WindowBackdropRequest,
    ) -> Result<WindowBackdropReceipt, WindowBackdropError> {
        let hwnd = self.hwnd()?;
        if !request.enabled {
            if let Some(kind) = self.configured {
                clear_material(hwnd, kind, self.custom_chrome)?;
                self.configured = None;
            }
            return Ok(receipt(None, request.surface_alpha));
        }
        self.probe()?;
        if let Some(previous) = self.configured {
            if previous != request.kind {
                clear_material(hwnd, previous, self.custom_chrome)?;
                self.configured = None;
            }
        }
        // Match the original FlutterDesign client-area host. Its frame
        // restores only the shadow; the accent brush supplies the blur.
        let client = request.kind == WindowBackdropKind::ClientAcrylic;
        if client {
            accent(hwnd, false, request.dark)?;
        }
        extend_frame(hwnd, !client, self.custom_chrome)?;
        set_dark(hwnd, request.dark)?;
        match request.kind {
            WindowBackdropKind::ClientAcrylic => accent(hwnd, true, request.dark)?,
            WindowBackdropKind::SystemMain => set_system_backdrop(hwnd, DWMSBT_MAINWINDOW)?,
            WindowBackdropKind::SystemTransient => {
                set_system_backdrop(hwnd, DWMSBT_TRANSIENTWINDOW)?
            }
            WindowBackdropKind::SystemTabbed => set_system_backdrop(hwnd, DWMSBT_TABBEDWINDOW)?,
        }
        self.configured = Some(request.kind);
        Ok(receipt(self.configured, request.surface_alpha))
    }

    /// The normal softbuffer contract reserves the high byte. With an active
    /// DWM material transfer top-down premultiplied BGRA directly instead.
    pub(crate) fn present_bgra(
        &self,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<(), WindowBackdropError> {
        self.present_bgra_rows(width, height, pixels, 0..height)
    }

    /// Transfer only the changed physical rows while keeping the full frame
    /// dimensions for source-coordinate interpretation.
    pub(crate) fn present_bgra_rows(
        &self,
        width: u32,
        height: u32,
        pixels: &[u8],
        rows: std::ops::Range<u32>,
    ) -> Result<(), WindowBackdropError> {
        use windows_sys::Win32::Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, ReleaseDC,
            SetDIBitsToDevice,
        };
        let hwnd = self.hwnd()?;
        if pixels.len() != width as usize * height as usize * 4 {
            return Err(WindowBackdropError::WindowHandle(
                "invalid BGRA surface size".into(),
            ));
        }
        let invalidated =
            unsafe { windows_sys::Win32::Graphics::Gdi::GetUpdateRect(hwnd, null_mut(), 0) } != 0;
        if rows.is_empty() && !invalidated {
            return Ok(());
        }
        let rows = if invalidated { 0..height } else { rows };
        if rows.end > height || rows.start >= rows.end {
            return Err(WindowBackdropError::WindowHandle(
                "invalid BGRA row range".into(),
            ));
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // The renderer supplies top-down pixels with a four-byte stride per pixel.
        let dc = unsafe { GetDC(hwnd) };
        if dc.is_null() {
            return Err(last_error("GetDC"));
        }
        let mut clip = windows_sys::Win32::Foundation::RECT::default();
        let region = unsafe { windows_sys::Win32::Graphics::Gdi::GetClipBox(dc, &mut clip) };
        if region == windows_sys::Win32::Graphics::Gdi::NULLREGION {
            unsafe { ReleaseDC(hwnd, dc) };
            return Ok(());
        }
        let source = unsafe {
            pixels
                .as_ptr()
                .add(rows.start as usize * width as usize * 4)
        };
        let lines = unsafe {
            SetDIBitsToDevice(
                dc,
                0,
                rows.start as i32,
                width,
                rows.end - rows.start,
                0,
                rows.start as i32,
                0,
                rows.end - rows.start,
                source.cast(),
                &info,
                DIB_RGB_COLORS,
            )
        };
        let result = if lines == 0
            && unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsIconic(hwnd) } == 0
        {
            Err(last_error("SetDIBitsToDevice"))
        } else {
            Ok(())
        };
        unsafe { ReleaseDC(hwnd, dc) };
        result
    }

    fn hwnd(&self) -> Result<HWND, WindowBackdropError> {
        let handle = self
            .window
            .window_handle()
            .map_err(|error| WindowBackdropError::WindowHandle(error.to_string()))?;
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return Err(WindowBackdropError::WindowHandle(
                "not a Win32 window".into(),
            ));
        };
        let hwnd = handle.hwnd.get() as HWND;
        if unsafe { IsWindow(hwnd) } == 0 {
            return Err(WindowBackdropError::WindowHandle(
                "native window no longer exists".into(),
            ));
        }
        Ok(hwnd)
    }
}

fn receipt(kind: Option<WindowBackdropKind>, alpha: WindowSurfaceAlpha) -> WindowBackdropReceipt {
    WindowBackdropReceipt {
        configured: kind.is_some(),
        kind,
        presentation: match alpha {
            WindowSurfaceAlpha::Opaque => WindowBackdropPresentation::OpaqueSurface,
            WindowSurfaceAlpha::AlphaComposited => WindowBackdropPresentation::Unverified,
        },
    }
}

fn hresult(operation: &'static str, status: i32) -> Result<(), WindowBackdropError> {
    if status < 0 {
        Err(WindowBackdropError::NativeCall {
            operation,
            code: Some(i64::from(status)),
        })
    } else {
        Ok(())
    }
}

fn last_error(operation: &'static str) -> WindowBackdropError {
    WindowBackdropError::NativeCall {
        operation,
        code: Some(i64::from(unsafe { GetLastError() })),
    }
}

fn set_dark(hwnd: HWND, dark: bool) -> Result<(), WindowBackdropError> {
    let value: i32 = if dark { 1 } else { 0 };
    hresult("DwmSetWindowAttribute(dark)", unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&value as *const i32).cast::<c_void>(),
            size_of::<i32>() as u32,
        )
    })
}

fn set_system_backdrop(hwnd: HWND, value: i32) -> Result<(), WindowBackdropError> {
    hresult("DwmSetWindowAttribute(backdrop)", unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE as u32,
            (&value as *const i32).cast::<c_void>(),
            size_of::<i32>() as u32,
        )
    })
}

fn extend_frame(hwnd: HWND, full: bool, custom_chrome: bool) -> Result<(), WindowBackdropError> {
    let margins = if full {
        MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        }
    } else {
        MARGINS {
            cxLeftWidth: 0,
            cxRightWidth: 0,
            // Only a custom title bar needs the one-pixel shadow inset.
            cyTopHeight: i32::from(custom_chrome),
            cyBottomHeight: 0,
        }
    };
    hresult("DwmExtendFrameIntoClientArea", unsafe {
        DwmExtendFrameIntoClientArea(hwnd, &margins)
    })?;
    let flags = SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED;
    if unsafe { SetWindowPos(hwnd, null_mut(), 0, 0, 0, 0, flags) } == 0 {
        return Err(last_error("SetWindowPos"));
    }
    Ok(())
}

fn clear_material(hwnd: HWND, kind: WindowBackdropKind, custom_chrome: bool) -> Result<(), WindowBackdropError> {
    match kind {
        WindowBackdropKind::ClientAcrylic => accent(hwnd, false, false),
        _ => set_system_backdrop(hwnd, DWMSBT_NONE),
    }?;
    extend_frame(hwnd, false, custom_chrome)
}

#[repr(C)]
struct AccentPolicy {
    state: i32,
    flags: i32,
    gradient_color: i32,
    animation_id: i32,
}
#[repr(C)]
struct CompositionAttribute {
    attribute: i32,
    data: *mut c_void,
    size: u32,
}

fn accent(hwnd: HWND, enabled: bool, dark: bool) -> Result<(), WindowBackdropError> {
    let name: Vec<u16> = "user32.dll\0".encode_utf16().collect();
    let module = unsafe { GetModuleHandleW(name.as_ptr()) };
    if module.is_null() {
        return Err(last_error("GetModuleHandleW(user32)"));
    }
    let Some(symbol) =
        (unsafe { GetProcAddress(module, b"SetWindowCompositionAttribute\0".as_ptr()) })
    else {
        return Err(WindowBackdropError::NativeCall {
            operation: "SetWindowCompositionAttribute unavailable",
            code: None,
        });
    };
    type SetAttribute = unsafe extern "system" fn(HWND, *mut CompositionAttribute) -> i32;
    let set_attribute: SetAttribute = unsafe { transmute(symbol) };
    let mut policy = AccentPolicy {
        state: if enabled { 4 } else { 0 },
        flags: 2,
        gradient_color: if enabled {
            if dark { 0x3316_1419 } else { 0x33f2_f0f6 }
        } else {
            0
        },
        animation_id: 0,
    };
    let mut data = CompositionAttribute {
        attribute: 19,
        data: (&mut policy as *mut AccentPolicy).cast::<c_void>(),
        size: size_of::<AccentPolicy>() as u32,
    };
    if unsafe { set_attribute(hwnd, &mut data) } == 0 {
        return Err(WindowBackdropError::NativeCall {
            operation: "SetWindowCompositionAttribute",
            code: None,
        });
    }
    Ok(())
}

#[repr(C)]
struct OsVersionInfo {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform: u32,
    service_pack: [u16; 128],
}

fn windows_version() -> Result<OsVersionInfo, WindowBackdropError> {
    let name: Vec<u16> = "ntdll.dll\0".encode_utf16().collect();
    let module = unsafe { GetModuleHandleW(name.as_ptr()) };
    if module.is_null() {
        return Err(last_error("GetModuleHandleW(ntdll)"));
    }
    let Some(symbol) = (unsafe { GetProcAddress(module, b"RtlGetVersion\0".as_ptr()) }) else {
        return Err(last_error("GetProcAddress(RtlGetVersion)"));
    };
    type RtlGetVersion = unsafe extern "system" fn(*mut OsVersionInfo) -> i32;
    let get_version: RtlGetVersion = unsafe { transmute(symbol) };
    let mut version = OsVersionInfo {
        size: size_of::<OsVersionInfo>() as u32,
        major: 0,
        minor: 0,
        build: 0,
        platform: 0,
        service_pack: [0; 128],
    };
    let status = unsafe { get_version(&mut version) };
    if status < 0 {
        return Err(WindowBackdropError::NativeCall {
            operation: "RtlGetVersion",
            code: Some(i64::from(status)),
        });
    }
    Ok(version)
}
