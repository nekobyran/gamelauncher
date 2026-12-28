//! Shared native window contract. Specialize on the supplied application at
//! link time so a normal view never constructs demo pages or their controllers.
use super::*;
use crate::gallery::Presented;
use ui_core::{UiError, UiTree, View};
use ui_material3::{AppSwitchMotion, Theme, ThemeConfig};
use ui_render::CpuRenderer;

// Recipe builds can restrict the default. Rust callers select a mask per app.
#[cfg(all(feature = "app-pack", not(feature = "extensions")))]
pub(super) const DEFAULT_WIDGETS: u32 = match option_env!("MUST_YOU_NATIVE_WIDGETS") {
    Some(value) => match u32::from_str_radix(value, 16) {
        Ok(mask) => mask,
        Err(_) => panic!("invalid native widget mask"),
    },
    None => u32::MAX,
};
#[cfg(not(all(feature = "app-pack", not(feature = "extensions"))))]
pub(super) const DEFAULT_WIDGETS: u32 = u32::MAX;

type Outcome = Result<Effect, GalleryError>;

pub(super) trait Content: 'static {
    fn release_idle_resources(&mut self);
    fn gallery(&mut self) -> Option<&mut Gallery>;
    fn theme(&self) -> ThemeConfig;
    fn viewport(&mut self, size: Size, touch: bool, scale: f64);
    fn set_pointer_device(&mut self, device: PointerDevice);
    fn prevents_vertical_touch_scroll(&self) -> bool;
    fn input(&mut self, event: Input) -> Outcome;
    fn dispatch(&mut self, command: Command) -> Outcome;
    fn focus(&mut self, key: &str) -> Result<(), GalleryError>;
    fn scroll(&mut self, key: &str, delta: f32) -> Result<(), GalleryError>;
    fn click(&mut self, key: &str) -> Outcome;
    fn type_text(&mut self, key: &str, text: &str) -> Outcome;
    fn key(&mut self, key: KeyInput, shift: bool, shortcut: bool) -> Outcome {
        self.input(Input::Key {
            key,
            shift,
            shortcut,
        })
    }
    fn present_with_wall_time(
        &mut self,
        elapsed: Duration,
        wall: Duration,
        interval: Duration,
    ) -> Result<Presented, UiError>;
    fn advance_frame(
        &mut self,
        _timing: FrameTiming,
        _ctx: &mut AppContext,
    ) -> Result<FrameRequest, UiError> {
        Ok(FrameRequest::Wait)
    }
    fn paint_overlay(&mut self, _overlay: FrameOverlay<'_>) {}
}

impl Content for Gallery {
    fn release_idle_resources(&mut self) {
        Gallery::release_idle_resources(self);
    }
    fn gallery(&mut self) -> Option<&mut Gallery> {
        Some(self)
    }
    fn theme(&self) -> ThemeConfig {
        self.settings().theme
    }
    fn viewport(&mut self, size: Size, touch: bool, scale: f64) {
        self.set_viewport(size, touch);
        self.set_size_metrics(
            ui_flutterdesign::consistent_size::AppConsistentSize::new(scale)
                .expect("the native window provides a positive scale factor"),
        );
    }
    fn set_pointer_device(&mut self, device: PointerDevice) {
        Gallery::set_pointer_device(self, device);
    }
    fn prevents_vertical_touch_scroll(&self) -> bool {
        Gallery::prevents_vertical_touch_scroll(self)
    }
    fn input(&mut self, event: Input) -> Outcome {
        Gallery::input(self, event)
    }
    fn dispatch(&mut self, command: Command) -> Outcome {
        Gallery::dispatch(self, command)
    }
    fn focus(&mut self, key: &str) -> Result<(), GalleryError> {
        Gallery::focus(self, key)
    }
    fn scroll(&mut self, key: &str, delta: f32) -> Result<(), GalleryError> {
        Gallery::scroll(self, key, delta)
    }
    fn click(&mut self, key: &str) -> Outcome {
        Gallery::click(self, key)
    }
    fn type_text(&mut self, key: &str, text: &str) -> Outcome {
        Gallery::type_text(self, key, text)
    }
    fn key(&mut self, key: KeyInput, shift: bool, shortcut: bool) -> Outcome {
        Gallery::key(self, key, shift, shortcut)
    }
    fn present_with_wall_time(
        &mut self,
        elapsed: Duration,
        wall: Duration,
        interval: Duration,
    ) -> Result<Presented, UiError> {
        Gallery::present_with_wall_time(self, elapsed, wall, interval)
    }
}

pub(super) struct ViewSurface<const WIDGETS: u32> {
    tree: UiTree,
    text: CpuRenderer,
    config: ThemeConfig,
    theme: Theme,
    size: Size,
    frame_id: u64,
    switches: AppSwitchMotion,
    #[cfg(feature = "native-html")]
    image_painter: Option<Box<dyn Fn(&mut Scene, &ui_core::NodeSnapshot) -> bool>>,
    clipboard: String,
}

impl<const WIDGETS: u32> ViewSurface<WIDGETS> {
    pub(super) fn new(config: ThemeConfig) -> Self {
        let theme = Theme::new(config);
        let mut tree = UiTree::default();
        tree.set_scrollbar_reduced_motion(config.reduce_motion);
        let text = CpuRenderer::new();
        #[cfg(windows)]
        let text = text.with_windows_ui_fonts();
        Self {
            tree,
            text,
            config,
            theme,
            size: Size::new(0.0, 0.0),
            frame_id: 0,
            switches: AppSwitchMotion::default(),
            clipboard: String::new(),
            #[cfg(feature = "native-html")]
            image_painter: None,
        }
    }

    pub(super) fn reconcile(&mut self, view: View) -> Result<(), UiError> {
        #[cfg(feature = "app-pack")]
        let view = {
            let mut root = view;
            if let Some(profile) = crate::app_pack::current() {
                profile.apply(&mut root);
            }
            root
        };
        self.tree.reconcile_selected(view, WIDGETS)
    }

    #[cfg(feature = "native-html")]
    pub(super) fn set_image_painter(
        &mut self,
        paint: impl Fn(&mut Scene, &ui_core::NodeSnapshot) -> bool + 'static,
    ) {
        self.image_painter = Some(Box::new(paint));
    }

    pub(super) fn set_theme(&mut self, config: ThemeConfig) {
        if self.config == config {
            return;
        }
        self.config = config;
        self.theme = Theme::new(config);
        self.tree.set_scrollbar_reduced_motion(config.reduce_motion);
    }

    pub(super) fn theme(&self) -> ThemeConfig {
        self.theme.config
    }

    pub(super) fn release_idle_resources(&mut self) {
        self.tree.release_idle_resources();
        self.text.release_idle_resources();
    }

    pub(super) fn viewport(&mut self, size: Size, touch: bool, scale: f64) {
        self.size = size;
        self.theme.config.density = self.config.density.effective(touch);
        self.theme.device_pixel_ratio = scale;
        self.tree.set_scrollbar_profile(
            if cfg!(any(
                target_os = "windows",
                target_os = "linux",
                target_os = "macos"
            )) {
                ui_core::ScrollbarProfile::FlutterDesktopReference
            } else {
                ui_core::ScrollbarProfile::None
            },
        );
    }

    pub(super) fn set_pointer_device(&mut self, device: PointerDevice) {
        self.tree.set_pointer_device(device);
    }

    pub(super) fn prevents_vertical_touch_scroll(&self) -> bool {
        self.tree.is_dragging_switch() || self.tree.is_dragging_scrollbar()
    }

    /// Scroll a mounted container to an absolute logical offset.
    pub(super) fn scroll_to_offset(&mut self, key: &str, offset: f32) -> bool {
        let Some((current, _)) = self.tree.scroll_metrics(key) else {
            return false;
        };
        self.tree.scroll_node(key, offset - current).is_ok()
    }

    /// Current and maximum scroll offsets of a mounted container.
    #[cfg(test)]
    pub(super) fn scroll_metrics(&self, key: &str) -> Option<(f32, f32)> {
        self.tree.scroll_metrics(key)
    }

    /// Scroll a mounted container so `key` sits at its top edge plus `padding`.
    pub(super) fn reveal_in_scroll(&mut self, scroll_key: &str, key: &str, padding: f32) -> bool {
        let Some((current, max_scroll)) = self.tree.scroll_metrics(scroll_key) else {
            return false;
        };
        let (Some((_, target_y)), Some((_, viewport_y))) = (
            self.tree.logical_origin(key),
            self.tree.logical_origin(scroll_key),
        ) else {
            return false;
        };
        let wanted =
            (target_y as f32 - viewport_y as f32 + current - padding).clamp(0.0, max_scroll);
        self.tree.scroll_node(scroll_key, wanted - current).is_ok()
    }

    pub(super) fn input(&mut self, event: Input) -> Option<Command> {
        self.tree.input(event)
    }

    pub(super) fn clipboard_input(&mut self, command: &Command) -> Option<Input> {
        match command {
            Command::Copy { text } | Command::Cut { text, .. } => {
                self.clipboard.clone_from(text);
                None
            }
            Command::Paste => Some(Input::Text(self.clipboard.clone())),
            _ => None,
        }
    }

    pub(super) fn focus(&mut self, key: &str) -> Result<(), UiError> {
        self.tree.focus(key)
    }

    pub(super) fn action_click(&mut self, key: &str) -> Result<Option<Command>, UiError> {
        self.tree.action_click(key)
    }

    pub(super) fn action_text(
        &mut self,
        key: &str,
        text: &str,
    ) -> Result<Option<Command>, UiError> {
        self.tree.action_text(key, text)
    }

    pub(super) fn accessibility_command(
        &mut self,
        snapshot: &Snapshot,
        node_id: u64,
        action: SemanticAction,
    ) -> Result<Option<Command>, UiError> {
        let Some(node) = snapshot.nodes.iter().find(|node| node.id.0 == node_id) else {
            return Ok(None);
        };
        let key = node.key.clone();
        match action {
            SemanticAction::Focus => {
                self.tree.focus(&key)?;
                Ok(None)
            }
            SemanticAction::Click => self.tree.action_click(&key),
            action @ (SemanticAction::Expand | SemanticAction::Collapse) => {
                if node.semantic_expanded == Some(matches!(action, SemanticAction::Collapse)) {
                    self.tree.action_click(&key)
                } else {
                    Ok(None)
                }
            }
            SemanticAction::SetText(text) => {
                self.tree.focus(&key)?;
                let _ = self.tree.input(Input::Key {
                    key: KeyInput::A,
                    shift: false,
                    shortcut: true,
                });
                if text.is_empty() {
                    let _ = self.tree.input(Input::Key {
                        key: KeyInput::Delete,
                        shift: false,
                        shortcut: false,
                    });
                    Ok(None)
                } else {
                    self.tree.action_text(&key, &text)
                }
            }
            SemanticAction::SetNumber(value) => {
                if let Widget::Slider { min, max, .. } = node.widget {
                    let value = (value as f32).clamp(min, max);
                    Ok(Some(Command::ChangeNumber { key, value }))
                } else {
                    Ok(None)
                }
            }
            action @ (SemanticAction::Increment | SemanticAction::Decrement) => {
                if matches!(node.widget, Widget::Scroll) {
                    self.tree
                        .scroll_node(&key, super::accessibility_scroll_delta(node, &action))?;
                    return Ok(None);
                }
                self.tree.focus(&key)?;
                let key = node.range_adjustment_key(matches!(action, SemanticAction::Increment));
                Ok(self.tree.input(Input::Key {
                    key,
                    shift: false,
                    shortcut: false,
                }))
            }
        }
    }

    pub(super) fn present(
        &mut self,
        elapsed: Duration,
        wall: Duration,
        interval: Duration,
    ) -> Result<Presented, UiError> {
        let reduced = self.theme.config.reduce_motion;
        self.tree.advance_with_motion_preference(elapsed, reduced);
        self.tree.advance_scrollbars(wall);
        self.tree
            .layout_styled(self.size, |text, size, width, format| {
                ui_material3::measure_styled(&mut self.text, &self.theme, text, size, width, format)
            })?;
        self.frame_id += 1;
        let tree = self.tree.snapshot(self.frame_id);
        let switches = ui_core::WidgetKind::AppSwitch.included(WIDGETS)
            && self.switches.update_nodes(&tree.nodes, elapsed, reduced);
        let active = !reduced
            && (switches
                || self.tree.has_animated_button_hover()
                || self.tree.has_animated_button_shape()
                || tree.nodes.iter().any(|node| {
                    node.animation_ms.is_some() && node.bounds.intersection(node.clip).visible()
                }));
        let scene = ui_material3::paint_selected::<WIDGETS>(
            &tree,
            &self.theme,
            &mut self.text,
            |scene, node, theme, font| {
                #[cfg(feature = "native-html")]
                if self
                    .image_painter
                    .as_ref()
                    .is_some_and(|paint| paint(scene, node))
                {
                    return true;
                }
                if !ui_core::WidgetKind::AppSwitch.included(WIDGETS)
                    || !matches!(node.widget, Widget::AppSwitch { .. })
                {
                    return false;
                }
                self.switches.paint_control(scene, node, theme, font);
                true
            },
        );
        // The host measures and paints with the same Segoe UI and YaHei UI
        // families used by FlutterDesign's Windows desktop theme.
        #[cfg(windows)]
        let scene = scene.with_windows_ui_fonts();
        let next_frame = [
            active.then_some(interval),
            self.tree.scrollbar_next_frame_in(interval),
        ]
        .into_iter()
        .flatten()
        .min();
        Ok(Presented {
            scene,
            tree,
            next_frame,
        })
    }
}

/// Application-owned state. Return a new root when the command changes the
/// interface. Stable keys retain focus, edit selection and scroll offsets.
pub struct ViewApp<const WIDGETS: u32 = DEFAULT_WIDGETS> {
    surface: ViewSurface<WIDGETS>,
    update: Box<dyn FnMut(Command) -> Option<View>>,
    frame_hook: Option<Box<dyn FnMut(FrameTiming, &mut AppContext) -> FrameStep>>,
    frame_overlay: Option<Box<dyn for<'a> FnMut(FrameOverlay<'a>)>>,
}

impl ViewApp {
    pub fn new(
        view: View,
        update: impl FnMut(Command) -> Option<View> + 'static,
    ) -> Result<Self, UiError> {
        Self::selected::<DEFAULT_WIDGETS>(view, update)
    }

    /// Specialize the painter for all widgets reachable over the app's lifetime.
    /// Build the mask with `WidgetKind::mask`. An unsupported initial view or
    /// update fails validation before the mounted tree can be changed.
    pub fn selected<const WIDGETS: u32>(
        view: View,
        update: impl FnMut(Command) -> Option<View> + 'static,
    ) -> Result<ViewApp<WIDGETS>, UiError> {
        let mut surface = ViewSurface::<WIDGETS>::new(ThemeConfig::default());
        surface.reconcile(view)?;
        Ok(ViewApp {
            surface,
            update: Box::new(update),
            frame_hook: None,
            frame_overlay: None,
        })
    }
}

impl<const WIDGETS: u32> ViewApp<WIDGETS> {
    /// Install an external animation frame hook. The hook runs once per frame
    /// before the surface presents, may advance application-owned controllers,
    /// and may return a rebuilt root view plus the next frame request needed by
    /// those controllers. Existing `ViewApp` users keep the empty default.
    pub fn with_frame_hook(
        mut self,
        hook: impl FnMut(FrameTiming, &mut AppContext) -> FrameStep + 'static,
    ) -> Self {
        self.frame_hook = Some(Box::new(hook));
        self
    }

    /// Install a custom overlay painter for each presented frame. It runs
    /// after the retained view has been laid out and painted, and may append
    /// drawing commands to the presented scene before the host submits it.
    /// Existing `ViewApp` users keep the empty default. This hook paints only;
    /// interactive overlay controls need corresponding retained hit targets or
    /// an application event route.
    pub fn with_frame_overlay(
        mut self,
        overlay: impl for<'a> FnMut(FrameOverlay<'a>) + 'static,
    ) -> Self {
        self.frame_overlay = Some(Box::new(overlay));
        self
    }

    #[cfg(feature = "native-html")]
    pub fn with_image_painter(
        mut self,
        paint: impl Fn(&mut Scene, &ui_core::NodeSnapshot) -> bool + 'static,
    ) -> Self {
        self.surface.set_image_painter(paint);
        self
    }

    pub fn with_theme(mut self, config: ThemeConfig) -> Self {
        self.surface.set_theme(config);
        self
    }

    pub fn run(self, options: RunOptions) -> Result<(), ui_platform::PlatformError> {
        super::run_content(self, options)
    }

    pub fn into_app(self) -> impl App + 'static {
        super::make_app(self)
    }

    fn handle(&mut self, command: Option<Command>) -> Outcome {
        match command {
            Some(command) => self.dispatch(command),
            None => Ok(Effect::None),
        }
    }
}

impl<const WIDGETS: u32> Content for ViewApp<WIDGETS> {
    fn release_idle_resources(&mut self) {
        self.surface.release_idle_resources();
    }
    fn gallery(&mut self) -> Option<&mut Gallery> {
        None
    }
    fn theme(&self) -> ThemeConfig {
        self.surface.theme()
    }
    fn viewport(&mut self, size: Size, touch: bool, scale: f64) {
        self.surface.viewport(size, touch, scale);
    }
    fn set_pointer_device(&mut self, device: PointerDevice) {
        self.surface.set_pointer_device(device);
    }
    fn prevents_vertical_touch_scroll(&self) -> bool {
        self.surface.prevents_vertical_touch_scroll()
    }
    fn input(&mut self, event: Input) -> Outcome {
        let command = self.surface.input(event);
        self.handle(command)
    }
    fn dispatch(&mut self, command: Command) -> Outcome {
        if let Some(input) = self.surface.clipboard_input(&command) {
            return self.input(input);
        }
        if let Some(view) = (self.update)(command) {
            self.surface.reconcile(view)?;
        }
        Ok(Effect::None)
    }
    fn focus(&mut self, key: &str) -> Result<(), GalleryError> {
        Ok(self.surface.focus(key)?)
    }
    fn scroll(&mut self, key: &str, delta: f32) -> Result<(), GalleryError> {
        Ok(self.surface.tree.scroll_node(key, delta)?)
    }
    fn click(&mut self, key: &str) -> Outcome {
        let command = self.surface.action_click(key)?;
        self.handle(command)
    }
    fn type_text(&mut self, key: &str, text: &str) -> Outcome {
        let command = self.surface.action_text(key, text)?;
        self.handle(command)
    }
    fn present_with_wall_time(
        &mut self,
        elapsed: Duration,
        wall: Duration,
        interval: Duration,
    ) -> Result<Presented, UiError> {
        self.surface.present(elapsed, wall, interval)
    }
    fn advance_frame(
        &mut self,
        timing: FrameTiming,
        ctx: &mut AppContext,
    ) -> Result<FrameRequest, UiError> {
        let Some(hook) = self.frame_hook.as_mut() else {
            return Ok(FrameRequest::Wait);
        };
        let FrameStep { view, next_frame } = hook(timing, ctx);
        if let Some(view) = view {
            self.surface.reconcile(view)?;
        }
        Ok(next_frame)
    }
    fn paint_overlay(&mut self, overlay: FrameOverlay<'_>) {
        if let Some(paint) = self.frame_overlay.as_mut() {
            paint(overlay);
        }
    }
}
