//! Native multi-window application runtime for ordinary Must You apps.

use super::content::{DEFAULT_WIDGETS, ViewSurface};
use super::*;
use std::fmt;
use ui_core::{UiError, View};
use ui_material3::ThemeConfig;
use ui_platform::{CloseDecision, FrameErrorPolicy, ScrollTarget};

#[cfg(test)]
#[path = "../../test/longterm/runtime_selection.rs"]
mod runtime_selection;

/// Result of a host input hook before the retained view processes the input.
pub enum InputHook {
    /// Let the retained view handle the input normally.
    Pass,
    /// Consume the input; the retained view stays unchanged.
    Consumed,
    /// Cancel the retained pointer gesture after the application handled it.
    CancelPointer,
    /// Cancel the retained pointer gesture and reconcile a rebuilt view.
    CancelPointerAndRebuild(View),
    /// Reconcile a rebuilt view after the application updated its state.
    Rebuild(View),
}

/// A family of native views that share one application object and one event
/// loop. The runtime retains layout, editing, focus, scroll and rendering
/// state separately for each [`WindowId`].
///
/// Call [`AppContext::create_window`] from `update`, `event` or
/// `close_requested` to open another operating-system window in this process.
/// The new window receives `AppEvent::Opened`; return its root from `view`.
pub trait WindowApp {
    /// Build the root view the first time a window needs content.
    fn view(&mut self, window: WindowId, ctx: &mut AppContext) -> View;

    /// Handle a command produced by the retained view tree. Return a new root
    /// only when this window's interface changed.
    fn update(
        &mut self,
        window: WindowId,
        command: Command,
        ctx: &mut AppContext,
    ) -> Result<Option<View>, UiError> {
        let _ = (window, command, ctx);
        Ok(None)
    }

    /// A proposed update failed key or property validation before changing
    /// the mounted tree. The old page remains live. Applications may repair
    /// their own model or close this window through the context.
    fn view_rejected(&mut self, window: WindowId, error: UiError, _ctx: &mut AppContext) {
        eprintln!("rustui window {window:?} rejected view: {error}");
    }

    /// Intercept pointer input that a custom composed strip owns. The default
    /// passes every input to the retained view. Returning a rebuilt view is
    /// required when an application-owned controller changes geometry or
    /// horizontal scroll offset, because the retained tree is otherwise kept.
    fn input(&mut self, window: WindowId, input: &Input, ctx: &mut AppContext) -> InputHook {
        let _ = (window, input, ctx);
        InputHook::Pass
    }

    /// Observe host and native window events. Returning a root rebuilds this
    /// window after the event.
    fn event(&mut self, window: WindowId, event: AppEvent, ctx: &mut AppContext) -> Option<View> {
        let _ = (window, event, ctx);
        None
    }

    /// Advance application-owned controllers once per frame before the
    /// retained surface presents. The hook may return a rebuilt root view for
    /// this window and the next frame request needed by those controllers.
    ///
    /// It defaults to no work and `FrameRequest::Wait`, so existing
    /// applications keep their current frame scheduling unchanged. The runtime
    /// merges the returned request with UiTree and scrollbar animation
    /// deadlines. Under reduced motion, settle controllers immediately and
    /// return `FrameRequest::Wait` instead of requesting more frames.
    fn advance_frame(
        &mut self,
        _window: WindowId,
        _timing: FrameTiming,
        _ctx: &mut AppContext,
    ) -> FrameStep {
        FrameStep::wait()
    }

    /// Paint custom frame decoration after the retained view has been laid
    /// out and presented. This runs once per presented frame before the host
    /// submits the scene and defaults to no work. Painting here does not add
    /// hit targets or accessibility nodes; applications that place interactive
    /// controls in the decorated region keep retained controls or handle their
    /// events explicitly.
    fn paint_overlay(&mut self, _window: WindowId, _overlay: FrameOverlay<'_>) {}

    /// Theme used by one window. Each window keeps its own theme state.
    fn theme(&self, _window: WindowId) -> ThemeConfig {
        ThemeConfig::default()
    }

    /// Approve, defer, or reject a native close request for one window.
    fn close_requested(&mut self, _window: WindowId, _ctx: &mut AppContext) -> CloseDecision {
        CloseDecision::Allow
    }

    /// Decide whether a rendering failure terminates the whole process or is
    /// handled using the remaining windows.
    fn frame_error(&mut self, _window: WindowId, _ctx: &mut AppContext) -> FrameErrorPolicy {
        FrameErrorPolicy::Exit
    }

    /// Run this application with its primary native window.
    fn run(self, options: RunOptions) -> Result<(), ui_platform::PlatformError>
    where
        Self: Sized + 'static,
    {
        self.run_selected::<DEFAULT_WIDGETS>(options)
    }

    /// Compile only the requested widget painters. The mask covers every
    /// window and every later update, including roots returned by frame hooks.
    fn run_selected<const WIDGETS: u32>(
        self,
        options: RunOptions,
    ) -> Result<(), ui_platform::PlatformError>
    where
        Self: Sized + 'static,
    {
        ui_platform::run(WindowRuntime::<Self, WIDGETS>::new(self), options)
    }

    /// Run this application from the Android NativeActivity entrypoint.
    #[cfg(target_os = "android")]
    fn run_android(
        self,
        android_app: ui_platform::AndroidApp,
        options: RunOptions,
    ) -> Result<(), ui_platform::PlatformError>
    where
        Self: Sized + 'static,
    {
        self.run_android_selected::<DEFAULT_WIDGETS>(android_app, options)
    }

    /// Android counterpart of [`WindowApp::run_selected`].
    #[cfg(target_os = "android")]
    fn run_android_selected<const WIDGETS: u32>(
        self,
        android_app: ui_platform::AndroidApp,
        options: RunOptions,
    ) -> Result<(), ui_platform::PlatformError>
    where
        Self: Sized + 'static,
    {
        ui_platform::run_android(
            WindowRuntime::<Self, WIDGETS>::new(self),
            android_app,
            options,
        )
    }
}

struct TouchTrack {
    id: u64,
    start_x: f32,
    start_y: f32,
    previous_y: f32,
    scrolling: bool,
}

struct ViewWindow<const WIDGETS: u32> {
    surface: ViewSurface<WIDGETS>,
    theme: ThemeConfig,
    cursor: Option<(f32, f32)>,
    touch: Option<TouchTrack>,
    touch_mode: bool,
    composing: bool,
    #[cfg(target_os = "android")]
    ime_tap: Option<(f32, f32)>,
    snapshot: Option<Snapshot>,
    last_frame: Instant,
}

impl<const WIDGETS: u32> ViewWindow<WIDGETS> {
    fn new(view: View, theme: ThemeConfig) -> Result<Self, UiError> {
        let mut surface = ViewSurface::<WIDGETS>::new(theme);
        surface.reconcile(view)?;
        Ok(Self {
            surface,
            theme,
            cursor: None,
            touch: None,
            touch_mode: false,
            composing: false,
            #[cfg(target_os = "android")]
            ime_tap: None,
            snapshot: None,
            last_frame: Instant::now(),
        })
    }
}

struct WindowRuntime<A: WindowApp, const WIDGETS: u32 = DEFAULT_WIDGETS> {
    app: A,
    windows: HashMap<WindowId, ViewWindow<WIDGETS>>,
}

impl<A: WindowApp, const WIDGETS: u32> WindowRuntime<A, WIDGETS> {
    fn new(app: A) -> Self {
        Self {
            app,
            windows: HashMap::new(),
        }
    }

    fn abort(&self, window: WindowId, error: impl fmt::Display, ctx: &mut AppContext) {
        eprintln!("rustui window {window:?} stopped: {error}");
        ctx.exit();
    }

    fn ensure_window(&mut self, window: WindowId, initial: Option<View>, ctx: &mut AppContext) {
        if self.windows.contains_key(&window) {
            if let Some(view) = initial {
                self.reconcile(window, view, ctx);
            }
            return;
        }
        let view = initial.unwrap_or_else(|| self.app.view(window, ctx));
        let theme = self.app.theme(window);
        match ViewWindow::new(view, theme) {
            Ok(state) => {
                self.windows.insert(window, state);
            }
            Err(error) => self.abort(window, error, ctx),
        }
    }

    fn reconcile(&mut self, window: WindowId, view: View, ctx: &mut AppContext) {
        let Some(state) = self.windows.get_mut(&window) else {
            self.ensure_window(window, Some(view), ctx);
            return;
        };
        if let Err(error) = state.surface.reconcile(view) {
            self.handle_view_error(window, error, ctx);
        }
    }

    // Only validation errors are guaranteed to precede any tree mutation.
    fn handle_view_error(
        &mut self,
        window: WindowId,
        error: UiError,
        ctx: &mut AppContext,
    ) -> bool {
        if matches!(
            error,
            UiError::InvalidKey(_) | UiError::InvalidProperty { .. }
        ) {
            self.app.view_rejected(window, error, ctx);
            true
        } else {
            self.abort(window, error, ctx);
            false
        }
    }

    fn dispatch_command(&mut self, window: WindowId, mut command: Command, ctx: &mut AppContext) {
        loop {
            let clipboard = self
                .windows
                .get_mut(&window)
                .and_then(|state| state.surface.clipboard_input(&command));
            if let Some(input) = clipboard {
                let next = self
                    .windows
                    .get_mut(&window)
                    .and_then(|state| state.surface.input(input));
                match next {
                    Some(next) => {
                        command = next;
                        continue;
                    }
                    None => return,
                }
            }
            match self.app.update(window, command, ctx) {
                Ok(Some(view)) => self.reconcile(window, view, ctx),
                Ok(None) => {}
                Err(error) => self.abort(window, error, ctx),
            }
            let scroll_changed = self.apply_scroll_requests(window, ctx);
            if scroll_changed {
                ctx.request_redraw(window);
            }
            return;
        }
    }

    /// Apply programmatic scroll requests issued by the app during a callback.
    /// Requests naming keys that are not mounted are ignored without failing
    /// the window, matching how Flutter ignores a disposed scroll controller.
    fn apply_scroll_requests(&mut self, window: WindowId, ctx: &mut AppContext) -> bool {
        let requests = ctx.take_scroll_requests();
        let Some(state) = self.windows.get_mut(&window) else {
            return false;
        };
        let mut changed = false;
        for request in requests {
            if request.window != window {
                continue;
            }
            let applied = match &request.target {
                ScrollTarget::Offset(offset) => {
                    state.surface.scroll_to_offset(&request.scroll_key, *offset)
                }
                ScrollTarget::Reveal { key, padding } => {
                    state
                        .surface
                        .reveal_in_scroll(&request.scroll_key, key, *padding)
                }
            };
            changed |= applied;
        }
        changed
    }

    fn input(&mut self, window: WindowId, input: Input, ctx: &mut AppContext) {
        match self.app.input(window, &input, ctx) {
            InputHook::Pass => {}
            InputHook::Consumed => {
                ctx.request_redraw(window);
                return;
            }
            InputHook::CancelPointer => {
                if let Some(state) = self.windows.get_mut(&window) {
                    state.surface.input(Input::PointerCancel);
                }
                ctx.request_redraw(window);
                return;
            }
            InputHook::CancelPointerAndRebuild(view) => {
                if let Some(state) = self.windows.get_mut(&window) {
                    state.surface.input(Input::PointerCancel);
                }
                self.reconcile(window, view, ctx);
                ctx.request_redraw(window);
                return;
            }
            InputHook::Rebuild(view) => {
                self.reconcile(window, view, ctx);
                ctx.request_redraw(window);
                return;
            }
        }
        let command = self
            .windows
            .get_mut(&window)
            .and_then(|state| state.surface.input(input));
        if let Some(command) = command {
            self.dispatch_command(window, command, ctx);
        }
        ctx.request_redraw(window);
    }

    fn touch(
        &mut self,
        window: WindowId,
        id: u64,
        phase: TouchPhase,
        x: f32,
        y: f32,
        ctx: &mut AppContext,
    ) {
        let mut inputs = Vec::new();
        let Some(state) = self.windows.get_mut(&window) else {
            return;
        };
        state.touch_mode = true;
        state.surface.set_pointer_device(PointerDevice::Touch);
        match phase {
            TouchPhase::Started if state.touch.is_none() => {
                state.touch = Some(TouchTrack {
                    id,
                    start_x: x,
                    start_y: y,
                    previous_y: y,
                    scrolling: false,
                });
                inputs.push(Input::PointerButton {
                    x,
                    y,
                    phase: Phase::Down,
                });
            }
            TouchPhase::Moved => {
                let captures_drag = state.surface.prevents_vertical_touch_scroll();
                if let Some(touch) = state.touch.as_mut().filter(|touch| touch.id == id) {
                    let dx = (touch.start_x - x).abs();
                    let dy = (touch.start_y - y).abs();
                    let began = !captures_drag && !touch.scrolling && dy >= 8.0 && dy > dx;
                    touch.scrolling |= began;
                    let movement = touch.previous_y - y;
                    touch.previous_y = y;
                    if began {
                        inputs.push(Input::PointerCancel);
                    }
                    inputs.push(if touch.scrolling {
                        Input::Scroll {
                            x,
                            y,
                            delta: movement,
                        }
                    } else {
                        Input::Pointer { x, y }
                    });
                }
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                if state.touch.as_ref().is_some_and(|touch| touch.id == id) {
                    let touch = state.touch.take().expect("tracked touch");
                    #[cfg(target_os = "android")]
                    if !touch.scrolling && phase == TouchPhase::Ended {
                        state.ime_tap = Some((x, y));
                    }
                    inputs.push(if touch.scrolling || phase == TouchPhase::Cancelled {
                        Input::PointerCancel
                    } else {
                        Input::PointerButton {
                            x,
                            y,
                            phase: Phase::Up,
                        }
                    });
                }
            }
            _ => {}
        }
        for input in inputs {
            self.input(window, input, ctx);
        }
    }
}

impl<A: WindowApp, const WIDGETS: u32> App for WindowRuntime<A, WIDGETS> {
    fn release_idle_resources(&mut self, window: WindowId) {
        if let Some(state) = self.windows.get_mut(&window) {
            state.surface.release_idle_resources();
        }
    }

    fn event(&mut self, window: WindowId, event: AppEvent, ctx: &mut AppContext) {
        if matches!(event, AppEvent::Destroyed) {
            let _ = self.app.event(window, event, ctx);
            self.windows.remove(&window);
            return;
        }

        let rebuild = self.app.event(window, event.clone(), ctx);
        if let Some(view) = rebuild {
            self.reconcile(window, view, ctx);
        } else if matches!(event, AppEvent::Opened { .. }) {
            self.ensure_window(window, None, ctx);
        }

        match event {
            AppEvent::CursorMoved { x, y } => {
                let Some(state) = self.windows.get_mut(&window) else {
                    return;
                };
                state.touch_mode = false;
                state.surface.set_pointer_device(PointerDevice::Mouse);
                state.cursor = Some((x as f32, y as f32));
                self.input(
                    window,
                    Input::Pointer {
                        x: x as f32,
                        y: y as f32,
                    },
                    ctx,
                );
            }
            AppEvent::CursorLeft => {
                if let Some(state) = self.windows.get_mut(&window) {
                    state.cursor = None;
                }
                self.input(window, Input::PointerLeft, ctx);
            }
            AppEvent::MouseInput {
                button: MouseButton::Left,
                state,
            } => {
                let cursor = self.windows.get_mut(&window).and_then(|window| {
                    window.surface.set_pointer_device(PointerDevice::Mouse);
                    window.cursor
                });
                if let Some((x, y)) = cursor {
                    self.input(
                        window,
                        Input::PointerButton {
                            x,
                            y,
                            phase: if state == ButtonState::Pressed {
                                Phase::Down
                            } else {
                                Phase::Up
                            },
                        },
                        ctx,
                    );
                }
            }
            AppEvent::MouseWheel { delta_y, unit, .. } => {
                let position = self.windows.get_mut(&window).and_then(|window| {
                    window.surface.set_pointer_device(PointerDevice::Mouse);
                    ctx.wheel_position().or(window.cursor)
                });
                if let Some((x, y)) = position {
                    let factor = if unit == ScrollUnit::Lines { 36.0 } else { 1.0 };
                    self.input(
                        window,
                        Input::Scroll {
                            x,
                            y,
                            delta: (-delta_y * factor) as f32,
                        },
                        ctx,
                    );
                }
            }
            AppEvent::Touch {
                id, phase, x, y, ..
            } => self.touch(window, id, phase, x as f32, y as f32, ctx),
            AppEvent::KeyboardInput {
                key,
                state: ButtonState::Pressed,
                text,
                modifiers,
                ..
            } => {
                let shortcut = modifiers.control || modifiers.super_key;
                if let Some(key) = super::key_input(&key) {
                    if let Some(window_state) = self.windows.get_mut(&window) {
                        window_state.touch_mode = false;
                    }
                    self.input(
                        window,
                        Input::Key {
                            key,
                            shift: modifiers.shift,
                            shortcut,
                        },
                        ctx,
                    );
                }
                let text = text.or_else(|| match &key {
                    Key::Character(value) if cfg!(target_os = "android") => Some(value.clone()),
                    _ => None,
                });
                let composing = self
                    .windows
                    .get(&window)
                    .is_some_and(|window| window.composing);
                if !shortcut
                    && !composing
                    && let Some(value) = text.filter(|text| !text.chars().all(char::is_control))
                {
                    self.input(window, Input::Text(value), ctx);
                }
            }
            AppEvent::Ime(ImeEvent::Preedit { text, .. }) => {
                if let Some(window) = self.windows.get_mut(&window) {
                    window.composing = !text.is_empty();
                }
                self.input(window, Input::Composition(text), ctx);
            }
            AppEvent::Ime(ImeEvent::Commit(value)) => {
                if let Some(window) = self.windows.get_mut(&window) {
                    window.composing = false;
                }
                self.input(window, Input::Text(value), ctx);
            }
            #[cfg(target_os = "android")]
            AppEvent::Ime(ImeEvent::SetSelection { anchor, caret }) => {
                self.input(window, Input::SetTextSelection { anchor, caret }, ctx);
            }
            #[cfg(target_os = "android")]
            AppEvent::Ime(ImeEvent::Replace {
                start,
                end,
                text,
                anchor,
                caret,
            }) => {
                if let Some(state) = self.windows.get_mut(&window) {
                    state.composing = false;
                }
                self.input(
                    window,
                    Input::ReplaceTextRange {
                        start,
                        end,
                        text,
                        anchor,
                        caret,
                    },
                    ctx,
                );
            }
            AppEvent::Ime(ImeEvent::Disabled) => {
                if let Some(window) = self.windows.get_mut(&window) {
                    window.composing = false;
                }
                self.input(window, Input::Composition(String::new()), ctx);
            }
            AppEvent::Focused(false) => {
                if let Some(window) = self.windows.get_mut(&window) {
                    window.composing = false;
                }
                self.input(window, Input::LoseFocus, ctx);
            }
            AppEvent::AccessibilityAction { node, action } => {
                let Some(snapshot) = self
                    .windows
                    .get(&window)
                    .and_then(|window| window.snapshot.clone())
                else {
                    return;
                };
                let Some(window_state) = self.windows.get_mut(&window) else {
                    return;
                };
                match window_state
                    .surface
                    .accessibility_command(&snapshot, node, action)
                {
                    Ok(Some(command)) => self.dispatch_command(window, command, ctx),
                    Ok(None) => {}
                    Err(error) => self.abort(window, error, ctx),
                }
                ctx.request_redraw(window);
            }
            _ => {}
        }
    }

    fn close_requested(&mut self, window: WindowId, ctx: &mut AppContext) -> CloseDecision {
        self.app.close_requested(window, ctx)
    }

    fn frame_error(&mut self, window: WindowId, ctx: &mut AppContext) -> FrameErrorPolicy {
        self.app.frame_error(window, ctx)
    }

    fn frame(
        &mut self,
        window: WindowId,
        width: u32,
        height: u32,
        scale: f64,
        ctx: &mut AppContext,
    ) -> Frame {
        if !self.windows.contains_key(&window) {
            self.ensure_window(window, None, ctx);
        }
        let configured = self.app.theme(window);
        let (elapsed_wall, elapsed, interval) = {
            let Some(state) = self.windows.get_mut(&window) else {
                return Frame {
                    scene: Scene::default(),
                    next_frame: FrameRequest::Wait,
                };
            };
            if state.theme != configured {
                state.surface.set_theme(configured);
                state.theme = configured;
            }
            let elapsed_wall = state.last_frame.elapsed();
            let elapsed = elapsed_wall.min(Duration::from_millis(50));
            state.last_frame = Instant::now();
            (elapsed_wall, elapsed, ctx.animation_interval())
        };
        let timing = FrameTiming {
            elapsed,
            wall_elapsed: elapsed_wall,
            interval,
            reduce_motion: configured.reduce_motion,
        };
        let FrameStep {
            view,
            next_frame: external_next,
        } = self.app.advance_frame(window, timing, ctx);
        if let Some(view) = view {
            let Some(state) = self.windows.get_mut(&window) else {
                return Frame {
                    scene: Scene::default(),
                    next_frame: FrameRequest::Wait,
                };
            };
            if let Err(error) = state.surface.reconcile(view)
                && !self.handle_view_error(window, error, ctx)
            {
                return Frame {
                    scene: Scene::default(),
                    next_frame: FrameRequest::Wait,
                };
            }
        }
        let Some(state) = self.windows.get_mut(&window) else {
            return Frame {
                scene: Scene::default(),
                next_frame: FrameRequest::Wait,
            };
        };
        let viewport = Size::new(
            (f64::from(width) / scale) as f32,
            (f64::from(height) / scale) as f32,
        );
        state.surface.viewport(viewport, state.touch_mode, scale);
        match state.surface.present(elapsed, elapsed_wall, interval) {
            Ok(mut presented) => {
                self.app.paint_overlay(
                    window,
                    FrameOverlay {
                        window,
                        scene: &mut presented.scene,
                        snapshot: &presented.tree,
                        viewport,
                        scale_factor: scale,
                        timing,
                        ctx,
                    },
                );
                let edit = presented
                    .tree
                    .nodes
                    .iter()
                    .find(|node| node.focused && matches!(node.widget, Widget::Input { .. }));
                ctx.set_ime_allowed(window, edit.is_some());
                #[cfg(target_os = "android")]
                {
                    let input = edit.and_then(|node| {
                        let Widget::Input { value, .. } = &node.widget else {
                            return None;
                        };
                        let caret = node.caret?;
                        let [start, end] = node.selection?;
                        Some(ui_platform::ImeTextState {
                            field: node.id.0,
                            obscured: node.obscured_input,
                            text: value.clone(),
                            anchor: if caret == start { end } else { start },
                            caret,
                        })
                    });
                    ctx.set_ime_text_state(window, input);
                    if let Some((x, y)) = state.ime_tap.take()
                        && edit
                            .is_some_and(|node| node.bounds.intersection(node.clip).contains(x, y))
                    {
                        ctx.show_ime(window);
                    }
                }
                if let Some(node) = edit
                    && matches!(
                        ui_platform::capabilities().ime_cursor_area,
                        ui_platform::Capability::Available
                    )
                {
                    let bounds = node.bounds;
                    ctx.set_ime_cursor_area(
                        window,
                        f64::from(bounds.x + 14.0),
                        f64::from(bounds.y + 24.0),
                        1.0,
                        22.0,
                    );
                }
                let next_frame = presented.next_frame;
                state.snapshot = Some(presented.tree);
                Frame {
                    scene: presented.scene,
                    next_frame: merge_next_frame(next_frame, external_next),
                }
            }
            Err(error) => {
                self.abort(window, error, ctx);
                Frame {
                    scene: Scene::default(),
                    next_frame: FrameRequest::Wait,
                }
            }
        }
    }

    fn semantics(&mut self, window: WindowId) -> Option<ui_platform::Semantics> {
        let state = self.windows.get(&window)?;
        super::semantics(state.snapshot.as_ref()?)
    }
}

#[cfg(test)]
mod external_frame_tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    use ui_core::{Layout, Widget};

    struct ProbeState {
        value: f64,
        target: f64,
        animating: bool,
        duration: Duration,
        advances: usize,
        last_timing: Option<FrameTiming>,
    }

    impl ProbeState {
        fn new() -> Self {
            Self {
                value: 0.0,
                target: 0.0,
                animating: false,
                duration: Duration::from_millis(100),
                advances: 0,
                last_timing: None,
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
            self.last_timing = Some(timing);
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
            View::group(
                "probe-root",
                [View::text(
                    "probe-value",
                    format!("{:.3}", self.value),
                    14.0,
                )],
            )
        }

        fn next_frame(&self, timing: FrameTiming) -> FrameRequest {
            if self.animating && !timing.reduce_motion {
                FrameRequest::After(timing.interval)
            } else {
                FrameRequest::Wait
            }
        }
    }

    struct ProbeApp {
        state: Rc<RefCell<ProbeState>>,
        reduce_motion: bool,
        hook_calls: usize,
        invalid_view: bool,
    }

    impl WindowApp for ProbeApp {
        fn view(&mut self, _window: WindowId, _ctx: &mut AppContext) -> View {
            self.state.borrow().view()
        }

        fn update(
            &mut self,
            _window: WindowId,
            command: Command,
            _ctx: &mut AppContext,
        ) -> Result<Option<View>, UiError> {
            if let Command::Click { key } = command {
                match key.as_str() {
                    "start" => self.state.borrow_mut().start(1.0),
                    "start-zero" => {
                        let mut state = self.state.borrow_mut();
                        state.duration = Duration::ZERO;
                        state.start(1.0);
                    }
                    "toggle-reduced" => self.reduce_motion = !self.reduce_motion,
                    _ => return Ok(None),
                }
                return Ok(Some(self.state.borrow().view()));
            }
            Ok(None)
        }

        fn theme(&self, _window: WindowId) -> ThemeConfig {
            let mut theme = ThemeConfig::default();
            theme.reduce_motion = self.reduce_motion;
            theme
        }

        fn advance_frame(
            &mut self,
            _window: WindowId,
            timing: FrameTiming,
            _ctx: &mut AppContext,
        ) -> FrameStep {
            self.hook_calls += 1;
            let mut state = self.state.borrow_mut();
            state.advance(timing);
            let next_frame = state.next_frame(timing);
            let view = if self.invalid_view {
                View::group(
                    "invalid-root",
                    [
                        View::text("duplicate", "a", 12.0),
                        View::text("duplicate", "b", 12.0),
                    ],
                )
            } else {
                state.view()
            };
            FrameStep {
                view: Some(view),
                next_frame,
            }
        }
    }

    fn window_runtime(app: ProbeApp) -> (WindowRuntime<ProbeApp>, WindowId, AppContext) {
        let mut runtime = WindowRuntime {
            app,
            windows: HashMap::new(),
        };
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        runtime.ensure_window(window, None, &mut ctx);
        (runtime, window, ctx)
    }

    fn frame_after(
        runtime: &mut WindowRuntime<ProbeApp>,
        window: WindowId,
        ctx: &mut AppContext,
        elapsed: Duration,
    ) -> Frame {
        runtime.windows.get_mut(&window).unwrap().last_frame =
            Instant::now().checked_sub(elapsed).unwrap();
        runtime.frame(window, 800, 600, 1.0, ctx)
    }

    fn shown_text(runtime: &WindowRuntime<ProbeApp>, window: WindowId) -> String {
        runtime.windows[&window]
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
    fn update_starts_external_animation_and_frames_continue_until_wait() {
        let state = Rc::new(RefCell::new(ProbeState::new()));
        let (mut runtime, window, mut ctx) = window_runtime(ProbeApp {
            state: Rc::clone(&state),
            reduce_motion: false,
            hook_calls: 0,
            invalid_view: false,
        });
        let idle = frame_after(&mut runtime, window, &mut ctx, Duration::from_millis(16));
        assert_eq!(idle.next_frame, FrameRequest::Wait);
        assert_eq!(state.borrow().advances, 1);

        runtime.dispatch_command(
            window,
            Command::Click {
                key: "start".into(),
            },
            &mut ctx,
        );
        assert!(state.borrow().animating);
        assert_eq!(state.borrow().value, 0.0);

        let mut values = Vec::new();
        let mut requests = Vec::new();
        for _ in 0..12 {
            let frame = frame_after(&mut runtime, window, &mut ctx, Duration::from_millis(16));
            let current = state.borrow().value;
            assert_eq!(shown_text(&runtime, window), format!("{current:.3}"));
            values.push(current);
            requests.push(frame.next_frame);
        }
        assert!(
            values[0] > 0.0 && values[0] < 1.0,
            "first frame after update must advance: {values:?}"
        );
        assert!(values.windows(2).all(|pair| pair[1] >= pair[0]));
        assert_eq!(values.last().copied(), Some(1.0));
        assert_eq!(requests[0], FrameRequest::After(ctx.animation_interval()));
        let first_wait = requests
            .iter()
            .position(|request| *request == FrameRequest::Wait);
        assert!(
            first_wait.is_some(),
            "animation must stop requesting frames: {requests:?}"
        );
        assert!(
            requests[first_wait.unwrap()..]
                .iter()
                .all(|request| *request == FrameRequest::Wait)
        );
        let timing = state.borrow().last_timing.unwrap();
        assert!(timing.elapsed >= Duration::from_millis(16));
        assert!(!timing.reduce_motion);

        let calls = runtime.app.hook_calls;
        runtime.event(window, AppEvent::Destroyed, &mut ctx);
        assert!(!runtime.windows.contains_key(&window));
        runtime.release_idle_resources(window);
        assert_eq!(runtime.app.hook_calls, calls);
    }

    #[test]
    fn reduced_motion_and_zero_duration_settle_with_wait() {
        let state = Rc::new(RefCell::new(ProbeState::new()));
        let (mut runtime, window, mut ctx) = window_runtime(ProbeApp {
            state: Rc::clone(&state),
            reduce_motion: true,
            hook_calls: 0,
            invalid_view: false,
        });
        runtime.dispatch_command(
            window,
            Command::Click {
                key: "start".into(),
            },
            &mut ctx,
        );
        assert!(state.borrow().animating);
        let frame = frame_after(&mut runtime, window, &mut ctx, Duration::from_millis(16));
        assert_eq!(frame.next_frame, FrameRequest::Wait);
        assert_eq!(state.borrow().value, 1.0);
        assert!(!state.borrow().animating);
        assert!(state.borrow().last_timing.unwrap().reduce_motion);

        let zero_state = Rc::new(RefCell::new(ProbeState::new()));
        let (mut zero_runtime, zero_window, mut zero_ctx) = window_runtime(ProbeApp {
            state: Rc::clone(&zero_state),
            reduce_motion: false,
            hook_calls: 0,
            invalid_view: false,
        });
        zero_runtime.dispatch_command(
            zero_window,
            Command::Click {
                key: "start-zero".into(),
            },
            &mut zero_ctx,
        );
        assert!(!zero_state.borrow().animating);
        assert_eq!(zero_state.borrow().value, 1.0);
        let frame = frame_after(
            &mut zero_runtime,
            zero_window,
            &mut zero_ctx,
            Duration::from_millis(16),
        );
        assert_eq!(frame.next_frame, FrameRequest::Wait);
    }

    #[test]
    fn hook_reconcile_error_returns_wait_without_follow_up() {
        let state = Rc::new(RefCell::new(ProbeState::new()));
        let (mut runtime, window, mut ctx) = window_runtime(ProbeApp {
            state,
            reduce_motion: false,
            hook_calls: 0,
            invalid_view: true,
        });
        let frame = frame_after(&mut runtime, window, &mut ctx, Duration::from_millis(16));
        assert_eq!(frame.next_frame, FrameRequest::Wait);
    }

    struct ScrollProbeApp;

    impl WindowApp for ScrollProbeApp {
        fn view(&mut self, _window: WindowId, _ctx: &mut AppContext) -> View {
            let rows = (0..12)
                .map(|index| {
                    View::text(format!("scroll-probe-row-{index}"), "Row", 14.0).with_layout(
                        Layout {
                            width: Some(400.0),
                            height: Some(40.0),
                            ..Layout::default()
                        },
                    )
                })
                .collect::<Vec<_>>();
            View::new("scroll-probe-scroll", Widget::Scroll)
                .with_layout(Layout {
                    width: Some(400.0),
                    height: Some(200.0),
                    ..Layout::default()
                })
                .with_children([View::group("scroll-probe-content", rows)])
        }

        fn update(
            &mut self,
            window: WindowId,
            command: Command,
            ctx: &mut AppContext,
        ) -> Result<Option<View>, UiError> {
            match command {
                Command::Click { key } if key == "scroll-probe-top" => {
                    ctx.scroll_to_top(window, "scroll-probe-scroll");
                }
                Command::Click { key } if key == "scroll-probe-reveal" => {
                    ctx.reveal_in_scroll(window, "scroll-probe-scroll", "scroll-probe-row-4", 8.0);
                }
                _ => {}
            }
            Ok(None)
        }
    }

    #[test]
    fn programmatic_scroll_requests_reveal_and_return_to_top() {
        let mut runtime = WindowRuntime::<_> {
            app: ScrollProbeApp,
            windows: HashMap::new(),
        };
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        runtime.ensure_window(window, None, &mut ctx);
        let _ = runtime.frame(window, 800, 600, 1.0, &mut ctx);
        let (offset, max) = runtime.windows[&window]
            .surface
            .scroll_metrics("scroll-probe-scroll")
            .expect("scroll container mounted");
        assert_eq!(offset, 0.0);
        assert!(max > 152.0);

        runtime.dispatch_command(
            window,
            Command::Click {
                key: "scroll-probe-reveal".into(),
            },
            &mut ctx,
        );
        let (offset, _) = runtime.windows[&window]
            .surface
            .scroll_metrics("scroll-probe-scroll")
            .unwrap();
        assert!((offset - 152.0).abs() < 0.5, "revealed offset {offset}");
        let _ = runtime.frame(window, 800, 600, 1.0, &mut ctx);
        let row_y = runtime.windows[&window]
            .snapshot
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .find(|node| node.key == "scroll-probe-row-4")
            .map(|node| node.bounds.y)
            .unwrap();
        assert!((row_y - 8.0).abs() < 0.5, "revealed row y {row_y}");

        runtime.dispatch_command(
            window,
            Command::Click {
                key: "scroll-probe-top".into(),
            },
            &mut ctx,
        );
        let (offset, _) = runtime.windows[&window]
            .surface
            .scroll_metrics("scroll-probe-scroll")
            .unwrap();
        assert_eq!(offset, 0.0);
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

    struct OverlayProbeApp {
        observed: Rc<RefCell<Option<Observed>>>,
    }

    impl WindowApp for OverlayProbeApp {
        fn view(&mut self, _window: WindowId, _ctx: &mut AppContext) -> View {
            View::group(
                "window-overlay-root",
                [
                    View::text("window-overlay-label", "base", 14.0).with_layout(Layout {
                        width: Some(80.0),
                        height: Some(24.0),
                        ..Layout::default()
                    }),
                ],
            )
        }

        fn paint_overlay(&mut self, window: WindowId, overlay: FrameOverlay<'_>) {
            *self.observed.borrow_mut() = Some(Observed {
                window,
                viewport: overlay.viewport,
                scale: overlay.scale_factor,
                timing: overlay.timing,
                root_key: overlay.snapshot.nodes.first().map(|node| node.key.clone()),
                label_size: overlay
                    .snapshot
                    .nodes
                    .iter()
                    .find(|node| node.key == "window-overlay-label")
                    .map(|node| (node.bounds.width, node.bounds.height)),
            });
            overlay.scene.fill_rect(
                Rect::new(0.0, 0.0, 100.0, 40.0),
                0.0,
                Color::rgb(200, 10, 20),
            );
        }
    }

    #[test]
    fn window_app_overlay_runs_after_present_and_mutates_scene() {
        let observed = Rc::new(RefCell::new(None));
        let mut runtime = WindowRuntime::<_> {
            app: OverlayProbeApp {
                observed: Rc::clone(&observed),
            },
            windows: HashMap::new(),
        };
        let mut ctx = AppContext::default();
        let window = WindowId(1);
        runtime.ensure_window(window, None, &mut ctx);
        runtime.windows.get_mut(&window).unwrap().last_frame = Instant::now()
            .checked_sub(Duration::from_millis(16))
            .unwrap();
        let frame = runtime.frame(window, 800, 600, 2.0, &mut ctx);

        let observed = observed.borrow().clone().expect("overlay ran");
        assert_eq!(observed.window, window);
        assert_eq!(observed.viewport, Size::new(400.0, 300.0));
        assert_eq!(observed.scale, 2.0);
        assert!(!observed.timing.reduce_motion);
        assert!(observed.timing.elapsed > Duration::ZERO);
        assert_eq!(observed.root_key.as_deref(), Some("window-overlay-root"));
        assert_eq!(observed.label_size, Some((80.0, 24.0)));

        let _ = frame;
    }
}
