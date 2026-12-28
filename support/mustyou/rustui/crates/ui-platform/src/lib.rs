//! Platform-neutral window, input and frame contracts.
//!
//! The host uses winit (Apache-2.0) and softbuffer (MIT OR Apache-2.0):
//! <https://github.com/rust-windowing/winit> and
//! <https://github.com/rust-windowing/softbuffer>.

use std::fmt;
use std::time::Duration;

use ui_render::Scene;

#[cfg(target_os = "android")]
mod android_accessibility;
#[cfg(target_os = "android")]
mod android_ime;
mod clipboard;
mod host;
pub mod screen_color;
mod semantics;
pub mod webview;
#[cfg(all(target_os = "windows", feature = "native"))]
mod wheel_position;
#[cfg(feature = "window-backdrop")]
pub mod window_backdrop;
#[cfg(feature = "native")]
pub mod window_chrome;
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub use clipboard::read_clipboard_text;
pub use clipboard::{ClipboardWriteError, ClipboardWriteId};
pub use semantics::{
    SemanticAction, SemanticBounds, SemanticNode, SemanticRange, SemanticRole, Semantics,
};

/// A window identifier owned by this host. The first window is always `PRIMARY_WINDOW`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct WindowId(pub u64);

pub const PRIMARY_WINDOW: WindowId = WindowId(1);

/// System-bar and display-cutout overlap with the Android drawing surface,
/// expressed in logical pixels. IME visibility is reported separately.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AndroidSystemInsets {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl AndroidSystemInsets {
    /// The usable surface rectangle. `ime_visible_bottom`, when known, is a
    /// surface-relative coordinate, not another inset to subtract.
    pub fn content_rect(
        self,
        width: f64,
        height: f64,
        ime_visible_bottom: Option<f64>,
    ) -> ui_render::Rect {
        let width = width.max(0.0);
        let height = height.max(0.0);
        let left = self.left.clamp(0.0, width);
        let top = self.top.clamp(0.0, height);
        let right = (width - self.right).clamp(left, width);
        let mut bottom = (height - self.bottom).clamp(top, height);
        if let Some(ime_bottom) = ime_visible_bottom {
            bottom = bottom.min(ime_bottom.clamp(top, height));
        }
        ui_render::Rect::new(left, top, right, bottom)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RendererKind {
    #[default]
    Cpu,
    /// Resolve from this build's compiled backends and the application's policy.
    Auto,
    Gpu,
    /// Opt-in native Skia rasterization on the same desktop scene and host.
    #[cfg(all(feature = "native-skia", not(target_arch = "wasm32")))]
    Skia,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RendererAutoPolicy {
    #[default]
    LowMemory,
    Continuous,
}

impl RendererAutoPolicy {
    pub fn name(self) -> &'static str {
        match self {
            Self::LowMemory => "low-memory",
            Self::Continuous => "continuous",
        }
    }
}

impl RendererKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Auto => "auto",
            Self::Gpu => "gpu",
            #[cfg(all(feature = "native-skia", not(target_arch = "wasm32")))]
            Self::Skia => "skia",
        }
    }
}

/// Resolved renderer and the reason an automatic choice used CPU.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RendererSelection {
    pub requested: RendererKind,
    pub policy: RendererAutoPolicy,
    pub selected: RendererKind,
    pub fallback_reason: Option<String>,
}

/// The initial window size is in logical device-independent pixels.
#[derive(Clone, Debug)]
pub struct RunOptions {
    pub title: String,
    pub width: f64,
    pub height: f64,
    pub renderer: RendererKind,
    /// Used only by `RendererKind::Auto`. Default and low-memory choices stay
    /// on CPU without enumerating graphics devices.
    pub renderer_auto_policy: RendererAutoPolicy,
    /// GPU interface preference for this window. Kept separate from the
    /// CPU/GPU renderer choice so an explicit interface never selects a
    /// renderer on its own.
    #[cfg(feature = "gpu")]
    pub gpu_backend: ui_render::GpuBackend,
    /// Whether the window initially requests activation on supported hosts.
    pub active: bool,
    /// Optional minimum inner size in logical pixels.
    pub minimum_size: Option<(f64, f64)>,
    /// Opt in to the custom Win32 non-client titlebar on this window.
    #[cfg(all(target_os = "windows", feature = "window-chrome"))]
    pub window_chrome: bool,
    /// Space for page controls in a caption overlaid on the client area.
    #[cfg(all(target_os = "windows", feature = "window-chrome"))]
    pub caption_client_left: f64,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            title: "Must You".into(),
            width: 960.0,
            height: 640.0,
            renderer: RendererKind::Cpu,
            renderer_auto_policy: RendererAutoPolicy::LowMemory,
            #[cfg(feature = "gpu")]
            gpu_backend: ui_render::GpuBackend::Auto,
            active: true,
            minimum_size: None,
            #[cfg(all(target_os = "windows", feature = "window-chrome"))]
            window_chrome: false,
            #[cfg(all(target_os = "windows", feature = "window-chrome"))]
            caption_client_left: 0.0,
        }
    }
}

impl RunOptions {
    pub fn new(title: impl Into<String>, width: f64, height: f64) -> Self {
        Self {
            title: title.into(),
            width,
            height,
            ..Self::default()
        }
    }

    pub fn with_minimum_size(mut self, width: f64, height: f64) -> Self {
        self.minimum_size = Some((width, height));
        self
    }

    pub fn with_active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn with_renderer_auto_policy(mut self, policy: RendererAutoPolicy) -> Self {
        self.renderer_auto_policy = policy;
        self
    }

    /// Restrict GPU initialization to one wgpu interface. This does not
    /// change the renderer kind and is ignored by CPU-only windows.
    #[cfg(feature = "gpu")]
    pub fn with_gpu_backend(mut self, backend: ui_render::GpuBackend) -> Self {
        self.gpu_backend = backend;
        self
    }

    /// Keep the native window styles but replace the Windows caption visuals.
    #[cfg(all(target_os = "windows", feature = "window-chrome"))]
    pub fn with_window_chrome(mut self) -> Self {
        self.window_chrome = true;
        self
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ButtonState {
    Pressed,
    Released,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
    Other(u16),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TouchPhase {
    Started,
    Moved,
    Ended,
    Cancelled,
}

/// Pixel deltas use logical pixels; line deltas preserve their native unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScrollUnit {
    Lines,
    LogicalPixels,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub super_key: bool,
}

/// Named key names follow the W3C UI Events key names, e.g. `Enter`, `Tab`, `ArrowLeft`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Key {
    Character(String),
    Named(String),
    Dead(Option<char>),
    Unidentified,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ImeEvent {
    Enabled,
    /// Selection is a UTF-8 byte range in `text`, as provided by the OS.
    Preedit {
        text: String,
        selection: Option<(usize, usize)>,
    },
    Commit(String),
    Disabled,
    /// Android selection within committed text, in UTF-8 byte offsets.
    #[cfg(target_os = "android")]
    SetSelection {
        anchor: usize,
        caret: usize,
    },
    /// Android edit. The range refers to the prior committed text; the
    /// selection refers to the committed text after the replacement.
    #[cfg(target_os = "android")]
    Replace {
        start: usize,
        end: usize,
        text: String,
        anchor: usize,
        caret: usize,
    },
}

/// The focused Android editor's committed text and UTF-8 byte selection.
#[cfg(target_os = "android")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImeTextState {
    pub obscured: bool,
    /// Stable focused-editor identity; a change clears the previous composition.
    pub field: u64,
    pub text: String,
    pub anchor: usize,
    pub caret: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppEvent {
    Opened {
        width: u32,
        height: u32,
        scale_factor: f64,
    },
    /// The first nonzero frame was actually presented to this desktop window.
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    FirstFramePresented,
    Resized {
        width: u32,
        height: u32,
    },
    ScaleFactorChanged {
        scale_factor: f64,
    },
    SystemThemeChanged {
        dark: bool,
    },
    CursorMoved {
        x: f64,
        y: f64,
    },
    CursorLeft,
    MouseInput {
        button: MouseButton,
        state: ButtonState,
    },
    MouseWheel {
        delta_x: f64,
        delta_y: f64,
        unit: ScrollUnit,
        phase: TouchPhase,
    },
    Touch {
        id: u64,
        phase: TouchPhase,
        x: f64,
        y: f64,
        force: Option<f64>,
    },
    KeyboardInput {
        key: Key,
        physical_key: String,
        /// Whether winit generated the event for focus synchronization or the IME bridge synthesized it.
        is_synthetic: bool,
        state: ButtonState,
        repeat: bool,
        text: Option<String>,
        modifiers: Modifiers,
    },
    ModifiersChanged(Modifiers),
    Ime(ImeEvent),
    /// Visible viewport bottom in logical pixels from the same origin as touch.
    /// Older Android versions may not be able to identify IME visibility.
    #[cfg(target_os = "android")]
    AndroidImeInsets {
        visible: Option<bool>,
        visible_bottom: f64,
    },
    /// Visible system bars and display cutouts, relative to the drawing surface.
    #[cfg(target_os = "android")]
    AndroidSystemInsets(AndroidSystemInsets),
    Focused(bool),
    CloseRequested,
    Destroyed,
    Suspended,
    Resumed,
    /// A platform operation failed after the event loop started.
    PlatformError(String),
    /// Result of an applied runtime renderer switch. The previous renderer is
    /// kept when creating the candidate fails.
    RendererChanged(Result<RendererSelection, String>),
    ClipboardWriteFinished {
        request: ClipboardWriteId,
        result: Result<(), ClipboardWriteError>,
    },
    WebView(webview::WebViewEvent),
    AccessibilityAction {
        node: u64,
        action: SemanticAction,
    },
    #[cfg(all(target_os = "windows", feature = "window-chrome"))]
    WindowChromeState(window_chrome::ChromeVisualState),
    /// The system changed the conditions for native materials. Recheck support
    /// before drawing. A compositor reset also invalidates the previous brush.
    #[cfg(all(target_os = "windows", feature = "window-backdrop"))]
    WindowBackdropEnvironmentChanged {
        reset: bool,
    },
    /// Result of a per-window backdrop request. A configured native material
    /// can still be hidden by an opaque rendering surface.
    #[cfg(all(target_os = "windows", feature = "window-backdrop"))]
    WindowBackdropChanged(
        Result<window_backdrop::WindowBackdropReceipt, window_backdrop::WindowBackdropError>,
    ),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FrameRequest {
    #[default]
    Wait,
    Redraw,
    /// Schedule relative to the beginning of this frame, including the time
    /// spent building and presenting it. Missed deadlines do not accumulate.
    After(Duration),
}

pub struct Frame {
    pub scene: Scene,
    pub next_frame: FrameRequest,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CloseDecision {
    #[default]
    Allow,
    /// The app may later approve by calling `AppContext::close_window`.
    Defer,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FrameErrorPolicy {
    #[default]
    Exit,
    /// The application owns recovery and any required window cleanup.
    Handled,
}

/// Application state belongs to the caller. All callbacks run on the host event thread.
pub trait App {
    fn event(&mut self, window: WindowId, event: AppEvent, ctx: &mut AppContext);
    /// Release temporary layout and painting storage after the last scheduled
    /// frame, or when a window is hidden. State must survive repeated callbacks.
    fn release_idle_resources(&mut self, _window: WindowId) {}
    /// Called after `CloseRequested`; existing apps allow closing by default.
    fn close_requested(&mut self, _window: WindowId, _ctx: &mut AppContext) -> CloseDecision {
        CloseDecision::Allow
    }
    /// Called after a rendering error has been delivered as `PlatformError`.
    fn frame_error(&mut self, _window: WindowId, _ctx: &mut AppContext) -> FrameErrorPolicy {
        FrameErrorPolicy::Exit
    }
    /// `width` and `height` are physical pixels; scene coordinates are logical pixels.
    fn frame(
        &mut self,
        window: WindowId,
        width: u32,
        height: u32,
        scale_factor: f64,
        ctx: &mut AppContext,
    ) -> Frame;
    /// Called after frames and on accessibility activation. Bounds are clipped logical pixels.
    fn semantics(&mut self, _window: WindowId) -> Option<Semantics> {
        None
    }
}

pub(crate) enum Command {
    Redraw(WindowId),
    SwitchRenderer(WindowId, RendererKind, RendererAutoPolicy),
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    SetFullscreen(WindowId, bool),
    CreateWindow(WindowId, RunOptions),
    CloseWindow(WindowId),
    Exit,
    WriteClipboardText(WindowId, ClipboardWriteId, String),
    ImeAllowed(WindowId, bool),
    ImeCursorArea(WindowId, f64, f64, f64, f64),
    #[cfg(target_os = "android")]
    ImeTextState(WindowId, Option<ImeTextState>),
    #[cfg(target_os = "android")]
    ImeShow(WindowId),
    #[cfg(target_os = "android")]
    AndroidSystemBarIcons(WindowId, bool, bool),
    #[cfg(all(target_os = "windows", feature = "window-chrome"))]
    WindowChrome(WindowId, window_chrome::WindowChromeCommand),
    #[cfg(all(target_os = "windows", feature = "window-chrome"))]
    WindowChromeTheme(WindowId, bool),
    #[cfg(all(target_os = "windows", feature = "window-backdrop"))]
    WindowBackdrop(WindowId, bool, bool, window_backdrop::WindowBackdropKind),
    WebView(webview::Command),
}

/// One programmatic scroll requested by the application during a callback.
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollRequest {
    pub window: WindowId,
    pub scroll_key: String,
    pub target: ScrollTarget,
}

/// Destination of a programmatic scroll inside a mounted scroll container.
#[derive(Clone, Debug, PartialEq)]
pub enum ScrollTarget {
    /// Absolute logical offset from the top of the scroll content.
    Offset(f32),
    /// Bring a descendant key to the top edge with this much logical padding.
    Reveal { key: String, padding: f32 },
}

/// Send a redraw request from a worker without owning the window. The event
/// loop coalesces redraws and ignores windows that have already closed.
#[cfg(feature = "external-redraw")]
#[derive(Clone)]
pub struct RedrawHandle(pub(crate) winit::event_loop::EventLoopProxy<host::Wake>);

#[cfg(feature = "external-redraw")]
impl RedrawHandle {
    pub fn request_redraw(&self, window: WindowId) -> Result<(), PlatformError> {
        self.0
            .send_event(host::Wake::Redraw(window))
            .map_err(|_| PlatformError("The application event loop has closed".into()))
    }
}

/// Commands are applied after the current callback returns.
pub struct AppContext {
    #[cfg(feature = "external-redraw")]
    pub(crate) redraw_handle: Option<RedrawHandle>,
    pub(crate) commands: Vec<Command>,
    scroll_requests: Vec<ScrollRequest>,
    pub(crate) next_window: u64,
    pub(crate) next_webview: u64,
    next_clipboard_write: u64,
    animation_interval: Duration,
    wheel_position: Option<(f32, f32)>,
    #[cfg(gpu_surface)]
    pub(crate) gpu_diagnostics: std::collections::HashMap<WindowId, ui_render::GpuDiagnostics>,
    renderer_selections: std::collections::HashMap<WindowId, RendererSelection>,
}

impl Default for AppContext {
    fn default() -> Self {
        Self {
            commands: Vec::new(),
            scroll_requests: Vec::new(),
            next_window: 2,
            next_webview: 1,
            #[cfg(feature = "external-redraw")]
            redraw_handle: None,
            next_clipboard_write: 1,
            animation_interval: Duration::from_secs_f64(1.0 / 60.0),
            wheel_position: None,
            #[cfg(gpu_surface)]
            gpu_diagnostics: std::collections::HashMap::new(),
            renderer_selections: std::collections::HashMap::new(),
        }
    }
}

impl AppContext {
    /// Available on a running host, not on a detached default context.
    #[cfg(feature = "external-redraw")]
    pub fn redraw_handle(&self) -> Option<RedrawHandle> {
        self.redraw_handle.clone()
    }

    /// Scroll a mounted scroll container to an absolute logical offset.
    pub fn scroll_to(&mut self, window: WindowId, scroll_key: impl Into<String>, offset: f32) {
        self.scroll_requests.push(ScrollRequest {
            window,
            scroll_key: scroll_key.into(),
            target: ScrollTarget::Offset(offset),
        });
    }

    /// Scroll a mounted scroll container to the top.
    pub fn scroll_to_top(&mut self, window: WindowId, scroll_key: impl Into<String>) {
        self.scroll_to(window, scroll_key, 0.0);
    }

    /// Scroll a mounted scroll container so a descendant key is visible at its
    /// top edge, leaving `padding` logical pixels above it.
    pub fn reveal_in_scroll(
        &mut self,
        window: WindowId,
        scroll_key: impl Into<String>,
        key: impl Into<String>,
        padding: f32,
    ) {
        self.scroll_requests.push(ScrollRequest {
            window,
            scroll_key: scroll_key.into(),
            target: ScrollTarget::Reveal {
                key: key.into(),
                padding,
            },
        });
    }

    /// Scroll requests issued during the current callback. The window runtime
    /// drains these before the next frame is presented.
    pub fn take_scroll_requests(&mut self) -> Vec<ScrollRequest> {
        std::mem::take(&mut self.scroll_requests)
    }

    /// Position in logical client coordinates during a wheel callback.
    /// When the platform provides only a delta, use the last cursor event.
    pub fn wheel_position(&self) -> Option<(f32, f32)> {
        self.wheel_position
    }

    /// Nominal display interval for the window currently being drawn.
    /// Within App::frame, use this for motion, not for media or other timers.
    pub fn animation_interval(&self) -> Duration {
        self.animation_interval
    }

    /// Renderer requested for a window and the backend that was actually created.
    pub fn renderer_selection(&self, window: WindowId) -> Option<&RendererSelection> {
        self.renderer_selections.get(&window)
    }

    /// Replace a desktop window's renderer between frames. Application state,
    /// input focus and the native window stay alive. The result arrives as
    /// `AppEvent::RendererChanged`; a failed candidate leaves the old renderer
    /// and recorded selection in place.
    pub fn switch_renderer(
        &mut self,
        window: WindowId,
        request: RendererKind,
        policy: RendererAutoPolicy,
    ) {
        self.commands
            .push(Command::SwitchRenderer(window, request, policy));
    }

    /// Switch a desktop window between its normal frame and borderless full screen.
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    pub fn set_fullscreen(&mut self, window: WindowId, enabled: bool) {
        self.commands.push(Command::SetFullscreen(window, enabled));
    }

    /// Request a system clipboard write in response to the user's action.
    /// The outcome arrives as `AppEvent::ClipboardWriteFinished`.
    pub fn write_clipboard_text(
        &mut self,
        window: WindowId,
        text: impl Into<String>,
    ) -> ClipboardWriteId {
        let id = ClipboardWriteId(self.next_clipboard_write);
        self.next_clipboard_write += 1;
        self.commands
            .push(Command::WriteClipboardText(window, id, text.into()));
        id
    }

    /// The last successfully presented GPU surface receipt for this window.
    /// Available by `FirstFramePresented`, and replaced on device recovery.
    #[cfg(gpu_surface)]
    pub fn gpu_diagnostics(&self, window: WindowId) -> Option<&ui_render::GpuDiagnostics> {
        self.gpu_diagnostics.get(&window)
    }

    pub fn request_redraw(&mut self, window: WindowId) {
        self.commands.push(Command::Redraw(window));
    }
    pub fn create_window(&mut self, options: RunOptions) -> WindowId {
        let id = WindowId(self.next_window);
        self.next_window += 1;
        self.commands.push(Command::CreateWindow(id, options));
        id
    }
    pub fn close_window(&mut self, window: WindowId) {
        // An explicit app command approves/bypasses the native close guard.
        self.commands.push(Command::CloseWindow(window));
    }
    pub fn exit(&mut self) {
        self.commands.push(Command::Exit);
    }
    pub fn set_ime_allowed(&mut self, window: WindowId, allowed: bool) {
        self.commands.push(Command::ImeAllowed(window, allowed));
    }

    /// Publish the focused editor state after handling an Android IME event.
    #[cfg(target_os = "android")]
    pub fn set_ime_text_state(&mut self, window: WindowId, state: Option<ImeTextState>) {
        self.commands.push(Command::ImeTextState(window, state));
    }
    /// Request the soft keyboard for an already focused Android editor.
    /// Publish its current state first with `set_ime_text_state`.
    #[cfg(target_os = "android")]
    pub fn show_ime(&mut self, window: WindowId) {
        self.commands.push(Command::ImeShow(window));
    }
    /// Select dark icons for light status and navigation bar backgrounds.
    /// Android before API 26 cannot request dark navigation bar icons.
    #[cfg(target_os = "android")]
    pub fn set_android_system_bar_icons(
        &mut self,
        window: WindowId,
        dark_status: bool,
        dark_navigation: bool,
    ) {
        self.commands.push(Command::AndroidSystemBarIcons(
            window,
            dark_status,
            dark_navigation,
        ));
    }
    /// The candidate area is specified in logical pixels.
    pub fn set_ime_cursor_area(
        &mut self,
        window: WindowId,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) {
        self.commands
            .push(Command::ImeCursorArea(window, x, y, width, height));
    }

    /// Commands operate on an opted-in window after the current callback.
    #[cfg(all(target_os = "windows", feature = "window-chrome"))]
    pub fn window_chrome_command(
        &mut self,
        window: WindowId,
        command: window_chrome::WindowChromeCommand,
    ) {
        self.commands.push(Command::WindowChrome(window, command));
    }

    #[cfg(all(target_os = "windows", feature = "window-chrome"))]
    pub fn set_window_chrome_theme(&mut self, window: WindowId, dark: bool) {
        self.commands.push(Command::WindowChromeTheme(window, dark));
    }

    /// Configure or remove a native material on one window. The asynchronous
    /// result is delivered through `AppEvent::WindowBackdropChanged`.
    #[cfg(all(target_os = "windows", feature = "window-backdrop"))]
    pub fn set_window_backdrop(
        &mut self,
        window: WindowId,
        enabled: bool,
        dark: bool,
        kind: window_backdrop::WindowBackdropKind,
    ) {
        self.commands
            .push(Command::WindowBackdrop(window, enabled, dark, kind));
    }
}

#[derive(Debug)]
pub struct PlatformError(pub String);
impl fmt::Display for PlatformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for PlatformError {}

/// Compile-time availability is distinct from successful runtime initialization.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Capability {
    Available,
    Unavailable(&'static str),
    Unsupported(&'static str),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlatformCapabilities {
    pub cpu_surface: Capability,
    pub gpu_renderer: Capability,
    pub webview: Capability,
    pub accessibility: Capability,
    pub multiple_windows: Capability,
    pub ime_composition: Capability,
    pub ime_cursor_area: Capability,
}

pub fn capabilities() -> PlatformCapabilities {
    PlatformCapabilities {
        cpu_surface: Capability::Available,
        gpu_renderer: if cfg!(feature = "gpu") {
            Capability::Available
        } else {
            Capability::Unavailable("enable the gpu feature")
        },
        webview: {
            #[cfg(all(target_os = "android", feature = "android-webview"))]
            {
                if webview::android_available() {
                    Capability::Available
                } else {
                    Capability::Unavailable("Android WebView provider is not ready or unavailable")
                }
            }
            #[cfg(not(all(target_os = "android", feature = "android-webview")))]
            {
                if cfg!(all(feature = "webview", target_os = "windows")) {
                    Capability::Available
                } else {
                    Capability::Unavailable(
                        "native WebView host is available only on Windows with the webview feature",
                    )
                }
            }
        },
        accessibility: {
            #[cfg(target_os = "android")]
            {
                if android_accessibility::available() {
                    Capability::Available
                } else {
                    Capability::Unavailable("Android accessibility provider is not ready")
                }
            }
            #[cfg(not(target_os = "android"))]
            {
                if cfg!(all(
                    feature = "accessibility",
                    any(
                        target_os = "windows",
                        target_os = "linux",
                        target_os = "macos"
                    )
                )) {
                    Capability::Available
                } else {
                    Capability::Unavailable(
                        "AccessKit host is available on desktop with the accessibility feature",
                    )
                }
            }
        },
        multiple_windows: if cfg!(target_os = "android") {
            Capability::Unsupported("NativeActivity has one native window")
        } else if cfg!(target_os = "ios") {
            Capability::Unavailable("iOS multiwindow support has not been implemented")
        } else {
            Capability::Available
        },
        ime_composition: {
            #[cfg(target_os = "android")]
            {
                if android_ime::available() {
                    Capability::Available
                } else {
                    Capability::Unavailable("Android InputConnection bridge is not ready")
                }
            }
            #[cfg(not(target_os = "android"))]
            {
                if cfg!(any(target_os = "ios", target_family = "wasm")) {
                    Capability::Unavailable("this target has no composition input bridge")
                } else {
                    Capability::Available
                }
            }
        },
        ime_cursor_area: if cfg!(any(
            target_os = "android",
            target_os = "ios",
            target_family = "wasm"
        )) {
            Capability::Unsupported("the winit backend does not implement the IME cursor area")
        } else {
            Capability::Available
        },
    }
}

#[cfg(not(target_os = "android"))]
pub fn run(app: impl App + 'static, options: RunOptions) -> Result<(), PlatformError> {
    host::run(app, options)
}

#[cfg(target_os = "android")]
pub fn run(_app: impl App + 'static, _options: RunOptions) -> Result<(), PlatformError> {
    Err(PlatformError(
        "Android requires an AndroidApp; use run_android from android_main".into(),
    ))
}

#[cfg(target_os = "android")]
pub use winit::platform::android::activity::AndroidApp;

/// Run inside the `android_main(AndroidApp)` entrypoint of a NativeActivity cdylib.
#[cfg(target_os = "android")]
pub fn run_android(
    app: impl App + 'static,
    android_app: AndroidApp,
    options: RunOptions,
) -> Result<(), PlatformError> {
    host::run_android(app, android_app, options)
}

#[cfg(test)]
mod android_system_insets_tests {
    use super::AndroidSystemInsets;
    use ui_render::Rect;

    #[test]
    fn content_rect_combines_system_overlap_and_ime_coordinate_once() {
        let insets = AndroidSystemInsets {
            left: 12.0,
            top: 24.0,
            right: 8.0,
            bottom: 20.0,
        };
        assert_eq!(
            insets.content_rect(600.0, 300.0, None),
            Rect::new(12.0, 24.0, 592.0, 280.0)
        );
        assert_eq!(
            insets.content_rect(600.0, 300.0, Some(240.0)),
            Rect::new(12.0, 24.0, 592.0, 240.0)
        );
        assert_eq!(
            insets.content_rect(600.0, 300.0, Some(290.0)),
            Rect::new(12.0, 24.0, 592.0, 280.0)
        );
        assert_eq!(
            AndroidSystemInsets::default().content_rect(600.0, 300.0, None),
            Rect::new(0.0, 0.0, 600.0, 300.0)
        );
    }
}
