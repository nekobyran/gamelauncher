//! Window operations for a separately rendered custom titlebar.
//! Uses winit (<https://github.com/rust-windowing/winit>, Apache-2.0) and an
//! optional Win32 non-client adapter. The local FlutterDesign reference is
//! copyright (c) 2026 nekobyran, all rights reserved; its public repository
//! separately lists Apache-2.0 for published source.
//!
//! Create, install, operate and remove the native adapter on the window's
//! event thread. Close is returned to the owning host so it can run its normal
//! close lifecycle instead of dropping the window behind the event loop.

use std::sync::Arc;
use winit::{
    dpi::LogicalPosition,
    window::{ResizeDirection, Window},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChromeCaptionButton {
    Minimize,
    Maximize,
    Close,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChromeVisualState {
    pub hovered: Option<ChromeCaptionButton>,
    pub pressed: Option<ChromeCaptionButton>,
    pub maximized: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChromeResizeEdge {
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WindowChromeCommand {
    Minimize,
    Maximize,
    Restore,
    ToggleMaximize,
    BeginDrag,
    BeginResize(ChromeResizeEdge),
    ShowSystemMenu { x: f64, y: f64 },
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowChromeReply {
    /// The platform accepted the request; observe the window for final state.
    Requested,
    /// Route this through the owning AppContext's close_window operation.
    CloseViaHost,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowChromeError {
    Unsupported(&'static str),
    Platform(String),
    Native {
        operation: &'static str,
        code: Option<u32>,
    },
}

impl std::fmt::Display for WindowChromeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported(reason) => write!(f, "window chrome unavailable: {reason}"),
            Self::Platform(error) => write!(f, "window chrome: {error}"),
            Self::Native { operation, code } => write!(f, "{operation} failed ({code:?})"),
        }
    }
}
impl std::error::Error for WindowChromeError {}

#[cfg(all(target_os = "windows", feature = "window-chrome"))]
mod windows;

pub struct WindowChrome {
    window: Arc<Window>,
    #[cfg(all(target_os = "windows", feature = "window-chrome"))]
    native: Option<windows::NativeChrome>,
}

impl WindowChrome {
    pub fn new(window: Arc<Window>) -> Self {
        Self {
            window,
            #[cfg(all(target_os = "windows", feature = "window-chrome"))]
            native: None,
        }
    }

    #[cfg(all(target_os = "windows", feature = "window-chrome"))]
    pub(crate) fn set_caption_client_left(&self, width: f64) {
        if let Some(native) = &self.native {
            native.set_caption_client_left(width);
        }
    }

    pub fn is_maximized(&self) -> bool {
        self.window.is_maximized()
    }

    #[cfg(all(target_os = "windows", feature = "window-chrome"))]
    pub(crate) fn size_initial_client(
        &self,
        width: f64,
        height: f64,
    ) -> Result<(), WindowChromeError> {
        if let Some(native) = &self.native {
            native.size_initial_client(width, height)?;
        }
        Ok(())
    }

    /// These dimensions are logical pixels. The native host may override them.
    pub fn set_minimum_size(
        &self,
        width: f64,
        height: f64,
    ) -> Result<WindowChromeReply, WindowChromeError> {
        if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
            return Err(WindowChromeError::Platform(
                "minimum window size must be positive and finite".into(),
            ));
        }
        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
        {
            #[cfg(all(target_os = "windows", feature = "window-chrome"))]
            if let Some(native) = &self.native {
                native.set_minimum_size(width, height);
            }
            self.window
                .set_min_inner_size(Some(winit::dpi::LogicalSize::new(width, height)));
            Ok(WindowChromeReply::Requested)
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
        {
            Err(WindowChromeError::Unsupported(
                "minimum window size requires a desktop window",
            ))
        }
    }

    /// Call drag/resize immediately from the initiating left-button press.
    pub fn execute(
        &self,
        command: WindowChromeCommand,
    ) -> Result<WindowChromeReply, WindowChromeError> {
        if matches!(command, WindowChromeCommand::Close) {
            return Ok(WindowChromeReply::CloseViaHost);
        }
        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
        {
            match command {
                WindowChromeCommand::Minimize => self.window.set_minimized(true),
                WindowChromeCommand::Maximize => self.window.set_maximized(true),
                WindowChromeCommand::Restore => self.window.set_maximized(false),
                WindowChromeCommand::ToggleMaximize => {
                    self.window.set_maximized(!self.window.is_maximized())
                }
                WindowChromeCommand::BeginDrag => self
                    .window
                    .drag_window()
                    .map_err(|error| WindowChromeError::Platform(error.to_string()))?,
                WindowChromeCommand::BeginResize(edge) => self
                    .window
                    .drag_resize_window(resize_direction(edge))
                    .map_err(|error| WindowChromeError::Platform(error.to_string()))?,
                WindowChromeCommand::ShowSystemMenu { x, y } => {
                    if !cfg!(target_os = "windows") {
                        return Err(WindowChromeError::Unsupported(
                            "system window menu is Windows-only",
                        ));
                    }
                    self.window.show_window_menu(LogicalPosition::new(x, y));
                }
                WindowChromeCommand::Close => unreachable!("close is handled above"),
            }
            Ok(WindowChromeReply::Requested)
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
        {
            let _ = command;
            Err(WindowChromeError::Unsupported(
                "native window commands require a desktop window",
            ))
        }
    }

    /// Keeps standard Win32 window styles and installs native caption/resize
    /// hit testing. `visual_state` changes request a redraw on the window.
    pub fn install_native(&mut self) -> Result<(), WindowChromeError> {
        #[cfg(all(target_os = "windows", feature = "window-chrome"))]
        {
            if self
                .native
                .as_ref()
                .is_some_and(|native| !native.is_installed())
            {
                self.native.take();
            }
            if self.native.is_none() {
                self.native = Some(windows::NativeChrome::install(self.window.clone())?);
            }
            Ok(())
        }
        #[cfg(not(all(target_os = "windows", feature = "window-chrome")))]
        {
            Err(WindowChromeError::Unsupported(
                "enable window-chrome on Windows",
            ))
        }
    }

    pub fn native_visual_state(&self) -> Option<ChromeVisualState> {
        #[cfg(all(target_os = "windows", feature = "window-chrome"))]
        {
            self.native
                .as_ref()
                .filter(|native| native.is_installed())
                .map(windows::NativeChrome::visual_state)
        }
        #[cfg(not(all(target_os = "windows", feature = "window-chrome")))]
        {
            None
        }
    }

    /// Apply the app's effective theme and the normal/maximized corner policy.
    /// The native adapter must already be installed on the event thread.
    pub fn set_native_theme(&self, dark: bool) -> Result<(), WindowChromeError> {
        #[cfg(all(target_os = "windows", feature = "window-chrome"))]
        {
            self.native
                .as_ref()
                .filter(|native| native.is_installed())
                .ok_or(WindowChromeError::Unsupported(
                    "native Windows chrome was not installed",
                ))?
                .set_theme(dark)
        }
        #[cfg(not(all(target_os = "windows", feature = "window-chrome")))]
        {
            let _ = dark;
            Err(WindowChromeError::Unsupported(
                "enable window-chrome on Windows",
            ))
        }
    }

    #[cfg(all(
        target_os = "windows",
        feature = "window-chrome",
        feature = "window-backdrop"
    ))]
    pub(crate) fn take_backdrop_change(&self) -> Option<bool> {
        self.native.as_ref()?.take_backdrop_change()
    }

    pub fn take_native_error(&self) -> Option<WindowChromeError> {
        #[cfg(all(target_os = "windows", feature = "window-chrome"))]
        {
            self.native
                .as_ref()
                .and_then(windows::NativeChrome::take_error)
        }
        #[cfg(not(all(target_os = "windows", feature = "window-chrome")))]
        {
            None
        }
    }

    pub fn uninstall_native(&mut self) -> Result<(), WindowChromeError> {
        #[cfg(all(target_os = "windows", feature = "window-chrome"))]
        {
            if let Some(mut native) = self.native.take() {
                native.uninstall()?;
            }
            Ok(())
        }
        #[cfg(not(all(target_os = "windows", feature = "window-chrome")))]
        {
            Err(WindowChromeError::Unsupported(
                "native Windows chrome was not installed",
            ))
        }
    }
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
fn resize_direction(edge: ChromeResizeEdge) -> ResizeDirection {
    match edge {
        ChromeResizeEdge::Left => ResizeDirection::West,
        ChromeResizeEdge::Right => ResizeDirection::East,
        ChromeResizeEdge::Top => ResizeDirection::North,
        ChromeResizeEdge::Bottom => ResizeDirection::South,
        ChromeResizeEdge::TopLeft => ResizeDirection::NorthWest,
        ChromeResizeEdge::TopRight => ResizeDirection::NorthEast,
        ChromeResizeEdge::BottomLeft => ResizeDirection::SouthWest,
        ChromeResizeEdge::BottomRight => ResizeDirection::SouthEast,
    }
}
