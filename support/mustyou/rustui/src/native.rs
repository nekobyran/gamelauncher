use std::collections::HashMap;
use std::time::{Duration, Instant};
use ui_core::{Command, Input, KeyInput, Phase, PointerDevice, Role, Size, Snapshot, View, Widget};
use ui_flutterdesign::appearance::ScreenColorError;
use ui_platform::screen_color::{ScreenColorError as PlatformColorError, ScreenColorPicker};
use ui_platform::{
    App, AppContext, AppEvent, ButtonState, Frame, FrameRequest, ImeEvent, Key, MouseButton,
    RunOptions, ScrollUnit, SemanticAction, SemanticBounds, SemanticNode, SemanticRange,
    SemanticRole, Semantics, TouchPhase, WindowId, webview,
};
use ui_render::Scene;

use crate::gallery::{Effect, Gallery, GalleryError};
mod content;
use content::Content;
pub use content::ViewApp;
mod window_app;
pub use window_app::{InputHook, WindowApp};

#[cfg(any(target_os = "android", test))]
mod android_safe_input;
#[cfg(all(target_os = "windows", feature = "native-chrome"))]
mod chrome;

/// Per-frame timing supplied to application-owned animation controllers.
///
/// `elapsed` is clamped like the runtime's own animations. Under reduced
/// motion, callers must finish their controllers immediately rather than
/// scheduling more frames; [`FrameTiming::motion_elapsed`] returns zero in that
/// case for controllers that also accept a zero step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameTiming {
    /// Clamped elapsed time since the previous frame.
    pub elapsed: Duration,
    /// Unclamped wall time since the previous frame.
    pub wall_elapsed: Duration,
    /// Nominal display interval for the window being drawn.
    pub interval: Duration,
    /// Whether reduced motion is active for this window's theme.
    pub reduce_motion: bool,
}

impl FrameTiming {
    /// Motion delta to pass to controllers; zero when reduced motion is active.
    pub fn motion_elapsed(self) -> Duration {
        if self.reduce_motion {
            Duration::ZERO
        } else {
            self.elapsed
        }
    }
}

/// Result of an external animation frame hook: an optional rebuilt root view
/// and the next frame request needed by application-owned controllers.
#[derive(Clone, Debug)]
pub struct FrameStep {
    pub view: Option<View>,
    pub next_frame: FrameRequest,
}

impl FrameStep {
    pub fn wait() -> Self {
        Self {
            view: None,
            next_frame: FrameRequest::Wait,
        }
    }

    pub fn new(view: Option<View>, next_frame: FrameRequest) -> Self {
        Self { view, next_frame }
    }

    pub fn after(view: Option<View>, delay: Duration) -> Self {
        Self {
            view,
            next_frame: FrameRequest::After(delay),
        }
    }

    pub fn redraw(view: Option<View>) -> Self {
        Self {
            view,
            next_frame: FrameRequest::Redraw,
        }
    }
}

impl Default for FrameStep {
    fn default() -> Self {
        Self::wait()
    }
}

/// Borrowed per-frame inputs for custom overlay painting.
///
/// The runtime lays out and paints the retained view first, then calls
/// [`WindowApp::paint_overlay`] or the [`ViewApp::with_frame_overlay`] hook
/// with this value. The hook may append or decorate drawing commands in
/// `scene` before the frame is returned to the host. Both `viewport` and
/// scene coordinates are logical pixels; `scale_factor` is the window's DPI
/// ratio. The hook runs for each presented frame, including frames scheduled
/// for application animation, and must keep its work bounded.
pub struct FrameOverlay<'a> {
    pub window: WindowId,
    pub scene: &'a mut Scene,
    pub snapshot: &'a Snapshot,
    pub viewport: Size,
    pub scale_factor: f64,
    pub timing: FrameTiming,
    pub ctx: &'a mut AppContext,
}

/// Combine the runtime's UiTree/scrollbar deadline with an external controller
/// request. The earliest requested deadline wins; an explicit immediate redraw
/// wins over a later deadline.
pub(super) fn merge_next_frame(internal: Option<Duration>, external: FrameRequest) -> FrameRequest {
    match external {
        FrameRequest::Wait => internal.map_or(FrameRequest::Wait, FrameRequest::After),
        FrameRequest::Redraw => FrameRequest::Redraw,
        FrameRequest::After(delay) => {
            FrameRequest::After(internal.map_or(delay, |internal| delay.min(internal)))
        }
    }
}

pub fn run(gallery: Gallery, options: RunOptions) -> Result<(), ui_platform::PlatformError> {
    run_content(gallery, options)
}

/// Keep one native tree and its input state while the editor applies new
/// source before painting. Normal application builds omit the editor hook.
#[cfg(feature = "editor")]
pub fn run_preview(
    gallery: Gallery,
    options: RunOptions,
    patch: impl FnMut(&mut Gallery, &mut AppContext) + 'static,
) -> Result<(), ui_platform::PlatformError> {
    let mut app = make_app(gallery);
    app.preview = Some(Box::new(patch));
    ui_platform::run(app, options)
}

fn run_content(
    content: impl Content,
    options: RunOptions,
) -> Result<(), ui_platform::PlatformError> {
    let app = make_app(content);
    #[cfg(all(target_os = "windows", feature = "native-chrome"))]
    let mut app = app;
    #[cfg(all(target_os = "windows", feature = "native-chrome"))]
    if options.window_chrome {
        app.chrome = Some(chrome::GalleryChrome::new(options.title.clone()));
    }
    ui_platform::run(app, options)
}

/// Adapt a Gallery to the native event loop, including input and semantics.
pub fn app(gallery: Gallery) -> impl App + 'static {
    make_app(gallery)
}

fn make_app<C: Content>(mut content: C) -> Native<C> {
    let picker = ScreenColorPicker::new();
    if let Some(gallery) = content.gallery() {
        gallery.set_screen_picker_available(picker.available());
        gallery.set_desktop_platform(!cfg!(any(target_os = "android", target_os = "ios")));
    }
    Native {
        content,
        #[cfg(feature = "editor")]
        preview: None,
        cursor: None,
        touch: None,
        touch_mode: false,
        snapshot: None,
        last_frame: Instant::now(),
        composing: false,
        help: None,
        help_bounds: None,
        toast_clipboard_writes: HashMap::new(),
        #[cfg(target_os = "android")]
        ime_field: None,
        #[cfg(target_os = "android")]
        ime_tap: None,
        #[cfg(target_os = "android")]
        ime_visible_bottom: None,
        #[cfg(target_os = "android")]
        system_insets: ui_platform::AndroidSystemInsets::default(),
        #[cfg(target_os = "android")]
        content_origin: (0.0, 0.0),
        #[cfg(target_os = "android")]
        mouse_down: false,
        #[cfg(target_os = "android")]
        mouse_cancelled: false,
        #[cfg(target_os = "android")]
        system_bar_icons_dark: None,
        #[cfg(target_os = "android")]
        safe_background: None,
        #[cfg(target_os = "android")]
        ime_reveal: false,
        picker,
        picker_pending: false,
        picker_ready: false,
        #[cfg(all(target_os = "windows", feature = "native-chrome"))]
        chrome: None,
    }
}

struct Native<C = Gallery> {
    content: C,
    #[cfg(feature = "editor")]
    preview: Option<Box<dyn FnMut(&mut C, &mut AppContext)>>,
    cursor: Option<(f32, f32)>,
    touch: Option<Touch>,
    touch_mode: bool,
    snapshot: Option<Snapshot>,
    last_frame: Instant,
    composing: bool,
    toast_clipboard_writes: HashMap<ui_platform::ClipboardWriteId, bool>,
    #[cfg(target_os = "android")]
    ime_field: Option<u64>,
    #[cfg(target_os = "android")]
    ime_tap: Option<(f32, f32)>,
    #[cfg(target_os = "android")]
    ime_visible_bottom: Option<f64>,
    #[cfg(target_os = "android")]
    system_insets: ui_platform::AndroidSystemInsets,
    #[cfg(target_os = "android")]
    content_origin: (f64, f64),
    #[cfg(target_os = "android")]
    mouse_down: bool,
    #[cfg(target_os = "android")]
    mouse_cancelled: bool,
    #[cfg(target_os = "android")]
    system_bar_icons_dark: Option<bool>,
    #[cfg(target_os = "android")]
    safe_background: Option<(ui_material3::ThemeConfig, ui_render::Color)>,
    #[cfg(target_os = "android")]
    ime_reveal: bool,
    help: Option<webview::WebViewId>,
    help_bounds: Option<webview::Bounds>,
    picker: ScreenColorPicker,
    picker_pending: bool,
    picker_ready: bool,
    #[cfg(all(target_os = "windows", feature = "native-chrome"))]
    chrome: Option<chrome::GalleryChrome>,
}

struct Touch {
    id: u64,
    start_x: f32,
    start_y: f32,
    previous_y: f32,
    scrolling: bool,
}

impl<C: Content> Native<C> {
    fn content_left(&self) -> f64 {
        #[cfg(target_os = "android")]
        {
            self.content_origin.0
        }
        #[cfg(not(target_os = "android"))]
        {
            0.0
        }
    }

    fn content_top(&self) -> f64 {
        #[cfg(target_os = "android")]
        {
            self.content_origin.1
        }
        #[cfg(not(target_os = "android"))]
        {
            #[cfg(all(target_os = "windows", feature = "native-chrome"))]
            if self.chrome.is_some() {
                return chrome::CONTENT_TOP;
            }
            0.0
        }
    }

    fn window_bounds(&self, mut bounds: webview::Bounds) -> webview::Bounds {
        bounds.x += self.content_left();
        bounds.y += self.content_top();
        bounds
    }

    fn apply(
        &mut self,
        result: Result<Effect, GalleryError>,
        window: WindowId,
        ctx: &mut AppContext,
    ) {
        match result {
            Ok(Effect::None) => {}
            Ok(Effect::OpenHelp) => self.open_help(window, ctx),
            Ok(Effect::StartScreenColor) => {
                self.picker_pending = true;
                self.picker_ready = false;
            }
            Err(error) => self.report(error.to_string()),
        }
        let Some(gallery) = self.content.gallery() else {
            return;
        };
        if gallery.route() != crate::gallery::Route::Capabilities {
            self.close_help(window, ctx);
        }
        while let Some(copy) = self
            .content
            .gallery()
            .and_then(Gallery::take_toast_copy_request)
        {
            let request = ctx.write_clipboard_text(window, copy.text);
            self.toast_clipboard_writes
                .insert(request, copy.notify_on_success);
        }
    }

    fn input(&mut self, event: Input, window: WindowId, ctx: &mut AppContext) {
        #[cfg(target_os = "android")]
        if let Input::PointerButton {
            x,
            y,
            phase: Phase::Up,
        } = &event
        {
            self.ime_tap = Some((*x, *y));
        }
        let result = self.content.input(event);
        self.apply(result, window, ctx);
        ctx.request_redraw(window);
    }

    fn report(&mut self, message: String) {
        eprintln!("{message}");
        if let Some(gallery) = self.content.gallery() {
            gallery.set_notice(message);
        }
    }

    fn poll_picker(&mut self, window: WindowId, ctx: &mut AppContext) {
        if self.picker_pending && self.picker_ready {
            self.picker_pending = false;
            self.picker_ready = false;
            if let Err(error) = self.picker.begin() {
                let Some(gallery) = self.content.gallery() else {
                    return;
                };
                let result = gallery.screen_color_result(Err(color_error(error)));
                self.apply(result, window, ctx);
            }
        }
        if let Some(result) = self.picker.poll() {
            let Some(gallery) = self.content.gallery() else {
                return;
            };
            let result = gallery.screen_color_result(result.map_err(color_error));
            self.apply(result, window, ctx);
        }
    }

    fn cancel_picker(&mut self, window: WindowId, ctx: &mut AppContext) {
        if self.picker_pending {
            self.picker_pending = false;
            self.picker_ready = false;
            let Some(gallery) = self.content.gallery() else {
                return;
            };
            let result = gallery.screen_color_result(Ok(None));
            self.apply(result, window, ctx);
        } else if self
            .content
            .gallery()
            .is_some_and(|g| g.is_picking_screen_color())
        {
            if let Err(error) = self.picker.cancel() {
                self.report(format!("screen color picker: {error}"));
            }
        }
    }

    fn open_help(&mut self, window: WindowId, ctx: &mut AppContext) {
        if self.help.is_some() {
            return;
        }
        let Some(tree) = &self.snapshot else { return };
        let Some(bounds) = help_region(tree).map(|bounds| self.window_bounds(bounds)) else {
            return;
        };
        let (scheme, surface, text) = if self.content.theme().dark {
            ("dark", "#1d1b20", "#e6e0e9")
        } else {
            ("light", "#fffbfe", "#1d1b20")
        };
        let html = format!(
            concat!(
                "<!doctype html><html lang='en'><meta charset='utf-8'><title>Must You Help</title>",
                "<style>:root{{color-scheme:{}}}body{{font:18px system-ui;margin:36px;background:{};color:{}}}</style>",
                "<h1>Must You Help</h1><p>This document is rendered by the native WebView.</p>",
                "<p>Switch sections in the gallery to close Help.</p></html>"
            ),
            scheme, surface, text
        );
        self.help = Some(ctx.create_webview_html(window, bounds, html));
        self.help_bounds = Some(bounds);
    }

    fn close_help(&mut self, window: WindowId, ctx: &mut AppContext) -> bool {
        if let Some(view) = self.help.take() {
            ctx.close_webview(window, view);
            self.help_bounds = None;
            true
        } else {
            false
        }
    }

    fn touch(
        &mut self,
        id: u64,
        phase: TouchPhase,
        x: f32,
        y: f32,
        window: WindowId,
        ctx: &mut AppContext,
    ) {
        self.touch_mode = true;
        self.content.set_pointer_device(PointerDevice::Touch);
        match phase {
            TouchPhase::Started if self.touch.is_none() => {
                self.touch = Some(Touch {
                    id,
                    start_x: x,
                    start_y: y,
                    previous_y: y,
                    scrolling: false,
                });
                self.input(
                    Input::PointerButton {
                        x,
                        y,
                        phase: Phase::Down,
                    },
                    window,
                    ctx,
                );
            }
            TouchPhase::Moved => {
                let captures_drag = self.content.prevents_vertical_touch_scroll();
                if let Some(touch) = self.touch.as_mut().filter(|touch| touch.id == id) {
                    let dx = (touch.start_x - x).abs();
                    let dy = (touch.start_y - y).abs();
                    let began = !captures_drag && !touch.scrolling && dy >= 8.0 && dy > dx;
                    touch.scrolling |= began;
                    let movement = touch.previous_y - y;
                    touch.previous_y = y;
                    let event = if touch.scrolling {
                        Input::Scroll {
                            x,
                            y,
                            delta: movement,
                        }
                    } else {
                        Input::Pointer { x, y }
                    };
                    if began {
                        self.input(Input::PointerCancel, window, ctx);
                    }
                    self.input(event, window, ctx);
                }
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                if self.touch.as_ref().is_some_and(|touch| touch.id == id) {
                    let touch = self.touch.take().expect("tracked touch");
                    let input = if touch.scrolling || phase == TouchPhase::Cancelled {
                        Input::PointerCancel
                    } else {
                        Input::PointerButton {
                            x,
                            y,
                            phase: Phase::Up,
                        }
                    };
                    self.input(input, window, ctx);
                }
            }
            _ => {}
        }
    }

    fn accessibility(&mut self, id: u64, action: SemanticAction) -> Result<Effect, GalleryError> {
        let Some(node) = self
            .snapshot
            .as_ref()
            .and_then(|tree| tree.nodes.iter().find(|node| node.id.0 == id))
        else {
            return Ok(Effect::None);
        };
        let key = node.key.clone();
        match action {
            SemanticAction::Focus => self.content.focus(&key)?,
            SemanticAction::Click => return self.content.click(&key),
            action @ (SemanticAction::Expand | SemanticAction::Collapse) => {
                if node.semantic_expanded == Some(matches!(action, SemanticAction::Collapse)) {
                    return self.content.click(&key);
                }
            }
            SemanticAction::SetText(text) => {
                self.content.focus(&key)?;
                self.content.key(KeyInput::A, false, true)?;
                if text.is_empty() {
                    self.content.key(KeyInput::Delete, false, false)?;
                } else {
                    return self.content.type_text(&key, &text);
                }
            }
            SemanticAction::SetNumber(value) => {
                if let Widget::Slider { min, max, .. } = node.widget {
                    let value = (value as f32).clamp(min, max);
                    return self.content.dispatch(Command::ChangeNumber { key, value });
                }
            }
            action @ (SemanticAction::Increment | SemanticAction::Decrement) => {
                if matches!(node.widget, Widget::Scroll) {
                    self.content
                        .scroll(&key, accessibility_scroll_delta(node, &action))?;
                    return Ok(Effect::None);
                }
                self.content.focus(&key)?;
                let key = node.range_adjustment_key(matches!(action, SemanticAction::Increment));
                return self.content.key(key, false, false);
            }
        }
        Ok(Effect::None)
    }
}

impl<C: Content> App for Native<C> {
    fn release_idle_resources(&mut self, _window: WindowId) {
        self.content.release_idle_resources();
    }

    fn event(&mut self, window: WindowId, event: AppEvent, ctx: &mut AppContext) {
        match event {
            AppEvent::CursorMoved { x, y } => {
                let x = x - self.content_left();
                let y = y - self.content_top();
                self.touch_mode = false;
                self.content.set_pointer_device(PointerDevice::Mouse);
                self.cursor = Some((x as f32, y as f32));
                self.input(
                    Input::Pointer {
                        x: x as f32,
                        y: y as f32,
                    },
                    window,
                    ctx,
                );
            }
            AppEvent::CursorLeft => {
                self.cursor = None;
                self.input(Input::PointerLeft, window, ctx);
            }
            AppEvent::MouseInput {
                button: MouseButton::Left,
                state,
            } => {
                self.content.set_pointer_device(PointerDevice::Mouse);
                #[cfg(target_os = "android")]
                {
                    if state == ButtonState::Released && self.mouse_cancelled {
                        self.mouse_cancelled = false;
                        return;
                    }
                    self.mouse_down = state == ButtonState::Pressed && self.cursor.is_some();
                    if state == ButtonState::Pressed {
                        self.mouse_cancelled = false;
                    }
                }
                #[cfg(all(target_os = "windows", feature = "native-chrome"))]
                if state == ButtonState::Pressed {
                    self.clear_chrome_focus();
                }
                if let Some((x, y)) = self.cursor {
                    let phase = if state == ButtonState::Pressed {
                        Phase::Down
                    } else {
                        Phase::Up
                    };
                    self.input(Input::PointerButton { x, y, phase }, window, ctx);
                }
            }
            AppEvent::MouseWheel { delta_y, unit, .. } => {
                self.content.set_pointer_device(PointerDevice::Mouse);
                let position = ctx
                    .wheel_position()
                    .map(|(x, y)| {
                        (
                            x - self.content_left() as f32,
                            y - self.content_top() as f32,
                        )
                    })
                    .or(self.cursor);
                if let Some((x, y)) = position {
                    let multiplier = if unit == ScrollUnit::Lines { 36.0 } else { 1.0 };
                    self.input(
                        Input::Scroll {
                            x,
                            y,
                            delta: (-delta_y * multiplier) as f32,
                        },
                        window,
                        ctx,
                    );
                }
            }
            AppEvent::Touch {
                id, phase, x, y, ..
            } => self.touch(
                id,
                phase,
                (x - self.content_left()) as f32,
                (y - self.content_top()) as f32,
                window,
                ctx,
            ),
            AppEvent::KeyboardInput {
                key,
                is_synthetic,
                state: ButtonState::Pressed,
                text,
                modifiers,
                ..
            } => {
                if cfg!(any(
                    target_os = "windows",
                    target_os = "linux",
                    target_os = "macos"
                )) && !is_synthetic
                    && self
                        .content
                        .gallery()
                        .is_some_and(Gallery::note_keyboard_activity)
                {
                    ctx.request_redraw(window);
                }
                #[cfg(all(target_os = "windows", feature = "native-chrome"))]
                if self.chrome_key(
                    &key,
                    modifiers.shift,
                    modifiers.control || modifiers.super_key || modifiers.alt,
                    window,
                    ctx,
                ) {
                    return;
                }
                let shortcut = modifiers.control || modifiers.super_key;
                if let Some(key) = key_input(&key) {
                    if key == KeyInput::Escape
                        && self
                            .content
                            .gallery()
                            .is_some_and(|g| g.is_picking_screen_color())
                    {
                        self.cancel_picker(window, ctx);
                        ctx.request_redraw(window);
                        return;
                    }
                    if key == KeyInput::Escape && self.close_help(window, ctx) {
                        ctx.request_redraw(window);
                        return;
                    }
                    self.input(
                        Input::Key {
                            key,
                            shift: modifiers.shift,
                            shortcut,
                        },
                        window,
                        ctx,
                    );
                }
                let text = text.or_else(|| {
                    if cfg!(target_os = "android") {
                        if let Key::Character(value) = key {
                            return Some(value);
                        }
                    }
                    None
                });
                if !shortcut && !self.composing {
                    if let Some(value) = text.filter(|s| !s.chars().all(char::is_control)) {
                        self.input(Input::Text(value), window, ctx);
                    }
                }
            }
            AppEvent::Ime(ImeEvent::Preedit { text, .. }) => {
                self.composing = !text.is_empty();
                self.input(Input::Composition(text), window, ctx);
            }
            AppEvent::Ime(ImeEvent::Commit(value)) => {
                self.composing = false;
                self.input(Input::Text(value), window, ctx);
            }
            #[cfg(target_os = "android")]
            AppEvent::Ime(ImeEvent::SetSelection { anchor, caret }) => {
                self.input(Input::SetTextSelection { anchor, caret }, window, ctx);
            }
            #[cfg(target_os = "android")]
            AppEvent::Ime(ImeEvent::Replace {
                start,
                end,
                text,
                anchor,
                caret,
            }) => {
                self.composing = false;
                self.input(
                    Input::ReplaceTextRange {
                        start,
                        end,
                        text,
                        anchor,
                        caret,
                    },
                    window,
                    ctx,
                );
            }
            AppEvent::Ime(ImeEvent::Disabled) => {
                self.composing = false;
                self.input(Input::Composition(String::new()), window, ctx);
            }
            #[cfg(target_os = "android")]
            AppEvent::AndroidImeInsets {
                visible,
                visible_bottom,
            } => {
                let bottom =
                    (visible != Some(false) && self.ime_field.is_some()).then_some(visible_bottom);
                if bottom != self.ime_visible_bottom {
                    self.ime_visible_bottom = bottom;
                    self.ime_reveal = bottom.is_some();
                    ctx.request_redraw(window);
                }
            }
            #[cfg(target_os = "android")]
            AppEvent::AndroidSystemInsets(insets) => {
                if self.system_insets != insets {
                    self.system_insets = insets;
                    ctx.request_redraw(window);
                }
            }
            #[cfg(target_os = "android")]
            AppEvent::Resumed => {
                self.system_bar_icons_dark = None;
                ctx.request_redraw(window);
            }
            AppEvent::Focused(false) => {
                self.composing = false;
                #[cfg(target_os = "android")]
                {
                    self.mouse_down = false;
                    self.mouse_cancelled = false;
                }
                #[cfg(all(target_os = "windows", feature = "native-chrome"))]
                self.clear_chrome_focus();
                self.input(Input::LoseFocus, window, ctx);
            }
            AppEvent::CloseRequested => {
                self.cancel_picker(window, ctx);
                self.close_help(window, ctx);
            }
            AppEvent::AccessibilityAction { node, action } => {
                #[cfg(all(target_os = "windows", feature = "native-chrome"))]
                {
                    if self.chrome_accessibility(node, &action, window, ctx) {
                        return;
                    }
                    self.clear_chrome_focus();
                }
                let result = self.accessibility(node, action);
                self.apply(result, window, ctx);
                ctx.request_redraw(window);
            }
            AppEvent::ClipboardWriteFinished { request, result } => {
                if let Some(notify_on_success) = self.toast_clipboard_writes.remove(&request) {
                    let Some(gallery) = self.content.gallery() else {
                        return;
                    };
                    gallery.complete_toast_copy_request(
                        notify_on_success,
                        result.is_ok(),
                        !self.toast_clipboard_writes.is_empty(),
                    );
                    if let Err(error) = result {
                        self.report(format!("无法复制通知文本。{error}"));
                    }
                    ctx.request_redraw(window);
                }
            }
            AppEvent::PlatformError(message) => self.report(message),
            AppEvent::WebView(webview::WebViewEvent::Error {
                view,
                operation,
                message,
            }) => {
                if operation == "create" && self.help == Some(view) {
                    self.help = None;
                }
                self.report(format!("WebView {operation}: {message}"));
                ctx.request_redraw(window);
            }
            AppEvent::WebView(webview::WebViewEvent::Created { .. }) => {
                eprintln!("WebView created")
            }
            AppEvent::WebView(webview::WebViewEvent::CloseRequested { view })
                if self.help == Some(view) =>
            {
                self.close_help(window, ctx);
                ctx.request_redraw(window);
            }
            AppEvent::WebView(webview::WebViewEvent::Closed { view })
                if self.help == Some(view) =>
            {
                self.help = None;
                self.help_bounds = None;
                ctx.request_redraw(window);
            }
            #[cfg(all(target_os = "windows", feature = "native-chrome"))]
            AppEvent::WindowChromeState(state) => {
                if let Some(chrome) = &mut self.chrome {
                    chrome.set_state(state);
                }
            }
            _ => {}
        }
    }

    fn frame(
        &mut self,
        window: WindowId,
        width: u32,
        height: u32,
        scale: f64,
        ctx: &mut AppContext,
    ) -> Frame {
        self.poll_picker(window, ctx);
        #[cfg(feature = "editor")]
        if let Some(patch) = &mut self.preview {
            patch(&mut self.content, ctx);
        }
        let elapsed_wall = self.last_frame.elapsed();
        let elapsed = elapsed_wall.min(Duration::from_millis(50));
        self.last_frame = Instant::now();
        let logical_width = f64::from(width) / scale;
        let logical_height = f64::from(height) / scale;
        #[cfg(target_os = "android")]
        let safe_rect =
            self.system_insets
                .content_rect(logical_width, logical_height, self.ime_visible_bottom);
        #[cfg(target_os = "android")]
        {
            let next_origin = (safe_rect.x0, safe_rect.y0);
            let cancel_gesture = android_safe_input::rebase(
                self.content_origin,
                next_origin,
                &mut self.cursor,
                &mut self.ime_tap,
                &mut self.touch,
                &mut self.mouse_down,
                &mut self.mouse_cancelled,
            );
            self.content_origin = next_origin;
            if cancel_gesture {
                self.input(Input::PointerCancel, window, ctx);
            }
        }
        let top = self.content_top();
        #[cfg(target_os = "android")]
        let viewport = Size::new(safe_rect.width() as f32, safe_rect.height() as f32);
        #[cfg(not(target_os = "android"))]
        let viewport = Size::new(logical_width as f32, (logical_height - top).max(0.0) as f32);
        self.content.viewport(viewport, self.touch_mode, scale);
        let interval = ctx.animation_interval();
        let timing = FrameTiming {
            elapsed,
            wall_elapsed: elapsed_wall,
            interval,
            reduce_motion: self.content.theme().reduce_motion,
        };
        let external_next = match self.content.advance_frame(timing, ctx) {
            Ok(request) => request,
            Err(
                error
                @ (ui_core::UiError::InvalidKey(_) | ui_core::UiError::InvalidProperty { .. }),
            ) => {
                self.report(error.to_string());
                FrameRequest::Wait
            }
            Err(error) => {
                self.report(error.to_string());
                ctx.exit();
                return Frame {
                    scene: Scene::default(),
                    next_frame: FrameRequest::Wait,
                };
            }
        };
        #[cfg(target_os = "android")]
        if std::mem::take(&mut self.ime_reveal) {
            if let Some(edit) = self.snapshot.as_ref().and_then(|snapshot| {
                snapshot
                    .nodes
                    .iter()
                    .find(|node| node.focused && matches!(node.widget, Widget::Input { .. }))
            }) {
                if let Err(error) = self.content.focus(&edit.key) {
                    self.report(error.to_string());
                }
            }
        }
        match self
            .content
            .present_with_wall_time(elapsed, elapsed_wall, interval)
        {
            Ok(mut presented) => {
                self.content.paint_overlay(FrameOverlay {
                    window,
                    scene: &mut presented.scene,
                    snapshot: &presented.tree,
                    viewport,
                    scale_factor: scale,
                    timing,
                    ctx,
                });
                let edit = presented
                    .tree
                    .nodes
                    .iter()
                    .find(|node| node.focused && matches!(node.widget, Widget::Input { .. }));
                ctx.set_ime_allowed(window, edit.is_some());
                #[cfg(target_os = "android")]
                {
                    let state = edit.and_then(|node| {
                        let Widget::Input { value, .. } = &node.widget else {
                            return None;
                        };
                        let caret = node.caret?;
                        let [start, end] = node.selection?;
                        let anchor = if caret == start { end } else { start };
                        Some(ui_platform::ImeTextState {
                            obscured: node.obscured_input,
                            field: node.id.0,
                            text: value.clone(),
                            anchor,
                            caret,
                        })
                    });
                    let field = state.as_ref().map(|state| state.field);
                    if self.ime_field != field {
                        self.composing = false;
                        self.ime_field = field;
                    }
                    ctx.set_ime_text_state(window, state);
                    if let Some((x, y)) = self.ime_tap.take() {
                        if edit.is_some_and(|node| {
                            node.visual_bounds
                                .unwrap_or_else(|| node.bounds.intersection(node.clip))
                                .contains(x, y)
                        }) {
                            ctx.show_ime(window);
                        }
                    }
                }
                if let Some(node) = edit.filter(|_| {
                    matches!(
                        ui_platform::capabilities().ime_cursor_area,
                        ui_platform::Capability::Available
                    )
                }) {
                    let b = node.bounds;
                    ctx.set_ime_cursor_area(
                        window,
                        f64::from(b.x + 14.0) + self.content_left(),
                        f64::from(b.y + 24.0) + top,
                        1.0,
                        22.0,
                    );
                }
                if let Some(view) = self.help {
                    if let Some(bounds) = help_region(&presented.tree)
                        .map(|bounds| self.window_bounds(bounds))
                        .filter(|bounds| Some(*bounds) != self.help_bounds)
                    {
                        ctx.webview_set_bounds(window, view, bounds);
                        self.help_bounds = Some(bounds);
                    }
                }
                let next_frame = presented.next_frame;
                #[cfg(target_os = "android")]
                {
                    let config = self.content.theme();
                    let dark_icons = !config.dark;
                    if self.system_bar_icons_dark != Some(dark_icons) {
                        ctx.set_android_system_bar_icons(window, dark_icons, dark_icons);
                        self.system_bar_icons_dark = Some(dark_icons);
                    }
                    let background = match self.safe_background {
                        Some((cached, color)) if cached == config => color,
                        _ => {
                            let color =
                                ui_material3::Theme::new(config).color(ui_core::ColorRole::Surface);
                            self.safe_background = Some((config, color));
                            color
                        }
                    };
                    presented.scene.place_on_background(
                        ui_render::Rect::new(0.0, 0.0, logical_width, logical_height),
                        background,
                        ui_render::Affine::translate((safe_rect.x0, safe_rect.y0)),
                    );
                }
                #[cfg(all(target_os = "windows", feature = "native-chrome"))]
                let mut next_frame = next_frame;
                #[cfg(all(target_os = "windows", feature = "native-chrome"))]
                if let Some(chrome) = &mut self.chrome {
                    let config = self.content.theme();
                    if chrome.paint(
                        &mut presented.scene,
                        (logical_width, logical_height),
                        &presented.tree,
                        config,
                        elapsed,
                        window,
                        ctx,
                    ) {
                        let delay = ctx.animation_interval();
                        next_frame = Some(next_frame.map_or(delay, |current| current.min(delay)));
                    }
                }
                self.snapshot = Some(presented.tree);
                if self.picker_pending {
                    self.picker_ready = true;
                }
                Frame {
                    scene: presented.scene,
                    next_frame: merge_next_frame(next_frame, external_next),
                }
            }
            Err(error) => {
                self.report(error.to_string());
                ctx.exit();
                Frame {
                    scene: Scene::default(),
                    next_frame: FrameRequest::Wait,
                }
            }
        }
    }

    fn semantics(&mut self, _window: WindowId) -> Option<Semantics> {
        let tree = self.snapshot.as_ref().and_then(semantics)?;
        #[cfg(target_os = "android")]
        let mut tree = tree;
        #[cfg(target_os = "android")]
        for node in &mut tree.nodes {
            node.bounds.x += self.content_left();
            node.bounds.y += self.content_top();
        }
        #[cfg(all(target_os = "windows", feature = "native-chrome"))]
        let mut tree = tree;
        #[cfg(all(target_os = "windows", feature = "native-chrome"))]
        if let Some(chrome) = &self.chrome {
            chrome.append_semantics(&mut tree);
        }
        Some(tree)
    }
}

pub(crate) fn color_error(error: PlatformColorError) -> ScreenColorError {
    match error {
        PlatformColorError::Busy => ScreenColorError::Busy,
        PlatformColorError::Unavailable => ScreenColorError::Unavailable,
        PlatformColorError::SampleFailed => ScreenColorError::SampleFailed,
        PlatformColorError::Platform(message) => ScreenColorError::Platform(message),
    }
}

fn help_region(tree: &Snapshot) -> Option<webview::Bounds> {
    let content = tree.nodes.iter().find(|node| node.key == "content")?.bounds;
    Some(webview::Bounds {
        x: f64::from(content.x + 12.0),
        y: f64::from(content.y + 62.0),
        width: f64::from((content.width - 24.0).max(1.0)),
        height: f64::from((content.height - 74.0).max(1.0)),
    })
}

fn key_input(key: &Key) -> Option<KeyInput> {
    let Key::Named(name) = key else {
        if let Key::Character(value) = key {
            return match value.to_ascii_lowercase().as_str() {
                " " => Some(KeyInput::Space),
                "a" => Some(KeyInput::A),
                "c" => Some(KeyInput::C),
                "v" => Some(KeyInput::V),
                "x" => Some(KeyInput::X),
                _ => None,
            };
        }
        return None;
    };
    Some(match name.as_str() {
        "Tab" => KeyInput::Tab,
        "Enter" => KeyInput::Enter,
        "Space" => KeyInput::Space,
        "Escape" | "BrowserBack" => KeyInput::Escape,
        "ArrowLeft" => KeyInput::Left,
        "ArrowRight" => KeyInput::Right,
        "ArrowUp" => KeyInput::Up,
        "ArrowDown" => KeyInput::Down,
        "Home" => KeyInput::Home,
        "End" => KeyInput::End,
        "Backspace" => KeyInput::Backspace,
        "Delete" => KeyInput::Delete,
        _ => return None,
    })
}

pub(crate) fn accessibility_scroll_delta(
    node: &ui_core::NodeSnapshot,
    action: &SemanticAction,
) -> f32 {
    // Retain a line of context between consecutive pages.
    let page = node.bounds.intersection(node.clip).height * 0.9;
    if matches!(action, SemanticAction::Increment) {
        page
    } else {
        -page
    }
}

pub(crate) fn semantic_node(node: &ui_core::NodeSnapshot) -> SemanticNode {
    let role = match node.role {
        Role::ContentInfo => SemanticRole::ContentInfo,
        Role::Region => SemanticRole::Region,
        Role::Group => SemanticRole::Group,
        Role::TabList => SemanticRole::TabList,
        Role::Tab => SemanticRole::Tab,
        Role::Dialog => SemanticRole::Dialog,
        Role::Heading => SemanticRole::Heading,
        Role::Text => SemanticRole::Text,
        Role::Button => SemanticRole::Button,
        Role::Link => SemanticRole::Link,
        Role::Image => SemanticRole::Image,
        Role::Switch => SemanticRole::Switch,
        Role::CheckBox => SemanticRole::CheckBox,
        Role::Radio => SemanticRole::Radio,
        Role::TextInput => SemanticRole::TextInput,
        Role::Slider => SemanticRole::Slider,
        Role::Progress => SemanticRole::Progress,
        Role::ScrollView => SemanticRole::ScrollView,
        Role::Separator => SemanticRole::Separator,
    };
    let clipped = node
        .visual_bounds
        .unwrap_or_else(|| node.bounds.intersection(node.clip));
    // Flutter's RenderSlider exposes a minimum-sized accessibility target
    // centered on the thumb. Pointer hit-testing still uses the whole track.
    #[cfg(target_os = "android")]
    let clipped = if let (
        Widget::Slider {
            value, min, max, ..
        },
        Some(visual),
    ) = (&node.widget, node.slider_visual.as_ref())
        && max > min
    {
        let bounds = node.bounds;
        let fraction = ((value - min) / (max - min)).clamp(0.0, 1.0);
        let fraction = if node.rtl { 1.0 - fraction } else { fraction };
        let height = (visual.track_height as f32)
            .min(bounds.height)
            .min(bounds.width);
        let inset = height * 0.5 + 2.0;
        let x = bounds.x + inset + (bounds.width - 2.0 * inset).max(1.0) * fraction;
        let y = bounds.y + bounds.height * 0.5;
        ui_core::Bounds::new(x - 24.0, y - 24.0, 48.0, 48.0).intersection(node.clip)
    } else {
        clipped
    };
    let (value, checked, range) = match &node.widget {
        Widget::Scroll if node.max_scroll_dp > 0.0 => (
            None,
            None,
            Some(SemanticRange {
                value: f64::from(node.scroll_dp),
                min: 0.0,
                max: f64::from(node.max_scroll_dp),
            }),
        ),
        Widget::HitTarget { .. } if node.role == Role::Link => {
            (node.semantic_value.clone(), None, None)
        }
        Widget::Input { value, .. } => (Some(value.clone()), None, None),
        Widget::AppSwitch { checked, .. } => (node.semantic_value.clone(), Some(*checked), None),
        Widget::Checkbox { checked, .. }
        | Widget::Radio {
            selected: checked, ..
        } => (None, Some(*checked), None),
        Widget::Slider {
            value, min, max, ..
        } => (
            node.semantic_value.clone(),
            None,
            Some(SemanticRange {
                value: f64::from(*value),
                min: f64::from(*min),
                max: f64::from(*max),
            }),
        ),
        Widget::Progress { value, .. } => (
            None,
            None,
            Some(SemanticRange {
                value: f64::from(*value),
                min: 0.0,
                max: 1.0,
            }),
        ),
        Widget::ProgressBar { value, .. } => (
            None,
            None,
            value.map(|value| SemanticRange {
                value: f64::from(value),
                min: 0.0,
                max: 1.0,
            }),
        ),
        _ => (None, None, None),
    };
    SemanticNode {
        id: node.id.0,
        parent: node.parent.map(|id| id.0),
        role,
        name: match node.role {
            Role::ContentInfo | Role::Region | Role::Image => {
                node.semantic_value.clone().unwrap_or_default()
            }
            _ => node.widget.label().unwrap_or_default().to_owned(),
        },
        value,
        checked,
        range,
        selected: node.semantic_selected,
        expanded: node.semantic_expanded,
        bounds: SemanticBounds {
            x: f64::from(clipped.x),
            y: f64::from(clipped.y),
            width: f64::from(clipped.width),
            height: f64::from(clipped.height),
        },
        disabled: node.disabled,
        input_excluded: node.input_excluded,
        obscured_input: node.obscured_input,
    }
}

/// Converts a laid-out Rust UI snapshot into native accessibility metadata.
pub fn semantics(snapshot: &Snapshot) -> Option<Semantics> {
    let root = snapshot.nodes.first()?.id.0;
    let focus = snapshot
        .semantic_nodes()
        .find(|node| node.focused)
        .map(|node| node.id.0);
    let nodes = snapshot
        .nodes
        .iter()
        .filter(|node| node.id.0 == root || !node.semantics_excluded)
        .map(semantic_node)
        .collect();
    Some(Semantics { root, focus, nodes })
}

#[cfg(test)]
#[test]
fn accessible_preferences_scroll_reaches_both_limits_without_moving_focus() {
    let mut app = make_app(Gallery::default());
    app.content.set_viewport(Size::new(320.0, 616.0), true);
    let present = |app: &mut Native| {
        let tree = app.content.present(Duration::ZERO).unwrap().tree;
        let id = tree
            .semantic_nodes()
            .find(|node| node.key == "content")
            .unwrap()
            .id
            .0;
        let native = semantics(&tree).unwrap();
        let range = native
            .nodes
            .iter()
            .find(|node| node.id == id)
            .unwrap()
            .range
            .unwrap();
        app.snapshot = Some(tree);
        (id, range, native.focus)
    };
    let (id, start, focus) = present(&mut app);
    assert_eq!(start.value, start.min);
    assert!(start.max > 0.0);
    app.accessibility(id, SemanticAction::Increment).unwrap();
    let (_, down, next_focus) = present(&mut app);
    assert!(down.value > start.value);
    assert_eq!(focus, next_focus);
    app.accessibility(id, SemanticAction::Decrement).unwrap();
    assert_eq!(present(&mut app).1.value, start.min);
    app.content.scroll("content", 10000.0).unwrap();
    let (_, end, _) = present(&mut app);
    assert_eq!(end.value, end.max);
}

#[cfg(test)]
#[test]
fn sidebar_range_actions_move_by_eight_and_announce_the_new_percentage() {
    let mut app = make_app(Gallery::default());
    app.content.set_route(crate::gallery::Route::Components);
    app.content.set_viewport(Size::new(960.0, 680.0), false);
    app.content.scroll("content", 10_000.0).unwrap();
    app.content.click("sidebar.demo.open-context").unwrap();
    let present = |app: &mut Native| {
        let tree = app.content.present(Duration::ZERO).unwrap().tree;
        let id = tree
            .semantic_nodes()
            .find(|node| node.key == "app-sidebar-master-detail-resize")
            .unwrap()
            .id
            .0;
        let native = semantics(&tree).unwrap();
        let node = native.nodes.into_iter().find(|node| node.id == id).unwrap();
        app.snapshot = Some(tree);
        (
            id,
            (node.range.unwrap().value * 960.0).round() as u32,
            node.value.unwrap(),
        )
    };
    let (id, width, percent) = present(&mut app);
    assert_eq!((width, percent.as_str()), (196, "20%"));
    app.accessibility(id, SemanticAction::Increment).unwrap();
    assert_eq!(present(&mut app), (id, 204, "21%".to_owned()));
    app.accessibility(id, SemanticAction::Decrement).unwrap();
    assert_eq!(present(&mut app), (id, 196, "20%".to_owned()));
}

#[cfg(test)]
mod semantic_expanded_tests {
    use super::*;
    use ui_core::{UiTree, View, model::ButtonStyle};

    #[test]
    fn semantic_expanded_reaches_native_nodes_when_view_is_reused() {
        let mut tree = UiTree::default();
        let mut previous_id = None;
        for expected in [None, Some(false), Some(true), None, Some(false)] {
            let mut submenu = View::new(
                "submenu",
                Widget::HitTarget {
                    label: "Share".into(),
                },
            );
            if let Some(expanded) = expected {
                submenu = submenu.with_semantic_expanded(expanded);
            }
            tree.reconcile(View::group(
                "root",
                [submenu, View::button("ordinary", "Copy", ButtonStyle::Text)],
            ))
            .unwrap();
            let result = semantics(&tree.snapshot(0)).unwrap();
            let item = result
                .nodes
                .iter()
                .find(|node| node.name == "Share")
                .unwrap();
            if let Some(id) = previous_id {
                assert_eq!(item.id, id);
            }
            previous_id = Some(item.id);
            assert_eq!(item.expanded, expected);
            assert_eq!(
                result
                    .nodes
                    .iter()
                    .find(|node| node.name == "Copy")
                    .unwrap()
                    .expanded,
                None
            );
        }
    }
}

#[cfg(test)]
mod category_tab_accessibility_tests {
    use super::*;
    use ui_core::{UiTree, View, model::ButtonStyle};
    use ui_flutterdesign::layouts::{AppCategory, AppCategoryBar, AppCategoryBarViewOptions};

    #[test]
    fn category_tab_accessibility_preserves_selection_and_activates() {
        let categories = ["Overview", "Privacy"]
            .into_iter()
            .map(|label| AppCategory {
                key: label.to_lowercase(),
                label: label.into(),
            })
            .collect();
        let mut bar = AppCategoryBar::new("categories", categories, 0);
        let widths = [70.0, 55.0];
        let options = AppCategoryBarViewOptions {
            width: 500.0,
            label_widths: &widths,
            max_label_height: 18.0,
            desktop: true,
            rtl: false,
            actions_width: 80.0,
            transparent_window: false,
        };
        let mut tree = UiTree::default();
        let ordinary =
            || View::button("ordinary", "Action", ButtonStyle::Text).with_semantic_selected(true);
        tree.reconcile(bar.view_scrolling(&options, vec![ordinary()]))
            .unwrap();
        let snapshot = tree.snapshot(0);
        let native = semantics(&snapshot).unwrap();
        let list = native
            .nodes
            .iter()
            .find(|node| node.role == SemanticRole::TabList)
            .unwrap();
        let first = native
            .nodes
            .iter()
            .find(|node| node.name == "Overview")
            .unwrap();
        let second = native
            .nodes
            .iter()
            .find(|node| node.name == "Privacy")
            .unwrap();
        assert_eq!(first.role, SemanticRole::Tab);
        assert_eq!(second.role, SemanticRole::Tab);
        assert_eq!(first.parent, Some(list.id));
        assert_eq!(second.parent, Some(list.id));
        assert_eq!((first.selected, second.selected), (Some(true), Some(false)));
        assert_eq!(
            native
                .nodes
                .iter()
                .find(|node| node.name == "Action")
                .unwrap()
                .role,
            SemanticRole::Button
        );
        let second_id = second.id;
        let key = bar.tab_key(1);
        let command = tree.action_click(&key).unwrap().unwrap();
        assert_eq!(bar.handle_command(&command), Some(1));
        bar.set_selected(1, true);
        tree.reconcile(bar.view_scrolling(&options, vec![ordinary()]))
            .unwrap();
        let updated = semantics(&tree.snapshot(1)).unwrap();
        let selected = updated
            .nodes
            .iter()
            .find(|node| node.id == second_id)
            .unwrap();
        assert_eq!(selected.role, SemanticRole::Tab);
        assert_eq!(selected.selected, Some(true));
    }
}

#[cfg(test)]
mod external_frame_tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};
    use ui_core::{Layout, Widget};
    use ui_material3::ThemeConfig;

    struct Probe {
        value: f64,
        target: f64,
        animating: bool,
        duration: Duration,
        advances: usize,
        spinner: bool,
    }

    impl Probe {
        fn new() -> Self {
            Self {
                value: 0.0,
                target: 0.0,
                animating: false,
                duration: Duration::from_millis(100),
                advances: 0,
                spinner: false,
            }
        }

        fn start(&mut self, target: f64) {
            self.target = target;
            self.animating = self.duration > Duration::ZERO;
            if !self.animating {
                self.value = target;
            }
        }

        fn advance(&mut self, timing: FrameTiming) {
            self.advances += 1;
            if !self.animating {
                return;
            }
            if timing.reduce_motion {
                self.value = self.target;
                self.animating = false;
                return;
            }
            let step = timing.elapsed.as_secs_f64() * 10.0;
            if self.target >= self.value {
                self.value = (self.value + step).min(self.target);
            } else {
                self.value = (self.value - step).max(self.target);
            }
            if (self.target - self.value).abs() < 1e-9 {
                self.value = self.target;
                self.animating = false;
            }
        }

        fn view(&self) -> View {
            let mut children = vec![View::text(
                "probe-value",
                format!("{:.3}", self.value),
                14.0,
            )];
            if self.spinner {
                children.push(
                    View::new(
                        "spinner",
                        Widget::ProgressBar {
                            label: "busy".into(),
                            value: None,
                            track: ui_core::ColorRole::SecondaryContainer,
                            thickness: 4.0,
                        },
                    )
                    .with_layout(Layout {
                        width: Some(100.0),
                        height: Some(4.0),
                        ..Layout::default()
                    }),
                );
            }
            View::group("probe-root", children)
        }

        fn next_frame(&self, timing: FrameTiming, external_delay: Duration) -> FrameRequest {
            if self.animating && !timing.reduce_motion {
                FrameRequest::After(external_delay)
            } else {
                FrameRequest::Wait
            }
        }
    }

    fn make_view_app(
        state: Rc<RefCell<Probe>>,
        external_delay: Duration,
        reduce_motion: bool,
    ) -> ViewApp {
        let update_state = Rc::clone(&state);
        let initial = state.borrow().view();
        let update = move |command: Command| {
            if let Command::Click { key } = command {
                if key == "start" {
                    update_state.borrow_mut().start(1.0);
                    return Some(update_state.borrow().view());
                }
                if key == "start-zero" {
                    let mut probe = update_state.borrow_mut();
                    probe.duration = Duration::ZERO;
                    probe.start(1.0);
                    return Some(probe.view());
                }
            }
            None
        };
        let hook_state = Rc::clone(&state);
        let mut app = ViewApp::new(initial, update).unwrap();
        if reduce_motion {
            let mut theme = ThemeConfig::default();
            theme.reduce_motion = true;
            app = app.with_theme(theme);
        }
        app.with_frame_hook(move |timing, _ctx| {
            let mut probe = hook_state.borrow_mut();
            probe.advance(timing);
            let next_frame = probe.next_frame(timing, external_delay);
            FrameStep {
                view: Some(probe.view()),
                next_frame,
            }
        })
    }

    fn frame_view_app(
        native: &mut Native<ViewApp>,
        window: WindowId,
        ctx: &mut AppContext,
        elapsed: Duration,
    ) -> Frame {
        native.last_frame = Instant::now().checked_sub(elapsed).unwrap();
        App::frame(native, window, 800, 600, 1.0, ctx)
    }

    fn shown_text(native: &Native<ViewApp>) -> String {
        native
            .snapshot
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .find(|node| node.key == "probe-value")
            .and_then(|node| match &node.widget {
                Widget::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn view_app_external_hook_continues_after_update_and_stops_at_wait() {
        let state = Rc::new(RefCell::new(Probe::new()));
        let app = make_view_app(Rc::clone(&state), Duration::from_millis(40), false);
        let mut native = make_app(app);
        let mut ctx = AppContext::default();
        let window = WindowId(1);

        let idle = frame_view_app(&mut native, window, &mut ctx, Duration::from_millis(16));
        assert_eq!(idle.next_frame, FrameRequest::Wait);
        assert_eq!(state.borrow().advances, 1);
        Content::dispatch(
            &mut native.content,
            Command::Click {
                key: "start".into(),
            },
        )
        .unwrap();
        assert!(state.borrow().animating);

        let mut values = Vec::new();
        let mut requests = Vec::new();
        for _ in 0..12 {
            let frame = frame_view_app(&mut native, window, &mut ctx, Duration::from_millis(16));
            let current = state.borrow().value;
            assert_eq!(shown_text(&native), format!("{current:.3}"));
            values.push(current);
            requests.push(frame.next_frame);
        }
        assert!(
            values[0] > 0.0 && values[0] < 1.0,
            "first presented frame must advance: {values:?}"
        );
        assert_eq!(state.borrow().advances, 13);
        assert_eq!(requests[0], FrameRequest::After(Duration::from_millis(40)));
        assert_eq!(states(&values), true);
        assert_eq!(values.last().copied(), Some(1.0));
        let first_wait = requests
            .iter()
            .position(|request| *request == FrameRequest::Wait);
        assert!(
            first_wait.is_some(),
            "view hook must stop requesting frames: {requests:?}"
        );
        assert!(
            requests[first_wait.unwrap()..]
                .iter()
                .all(|request| *request == FrameRequest::Wait),
            "{requests:?}"
        );
    }

    fn states(values: &[f64]) -> bool {
        values.windows(2).all(|pair| pair[1] >= pair[0])
    }

    #[test]
    fn view_app_reduced_motion_and_zero_duration_return_wait_immediately() {
        let reduced_state = Rc::new(RefCell::new(Probe::new()));
        let mut reduced = make_view_app(Rc::clone(&reduced_state), Duration::from_millis(40), true);
        Content::dispatch(
            &mut reduced,
            Command::Click {
                key: "start".into(),
            },
        )
        .unwrap();
        let mut reduced_native = make_app(reduced);
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        let frame = frame_view_app(
            &mut reduced_native,
            window,
            &mut ctx,
            Duration::from_millis(16),
        );
        assert_eq!(frame.next_frame, FrameRequest::Wait);
        assert_eq!(reduced_state.borrow().value, 1.0);
        assert!(!reduced_state.borrow().animating);

        let zero_state = Rc::new(RefCell::new(Probe::new()));
        let mut zero = make_view_app(Rc::clone(&zero_state), Duration::from_millis(40), false);
        Content::dispatch(
            &mut zero,
            Command::Click {
                key: "start-zero".into(),
            },
        )
        .unwrap();
        assert!(!zero_state.borrow().animating);
        let mut zero_native = make_app(zero);
        let frame = frame_view_app(
            &mut zero_native,
            window,
            &mut ctx,
            Duration::from_millis(16),
        );
        assert_eq!(frame.next_frame, FrameRequest::Wait);
        assert_eq!(zero_state.borrow().value, 1.0);
    }

    #[test]
    fn external_request_merges_with_ui_tree_animation_deadlines() {
        let timing = FrameTiming {
            elapsed: Duration::from_millis(16),
            wall_elapsed: Duration::from_millis(18),
            interval: Duration::from_millis(16),
            reduce_motion: false,
        };
        assert_eq!(timing.motion_elapsed(), Duration::from_millis(16));
        assert_eq!(
            FrameTiming {
                reduce_motion: true,
                ..timing
            }
            .motion_elapsed(),
            Duration::ZERO
        );
        assert_eq!(
            merge_next_frame(None, FrameRequest::Wait),
            FrameRequest::Wait
        );
        assert_eq!(
            merge_next_frame(Some(Duration::from_millis(16)), FrameRequest::Wait),
            FrameRequest::After(Duration::from_millis(16))
        );
        assert_eq!(
            merge_next_frame(
                Some(Duration::from_millis(16)),
                FrameRequest::After(Duration::from_millis(8))
            ),
            FrameRequest::After(Duration::from_millis(8))
        );
        assert_eq!(
            merge_next_frame(
                Some(Duration::from_millis(8)),
                FrameRequest::After(Duration::from_millis(16))
            ),
            FrameRequest::After(Duration::from_millis(8))
        );
        assert_eq!(
            merge_next_frame(Some(Duration::from_millis(16)), FrameRequest::Redraw),
            FrameRequest::Redraw
        );

        let state = Rc::new(RefCell::new(Probe::new()));
        state.borrow_mut().spinner = true;
        let app = make_view_app(Rc::clone(&state), Duration::from_millis(120), false);
        let mut native = make_app(app);
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        let frame = frame_view_app(&mut native, window, &mut ctx, Duration::from_millis(16));
        assert_eq!(
            frame.next_frame,
            FrameRequest::After(ctx.animation_interval())
        );
    }

    #[test]
    fn view_app_hook_reconcile_error_is_reported_as_err() {
        let state = Rc::new(RefCell::new(Probe::new()));
        let initial = state.borrow().view();
        let app = ViewApp::new(initial, |_| None)
            .unwrap()
            .with_frame_hook(|_, _| FrameStep {
                view: Some(View::group(
                    "invalid-root",
                    [
                        View::text("duplicate", "a", 12.0),
                        View::text("duplicate", "b", 12.0),
                    ],
                )),
                next_frame: FrameRequest::After(Duration::from_millis(1)),
            });
        let mut app = app;
        let timing = FrameTiming {
            elapsed: Duration::from_millis(16),
            wall_elapsed: Duration::from_millis(16),
            interval: Duration::from_millis(16),
            reduce_motion: false,
        };
        let error = Content::advance_frame(&mut app, timing, &mut AppContext::default());
        assert!(error.is_err());
    }
}

#[cfg(test)]
mod overlay_tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};
    use ui_core::{Layout, View};
    use ui_render::{Color, Rect};

    #[derive(Clone, Debug)]
    struct Observed {
        window: WindowId,
        viewport: Size,
        scale: f64,
        timing: FrameTiming,
        root_key: Option<String>,
        label_size: Option<(f32, f32)>,
    }

    #[test]
    fn view_app_overlay_runs_after_layout_and_mutates_presented_scene() {
        let observed = Rc::new(RefCell::new(None::<Observed>));
        let capture = Rc::clone(&observed);
        let view = View::group(
            "overlay-root",
            [
                View::text("overlay-label", "base", 14.0).with_layout(Layout {
                    width: Some(80.0),
                    height: Some(24.0),
                    ..Layout::default()
                }),
            ],
        );
        let app = ViewApp::new(view, |_| None)
            .unwrap()
            .with_frame_overlay(move |overlay| {
                *capture.borrow_mut() = Some(Observed {
                    window: overlay.window,
                    viewport: overlay.viewport,
                    scale: overlay.scale_factor,
                    timing: overlay.timing,
                    root_key: overlay.snapshot.nodes.first().map(|node| node.key.clone()),
                    label_size: overlay
                        .snapshot
                        .nodes
                        .iter()
                        .find(|node| node.key == "overlay-label")
                        .map(|node| (node.bounds.width, node.bounds.height)),
                });
                overlay.scene.fill_rect(
                    Rect::new(0.0, 0.0, 100.0, 40.0),
                    0.0,
                    Color::rgb(200, 10, 20),
                );
            });
        let mut native = make_app(app);
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        native.last_frame = Instant::now()
            .checked_sub(Duration::from_millis(16))
            .unwrap();
        let frame = App::frame(&mut native, window, 800, 600, 1.0, &mut ctx);

        let observed = observed.borrow().clone().expect("overlay ran");
        assert_eq!(observed.window, window);
        assert_eq!(observed.viewport, Size::new(800.0, 600.0));
        assert_eq!(observed.scale, 1.0);
        assert!(!observed.timing.reduce_motion);
        assert!(observed.timing.elapsed > Duration::ZERO);
        assert_eq!(observed.root_key.as_deref(), Some("overlay-root"));
        assert_eq!(observed.label_size, Some((80.0, 24.0)));

        let _ = frame;
    }
}
