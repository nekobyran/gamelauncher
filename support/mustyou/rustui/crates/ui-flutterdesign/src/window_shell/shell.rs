use ui_core::{Layout, View};
use ui_render::Color;

use super::{WINDOWS_TITLE_BAR_HEIGHT, WindowChrome};
use crate::backdrop::AppAcrylicMaterial;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellPlatform {
    Windows,
    Web,
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShellInsets {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShellViewport {
    pub padding: ShellInsets,
    pub view_padding: ShellInsets,
    pub view_insets: ShellInsets,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidWebViewport;
impl std::fmt::Display for InvalidWebViewport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("invalid visual viewport dimensions")
    }
}
impl std::error::Error for InvalidWebViewport {}

/// Supplied by a browser adapter observing window and visualViewport resize.
/// The shell never reads browser globals or creates event listeners itself.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WebViewportInsets {
    pub bottom: f64,
}

impl WebViewportInsets {
    pub fn update(
        &mut self,
        inner_height: f64,
        visual_height: f64,
        scale: f64,
    ) -> Result<bool, InvalidWebViewport> {
        if !inner_height.is_finite()
            || !visual_height.is_finite()
            || !scale.is_finite()
            || inner_height < 0.0
            || visual_height < 0.0
            || scale <= 0.0
        {
            return Err(InvalidWebViewport);
        }
        let bottom = (inner_height - visual_height * scale).max(0.0).round();
        let changed = self.bottom != bottom;
        self.bottom = bottom;
        Ok(changed)
    }

    pub fn apply(self, mut viewport: ShellViewport) -> ShellViewport {
        let combined = viewport.view_insets.bottom.max(self.bottom);
        let additional = combined - viewport.view_insets.bottom;
        viewport.view_insets.bottom = combined;
        viewport.padding.bottom = (viewport.padding.bottom - additional).max(0.0);
        viewport
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EscapeDisposition {
    CloseTransient,
    PopRoute,
    ConsumeEditable,
    RootHandler,
    Unhandled,
}

/// Shell state is stable across viewport and keyboard changes. Web focus is
/// enabled after the first completed layout, avoiding pre-layout focus traversal.
pub struct AppWindowsShell {
    pub platform: ShellPlatform,
    pub chrome: WindowChrome,
    pub web_viewport: WebViewportInsets,
    pub editable_text_consumes_escape: bool,
    first_layout_complete: bool,
}

impl AppWindowsShell {
    pub fn new(platform: ShellPlatform, title: impl Into<String>) -> Self {
        Self {
            platform,
            chrome: WindowChrome::new(title),
            web_viewport: WebViewportInsets::default(),
            editable_text_consumes_escape: true,
            first_layout_complete: platform != ShellPlatform::Web,
        }
    }

    pub fn complete_first_layout(&mut self) {
        self.first_layout_complete = true;
    }
    pub fn can_request_focus(&self) -> bool {
        self.first_layout_complete
    }

    /// The returned tree keeps the original child mounted; a host separately
    /// draws and exposes the Windows caption overlay at its absolute bounds.
    pub fn view(&self, mut child: View) -> View {
        child.layout.grow = 1.0;
        View::group("app-windows-shell", [child]).with_layout(Layout {
            grow: 1.0,
            ..Layout::default()
        })
    }

    pub fn viewport(&self, mut viewport: ShellViewport) -> ShellViewport {
        match self.platform {
            ShellPlatform::Windows => {
                viewport.padding.top = WINDOWS_TITLE_BAR_HEIGHT;
                viewport.view_padding.top = WINDOWS_TITLE_BAR_HEIGHT;
                viewport
            }
            ShellPlatform::Web => self.web_viewport.apply(viewport),
            ShellPlatform::Other => viewport,
        }
    }

    pub fn window_fill(&self, opaque: Color, material: AppAcrylicMaterial) -> Color {
        if self.platform == ShellPlatform::Windows {
            material.window_fill(opaque)
        } else {
            opaque
        }
    }

    /// One layer consumes one Escape. A route may veto its own pop, but still
    /// consumes this key; the shell never turns Escape into process exit.
    pub fn dispatch_escape(
        &self,
        close_top_transient: impl FnOnce() -> bool,
        can_pop_route: bool,
        editable_focused: bool,
        root_handler_available: bool,
    ) -> EscapeDisposition {
        if !self.can_request_focus() {
            return EscapeDisposition::Unhandled;
        }
        if close_top_transient() {
            return EscapeDisposition::CloseTransient;
        }
        if can_pop_route {
            return EscapeDisposition::PopRoute;
        }
        if self.editable_text_consumes_escape && editable_focused {
            return EscapeDisposition::ConsumeEditable;
        }
        if root_handler_available {
            EscapeDisposition::RootHandler
        } else {
            EscapeDisposition::Unhandled
        }
    }
}

/// Window defaults shared by the desktop gallery and its development tools.
pub struct ShowcaseWindowDefaults;
impl ShowcaseWindowDefaults {
    pub const INITIAL_SIZE: (f64, f64) = (1301.0, 855.0);
    pub const OTHER_MINIMUM_SIZE: (f64, f64) = (420.0, 480.0);
    pub const CAPTION_LEFT: f64 = 72.0;
}
