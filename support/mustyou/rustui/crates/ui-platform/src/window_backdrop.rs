//! Explicit per-window Windows backdrop adapter.
//!
//! DWM attributes follow Microsoft's Windows App SDK / DWM contracts:
//! <https://github.com/microsoft/WindowsAppSDK> (MIT). The optional legacy
//! client Acrylic policy follows the requested local FlutterDesign reference;
//! that checkout is copyright (c) 2026 nekobyran, all rights reserved.
//!
//! A successful native request does not prove that a renderer preserves alpha
//! or that the compositor actually displays the material. Softbuffer's current
//! presentation discards alpha, so it must be reported as `OpaqueSurface`.

#[cfg(not(target_os = "windows"))]
use std::sync::Arc;
#[cfg(not(target_os = "windows"))]
use winit::window::Window;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowBackdropKind {
    /// Matches the source's Windows client Acrylic accent (undocumented API).
    ClientAcrylic,
    /// Documented DWMWA_SYSTEMBACKDROP_TYPE for a main window (Mica).
    SystemMain,
    /// Documented DWM transient-window material (Acrylic).
    SystemTransient,
    /// Documented DWM tabbed-window material.
    SystemTabbed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowSurfaceAlpha {
    Opaque,
    /// The rendering pipeline preserves alpha, but visual composition still
    /// needs separate verification by the application.
    AlphaComposited,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowBackdropPresentation {
    /// Host submits premultiplied BGRA to the full glass client area.
    AlphaComposited,
    OpaqueSurface,
    Unverified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowBackdropRequest {
    pub enabled: bool,
    pub dark: bool,
    pub kind: WindowBackdropKind,
    pub surface_alpha: WindowSurfaceAlpha,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowBackdropReceipt {
    pub configured: bool,
    pub kind: Option<WindowBackdropKind>,
    pub presentation: WindowBackdropPresentation,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowBackdropUnavailable {
    NonWindows,
    FeatureDisabled,
    OsVersion { build: u32 },
    CompositionDisabled,
    TransparencyDisabled,
    RemoteSession,
    HighContrast,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowBackdropError {
    Unavailable(WindowBackdropUnavailable),
    WindowHandle(String),
    NativeCall {
        operation: &'static str,
        code: Option<i64>,
    },
}

impl std::fmt::Display for WindowBackdropError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(reason) => write!(f, "window backdrop unavailable: {reason:?}"),
            Self::WindowHandle(error) => write!(f, "window handle unavailable: {error}"),
            Self::NativeCall { operation, code } => write!(f, "{operation} failed ({code:?})"),
        }
    }
}
impl std::error::Error for WindowBackdropError {}

#[cfg(all(target_os = "windows", feature = "window-backdrop"))]
mod windows;
#[cfg(all(target_os = "windows", feature = "window-backdrop"))]
pub use windows::WindowBackdrop;

#[cfg(not(all(target_os = "windows", feature = "window-backdrop")))]
pub struct WindowBackdrop {
    _window: Arc<Window>,
}

#[cfg(not(all(target_os = "windows", feature = "window-backdrop")))]
impl WindowBackdrop {
    pub fn new(window: Arc<Window>) -> Self {
        Self { _window: window }
    }

    pub fn configured_kind(&self) -> Option<WindowBackdropKind> {
        None
    }

    pub fn probe(&self) -> Result<(), WindowBackdropError> {
        let reason = if cfg!(target_os = "windows") {
            WindowBackdropUnavailable::FeatureDisabled
        } else {
            WindowBackdropUnavailable::NonWindows
        };
        Err(WindowBackdropError::Unavailable(reason))
    }

    pub fn apply(
        &mut self,
        _request: WindowBackdropRequest,
    ) -> Result<WindowBackdropReceipt, WindowBackdropError> {
        Err(WindowBackdropError::Unavailable(
            if cfg!(target_os = "windows") {
                WindowBackdropUnavailable::FeatureDisabled
            } else {
                WindowBackdropUnavailable::NonWindows
            },
        ))
    }
}
