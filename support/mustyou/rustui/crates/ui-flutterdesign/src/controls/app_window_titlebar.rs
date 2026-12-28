//! Reusable Material-styled, self-drawn window title bar.
//!
//! The controller composes the existing [`WindowChrome`] hit-testing, resize
//! borders, caption glyphs, active caption animation and system-menu behavior
//! with an application identity mark, a document title and keyboard focus.
//!
//! `ui-flutterdesign` intentionally has no dependency on `ui-platform`.
//! Pointer and keyboard methods therefore return the shared
//! [`WindowChromeAction`] model. A host forwards those actions to
//! `Context::window_chrome_command` with this one-to-one mapping:
//!
//! | `WindowChromeAction` | `ui_platform::window_chrome::WindowChromeCommand` |
//! | --- | --- |
//! | `Minimize` | `Minimize` |
//! | `ToggleMaximize` | `ToggleMaximize` (or `Maximize` / `Restore` from state) |
//! | `Close` | `Close` |
//! | `BeginDrag` | `BeginDrag` |
//! | `BeginResize(edge)` | `BeginResize(edge)` |
//! | `ShowSystemMenu { position }` | `ShowSystemMenu { x, y }` |
//!
//! On Windows, hosts using native non-client hit testing keep calling
//! [`AppWindowTitleBar::set_native_state`] with caption hover/press/maximized
//! feedback. Fallback pointer hosts call the `pointer_*` methods below. The
//! appearance follows Material state layers and focus rings while retaining
//! Windows resize and caption semantics.

use std::time::Duration;

use ui_core::{ButtonStyle, Direction, KeyInput, Layout, TextFormat, TextOverflow, View};
use ui_render::{Color, Point, Rect, Scene, TextStyle};

use super::geometry::{StyledTextMeasure, centered_styled_text, ellipsize_styled};
use crate::theme::AppDesktopDensity;
use crate::window_shell::CaptionEffect;
use crate::window_shell::{
    CaptionButton, CaptionVisualState, ChromePointerButton, ResizeEdge,
    WINDOWS_CAPTION_BUTTON_WIDTH, WINDOWS_TITLE_BAR_HEIGHT, WindowChrome, WindowChromeAction,
    WindowChromeColors, WindowChromeHit,
};

/// Height of the reusable title bar in logical pixels. Matches the existing
/// Windows caption inset and [`WindowChrome`] geometry.
pub const APP_WINDOW_TITLEBAR_HEIGHT: f64 = WINDOWS_TITLE_BAR_HEIGHT;
/// Width reserved for the leading application identity control.
pub const APP_WINDOW_TITLEBAR_BRAND_WIDTH: f64 = 40.0;
/// Edge length of the leading rounded-square application mark.
pub const APP_WINDOW_TITLEBAR_MARK_SIZE: f64 = 18.0;
/// Gap between the application mark region and the visible document title.
pub const APP_WINDOW_TITLEBAR_TITLE_INSET: f64 = 4.0;
/// Gap between the title's clip edge and the minimize caption button.
pub const APP_WINDOW_TITLEBAR_TITLE_END_GAP: f64 = 12.0;

/// Semantic key of the leading application/system-menu button.
pub const APP_WINDOW_TITLEBAR_APP_MENU_KEY: &str = "app-window-titlebar:app-menu";
/// Semantic key of the visible document title.
pub const APP_WINDOW_TITLEBAR_TITLE_KEY: &str = "app-window-titlebar:title";
/// Semantic key of the full accessibility overlay group.
pub const APP_WINDOW_TITLEBAR_ACCESSIBILITY_KEY: &str = "app-window-titlebar:accessibility";

/// Interactive targets exposed by the title bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppWindowTitleBarControl {
    /// Leading application identity mark opening the native system menu.
    AppMenu,
    Minimize,
    /// Maximize when restored, or restore when the window is maximized.
    Maximize,
    Close,
}

impl AppWindowTitleBarControl {
    /// Stable key for command routing and semantic focus matching.
    pub const fn key(self) -> &'static str {
        match self {
            Self::AppMenu => APP_WINDOW_TITLEBAR_APP_MENU_KEY,
            Self::Minimize => WindowChrome::MINIMIZE_KEY,
            Self::Maximize => WindowChrome::MAXIMIZE_KEY,
            Self::Close => WindowChrome::CLOSE_KEY,
        }
    }

    const fn caption(self) -> Option<CaptionButton> {
        match self {
            Self::AppMenu => None,
            Self::Minimize => Some(CaptionButton::Minimize),
            Self::Maximize => Some(CaptionButton::Maximize),
            Self::Close => Some(CaptionButton::Close),
        }
    }
}

/// Logical hit regions. Resize borders retain priority over the brand button
/// and caption buttons when the window is not maximized.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppWindowTitleBarHit {
    AppMenu,
    Caption(CaptionButton),
    Resize(ResizeEdge),
    TitleBar,
    Client,
}

/// Keyboard result for a focused title-bar control.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AppWindowTitleBarKeyResult {
    /// The title bar updated focus or handled traversal internally.
    Consumed,
    /// Tab moved past an edge. The host should continue focus traversal into
    /// the content tree in the shown direction.
    ReleaseFocus { backwards: bool },
    /// An Enter/Space activation produced a window-chrome command.
    Action(WindowChromeAction),
}

/// Material color inputs for the title bar. Caption button hover/press and
/// focus layers are derived with Material state-layer opacities.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppWindowTitleBarColors {
    pub surface: Color,
    pub on_surface: Color,
    pub on_surface_variant: Color,
    pub primary: Color,
    pub on_primary: Color,
    pub focus: Color,
    pub close_hover: Color,
    pub close_pressed: Color,
    pub close_foreground: Color,
}

impl AppWindowTitleBarColors {
    pub fn new(
        surface: Color,
        on_surface: Color,
        on_surface_variant: Color,
        primary: Color,
        on_primary: Color,
        focus: Color,
    ) -> Self {
        Self {
            surface,
            on_surface,
            on_surface_variant,
            primary,
            on_primary,
            focus,
            close_hover: Color::rgb(232, 17, 35),
            close_pressed: Color::rgb(197, 15, 31),
            close_foreground: Color::rgb(255, 255, 255),
        }
    }

    fn caption_colors(self) -> WindowChromeColors {
        WindowChromeColors {
            foreground: self.on_surface_variant,
            on_surface: self.on_surface,
            close_hover: self.close_hover,
            close_pressed: self.close_pressed,
            close_foreground: self.close_foreground,
        }
    }
}

/// Stateful, reusable custom title-bar controller.
///
/// Painting is caller driven so the same state works in the native host,
/// Web Canvas hosts and headless tests. Geometry and input are in logical
/// pixels. The host owns maximized state updates through
/// [`Self::set_maximized`] / [`Self::set_native_state`].
pub struct AppWindowTitleBar {
    chrome: WindowChrome,
    app_name: Option<String>,
    monogram: Option<String>,
    show_app_menu: bool,
    focused: Option<AppWindowTitleBarControl>,
    app_hovered: bool,
    app_pressed: bool,
    app_hover: CaptionEffect,
    app_press: CaptionEffect,
}

impl AppWindowTitleBar {
    /// Creates a title bar with the given visible document title. By default
    /// the application name is the title and the mark uses its first
    /// character.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            chrome: WindowChrome::new(title),
            app_name: None,
            monogram: None,
            show_app_menu: true,
            focused: None,
            app_hovered: false,
            app_pressed: false,
            app_hover: CaptionEffect::new(),
            app_press: CaptionEffect::new(),
        }
    }

    /// Sets the application identity shown by the title-bar button and read
    /// before the window title in accessibility labels.
    pub fn with_app_name(mut self, app_name: impl Into<String>) -> Self {
        self.app_name = Some(app_name.into());
        self
    }

    /// Overrides the single-glyph/letter mark painted inside the rounded
    /// application badge. The default is the first character of the app name.
    pub fn with_monogram(mut self, monogram: impl Into<String>) -> Self {
        self.monogram = Some(monogram.into());
        self
    }

    /// Enables or disables the leading system-menu button. The mark and title
    /// remain visible when disabled; only the interactive target is removed.
    pub fn with_app_menu(mut self, show: bool) -> Self {
        self.show_app_menu = show;
        if !show {
            self.focused = self
                .focused
                .filter(|c| *c != AppWindowTitleBarControl::AppMenu);
            self.app_hovered = false;
            self.app_pressed = false;
        }
        self
    }

    pub fn title(&self) -> &str {
        &self.chrome.title
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        self.chrome.title = title.into();
    }

    pub fn app_name(&self) -> &str {
        self.app_name.as_deref().unwrap_or(&self.chrome.title)
    }

    /// The visible application mark. Empty monograms draw the badge without a
    /// glyph, allowing callers to treat it as a plain application-color mark.
    pub fn monogram(&self) -> String {
        if let Some(monogram) = &self.monogram {
            return monogram.clone();
        }
        let name = self.app_name().trim();
        let first = name
            .chars()
            .next()
            .map(|ch| ch.to_uppercase().collect::<String>())
            .unwrap_or_else(|| "M".to_owned());
        first
    }

    pub fn is_maximized(&self) -> bool {
        self.chrome.state().maximized
    }

    pub fn set_maximized(&mut self, maximized: bool) {
        let mut state = self.chrome.state();
        state.maximized = maximized;
        self.chrome.set_native_state(state);
    }

    /// Synchronizes native caption hover/press/maximized feedback, matching the
    /// existing `AppEvent::WindowChromeState` integration.
    pub fn set_native_state(&mut self, state: CaptionVisualState) {
        self.chrome.set_native_state(state);
    }

    pub fn caption_state(&self) -> CaptionVisualState {
        self.chrome.state()
    }

    /// Screen-reader group name for the complete title bar.
    pub fn accessibility_label(&self) -> String {
        let app = self.app_name().trim();
        let title = self.title().trim();
        if app.is_empty() || app == title {
            return self.chrome.semantic_label();
        }
        format!("{app}：{} 窗口标题栏", self.chrome.title)
    }

    pub fn control_label(&self, control: AppWindowTitleBarControl) -> String {
        match control {
            AppWindowTitleBarControl::AppMenu => format!("{} 系统菜单", self.app_name()),
            AppWindowTitleBarControl::Minimize => "最小化".into(),
            AppWindowTitleBarControl::Maximize if self.is_maximized() => "还原".into(),
            AppWindowTitleBarControl::Maximize => "最大化".into(),
            AppWindowTitleBarControl::Close => "关闭".into(),
        }
    }

    /// Interactive title-bar targets in traversal order.
    pub fn focusable_controls(&self) -> Vec<AppWindowTitleBarControl> {
        let mut controls = Vec::with_capacity(4);
        if self.show_app_menu {
            controls.push(AppWindowTitleBarControl::AppMenu);
        }
        controls.extend([
            AppWindowTitleBarControl::Minimize,
            AppWindowTitleBarControl::Maximize,
            AppWindowTitleBarControl::Close,
        ]);
        controls
    }

    fn control_enabled(&self, control: AppWindowTitleBarControl) -> bool {
        self.show_app_menu || control != AppWindowTitleBarControl::AppMenu
    }

    /// Bounds of the complete title-bar surface.
    pub fn bounds(viewport: Rect) -> Rect {
        WindowChrome::titlebar_bounds(viewport)
    }

    /// Bounds reserved for the leading application identity button.
    pub fn app_button_bounds(viewport: Rect) -> Rect {
        let bar = Self::bounds(viewport);
        Rect::new(
            bar.x0,
            bar.y0,
            (bar.x0 + APP_WINDOW_TITLEBAR_BRAND_WIDTH).min(bar.x1),
            bar.y1,
        )
    }

    /// Bounds of the painted rounded-square application mark.
    pub fn app_mark_bounds(viewport: Rect) -> Rect {
        let button = Self::app_button_bounds(viewport);
        let width = APP_WINDOW_TITLEBAR_MARK_SIZE.min(button.width()).max(0.0);
        let height = APP_WINDOW_TITLEBAR_MARK_SIZE.min(button.height()).max(0.0);
        let center = button.center();
        Rect::new(
            center.x - width / 2.0,
            center.y - height / 2.0,
            center.x + width / 2.0,
            center.y + height / 2.0,
        )
    }

    /// Bounds available to the single-line ellipsized title.
    pub fn title_bounds(viewport: Rect) -> Rect {
        let bar = Self::bounds(viewport);
        let left = (bar.x0 + APP_WINDOW_TITLEBAR_BRAND_WIDTH + APP_WINDOW_TITLEBAR_TITLE_INSET)
            .min(bar.x1);
        let first_caption = WindowChrome::caption_bounds(viewport, CaptionButton::Minimize).x0;
        let right = (first_caption - APP_WINDOW_TITLEBAR_TITLE_END_GAP)
            .max(left)
            .min(bar.x1);
        Rect::new(left, bar.y0, right, bar.y1)
    }

    pub fn hit_test(&self, viewport: Rect, point: Point) -> AppWindowTitleBarHit {
        match self.chrome.hit_test(viewport, point) {
            WindowChromeHit::Resize(edge) => AppWindowTitleBarHit::Resize(edge),
            WindowChromeHit::Caption(button) => AppWindowTitleBarHit::Caption(button),
            WindowChromeHit::TitleBar => {
                if self.show_app_menu && contains(Self::app_button_bounds(viewport), point) {
                    AppWindowTitleBarHit::AppMenu
                } else {
                    AppWindowTitleBarHit::TitleBar
                }
            }
            WindowChromeHit::Client => AppWindowTitleBarHit::Client,
        }
    }

    pub fn pointer_move(&mut self, viewport: Rect, point: Point) {
        let app_hit =
            self.show_app_menu && self.hit_test(viewport, point) == AppWindowTitleBarHit::AppMenu;
        self.chrome.pointer_move(viewport, point);
        self.app_hovered = app_hit;
        if !app_hit {
            self.app_pressed = false;
        }
    }

    pub fn pointer_leave(&mut self) {
        self.app_hovered = false;
        self.app_pressed = false;
        self.chrome.pointer_leave();
    }

    pub fn pointer_cancel(&mut self) {
        self.pointer_leave();
    }

    /// Pointer down returns an immediate drag/maximize/system-menu action
    /// where the platform commands start on press. Caption button activation
    /// is returned by [`Self::pointer_up`].
    pub fn pointer_down(
        &mut self,
        viewport: Rect,
        point: Point,
        button: ChromePointerButton,
        at: Duration,
    ) -> Option<WindowChromeAction> {
        let hit = self.hit_test(viewport, point);
        if button == ChromePointerButton::Left {
            self.focused = None;
            if hit == AppWindowTitleBarHit::AppMenu {
                self.chrome.pointer_leave();
                self.app_hovered = true;
                self.app_pressed = true;
                return None;
            }
            self.app_hovered = false;
            self.app_pressed = false;
        } else if hit == AppWindowTitleBarHit::AppMenu {
            return Some(self.app_menu_action(viewport));
        }
        self.chrome.pointer_down(viewport, point, button, at)
    }

    pub fn pointer_up(
        &mut self,
        viewport: Rect,
        point: Point,
        button: ChromePointerButton,
    ) -> Option<WindowChromeAction> {
        if button != ChromePointerButton::Left {
            return None;
        }
        if self.app_pressed {
            self.app_pressed = false;
            self.app_hovered = self.hit_test(viewport, point) == AppWindowTitleBarHit::AppMenu;
            return self.app_hovered.then(|| self.app_menu_action(viewport));
        }
        self.chrome.pointer_up(viewport, point, button)
    }

    /// Routes a semantic `Command::Click { key }` to its window action.
    pub fn action_for_click(&self, key: &str, viewport: Rect) -> Option<WindowChromeAction> {
        if key == APP_WINDOW_TITLEBAR_APP_MENU_KEY {
            return self.show_app_menu.then(|| self.app_menu_action(viewport));
        }
        self.chrome.action_for_key(key)
    }

    pub fn focused_control(&self) -> Option<AppWindowTitleBarControl> {
        self.focused
    }

    /// Focuses an enabled title-bar control, or clears focus with `None`.
    /// Returns whether the focus target changed.
    pub fn focus(&mut self, control: Option<AppWindowTitleBarControl>) -> bool {
        let next = control.filter(|c| self.control_enabled(*c));
        let changed = self.focused != next;
        self.focused = next;
        changed
    }

    /// Moves focus within the title bar. With `wrap == false`, moving past an
    /// edge clears focus and returns `None` so the host can continue traversal.
    pub fn focus_next(&mut self, backwards: bool, wrap: bool) -> Option<AppWindowTitleBarControl> {
        let controls = self.focusable_controls();
        if controls.is_empty() {
            self.focused = None;
            return None;
        }
        let current = self
            .focused
            .and_then(|focused| controls.iter().position(|control| *control == focused));
        let next = match (current, backwards) {
            (None, false) => Some(0),
            (None, true) => Some(controls.len() - 1),
            (Some(0), true) if !wrap => None,
            (Some(index), true) => Some(if index == 0 {
                controls.len() - 1
            } else {
                index - 1
            }),
            (Some(index), false) if index + 1 == controls.len() && !wrap => None,
            (Some(index), false) => Some((index + 1) % controls.len()),
        };
        self.focused = next.map(|index| controls[index]);
        self.focused
    }

    /// Activates the focused control, returning its window action.
    pub fn activate_focused(&self, viewport: Rect) -> Option<WindowChromeAction> {
        self.focused
            .and_then(|control| self.action_for_control(control, viewport))
    }

    /// Keyboard handling for a focused title bar. Returns `None` when the key
    /// does not belong to title-bar interaction.
    pub fn handle_key(
        &mut self,
        viewport: Rect,
        key: KeyInput,
        shift: bool,
    ) -> Option<AppWindowTitleBarKeyResult> {
        let current = self.focused?;
        let controls = self.focusable_controls();
        let index = controls.iter().position(|control| *control == current)?;
        match key {
            KeyInput::Tab => {
                if shift {
                    if index == 0 {
                        self.focused = None;
                        return Some(AppWindowTitleBarKeyResult::ReleaseFocus { backwards: true });
                    }
                    self.focused = Some(controls[index - 1]);
                } else {
                    if index + 1 == controls.len() {
                        self.focused = None;
                        return Some(AppWindowTitleBarKeyResult::ReleaseFocus { backwards: false });
                    }
                    self.focused = Some(controls[index + 1]);
                }
                Some(AppWindowTitleBarKeyResult::Consumed)
            }
            KeyInput::Escape => {
                self.focused = None;
                Some(AppWindowTitleBarKeyResult::Consumed)
            }
            KeyInput::Enter | KeyInput::Space => Some(
                self.action_for_control(current, viewport)
                    .map(AppWindowTitleBarKeyResult::Action)
                    .unwrap_or(AppWindowTitleBarKeyResult::Consumed),
            ),
            KeyInput::Left => {
                let next = if index == 0 {
                    controls.len() - 1
                } else {
                    index - 1
                };
                self.focused = Some(controls[next]);
                Some(AppWindowTitleBarKeyResult::Consumed)
            }
            KeyInput::Right => {
                self.focused = Some(controls[(index + 1) % controls.len()]);
                Some(AppWindowTitleBarKeyResult::Consumed)
            }
            KeyInput::Home => {
                self.focused = Some(controls[0]);
                Some(AppWindowTitleBarKeyResult::Consumed)
            }
            KeyInput::End => {
                self.focused = Some(controls[controls.len() - 1]);
                Some(AppWindowTitleBarKeyResult::Consumed)
            }
            _ => None,
        }
    }

    fn action_for_control(
        &self,
        control: AppWindowTitleBarControl,
        viewport: Rect,
    ) -> Option<WindowChromeAction> {
        match control {
            AppWindowTitleBarControl::AppMenu if self.show_app_menu => {
                Some(self.app_menu_action(viewport))
            }
            AppWindowTitleBarControl::AppMenu => None,
            _ => self.chrome.action_for_key(control.key()),
        }
    }

    fn app_menu_action(&self, viewport: Rect) -> WindowChromeAction {
        let bounds = Self::app_button_bounds(viewport);
        WindowChromeAction::ShowSystemMenu {
            position: Point::new(bounds.x0, bounds.y1),
        }
    }

    /// Whether hover/press or caption transitions still need another frame.
    pub fn needs_frame(&self) -> bool {
        self.chrome.needs_frame()
            || self
                .app_hover
                .needs_frame(self.show_app_menu && self.app_hovered)
            || self
                .app_press
                .needs_frame(self.show_app_menu && self.app_pressed)
    }

    pub fn advance(&mut self, elapsed: Duration, reduced_motion: bool) {
        self.chrome.advance(elapsed, reduced_motion);
        self.app_hover.update(
            self.show_app_menu && self.app_hovered,
            elapsed,
            reduced_motion,
        );
        self.app_press.update(
            self.show_app_menu && self.app_pressed,
            elapsed,
            reduced_motion,
        );
    }

    /// Paints the surface, application badge, title, caption buttons and focus
    /// ring. `measure` must use the same font/styling as `Scene::styled_text`.
    pub fn paint(
        &self,
        scene: &mut Scene,
        viewport: Rect,
        colors: AppWindowTitleBarColors,
        text_scale: f32,
        measure: &mut StyledTextMeasure<'_>,
    ) {
        let bar = Self::bounds(viewport);
        if bar.width() <= 0.0 || bar.height() <= 0.0 {
            return;
        }
        scene.fill_rect(bar, 0.0, colors.surface);
        if bar.height() >= 2.0 {
            scene.fill_rect(
                Rect::new(bar.x0, bar.y1 - 1.0, bar.x1, bar.y1),
                0.0,
                colors.on_surface_variant.with_alpha(0.08),
            );
        }
        self.paint_brand(scene, viewport, colors, text_scale, measure);
        self.paint_title(scene, viewport, colors, text_scale, measure);
        self.chrome.paint(scene, viewport, colors.caption_colors());
        self.paint_focus(scene, viewport, colors);
    }

    fn paint_brand(
        &self,
        scene: &mut Scene,
        viewport: Rect,
        colors: AppWindowTitleBarColors,
        text_scale: f32,
        measure: &mut StyledTextMeasure<'_>,
    ) {
        let button = Self::app_button_bounds(viewport);
        if button.width() < 8.0 || button.height() < 6.0 {
            return;
        }
        let layer = Rect::new(
            button.x0 + 4.0,
            button.y0 + 3.0,
            (button.x1 - 4.0).max(button.x0 + 4.0),
            (button.y1 - 3.0).max(button.y0 + 3.0),
        );
        let alpha = 0.08 * self.app_hover.amount() + 0.04 * self.app_press.amount();
        if layer.width() > 0.0 && layer.height() > 0.0 && alpha > 0.0 {
            scene.fill_rounded_rect(layer, 6.0, colors.on_surface.with_alpha(alpha));
        }

        let mark = Self::app_mark_bounds(viewport);
        if mark.width() <= 0.0 || mark.height() <= 0.0 {
            return;
        }
        scene.fill_rounded_rect(mark, mark.height() * 0.28, colors.primary);
        let glyph = self.monogram();
        if glyph.trim().is_empty() {
            return;
        }
        let mut style = TextStyle {
            size: (mark.height() * 0.62) as f32 * text_scale.max(0.01),
            weight: 700.0,
            letter_spacing: 0.0,
            line_height: Some(1.0),
        };
        let measured = measure(&glyph, style);
        let max_width = (mark.width() - 4.0).max(0.0);
        if measured.width > max_width && measured.width > 0.0 {
            style.size *= (max_width / measured.width).max(0.35) as f32;
        }
        centered_styled_text(
            scene,
            mark.center(),
            &glyph,
            style,
            colors.on_primary,
            measure,
        );
    }

    fn paint_title(
        &self,
        scene: &mut Scene,
        viewport: Rect,
        colors: AppWindowTitleBarColors,
        text_scale: f32,
        measure: &mut StyledTextMeasure<'_>,
    ) {
        let bounds = Self::title_bounds(viewport);
        let title = self.title();
        if bounds.width() <= 0.0 || bounds.height() <= 0.0 || title.is_empty() {
            return;
        }
        let (font_size, line_height) = AppDesktopDensity::BODY;
        let style = TextStyle {
            size: font_size * text_scale.max(0.01),
            weight: 500.0,
            letter_spacing: 0.0,
            line_height: Some(line_height / font_size),
        };
        let shown = ellipsize_styled(title, bounds.width(), style, measure);
        let measured = measure(&shown, style);
        let origin = Point::new(
            bounds.x0,
            bounds.center().y - f64::from(measured.height) / 2.0,
        );
        scene.push_clip(bounds);
        scene.styled_text(origin, &shown, style, colors.on_surface);
        scene.pop_clip();
    }

    fn paint_focus(&self, scene: &mut Scene, viewport: Rect, colors: AppWindowTitleBarColors) {
        let Some(focused) = self.focused else {
            return;
        };
        let bounds = match focused {
            AppWindowTitleBarControl::AppMenu => Self::app_button_bounds(viewport),
            _ => focused
                .caption()
                .map(|button| WindowChrome::caption_bounds(viewport, button))
                .unwrap_or(Rect::ZERO),
        };
        if bounds.width() <= 4.0 || bounds.height() <= 4.0 {
            return;
        }
        let ring = Rect::new(
            bounds.x0 + 2.0,
            bounds.y0 + 2.0,
            bounds.x1 - 2.0,
            bounds.y1 - 2.0,
        );
        let radius = if focused == AppWindowTitleBarControl::AppMenu {
            6.0
        } else {
            2.0
        };
        scene.stroke_rounded_rect(ring, radius, colors.focus, 1.5);
    }

    /// Builds an accessibility overlay tree for the title bar. It is a
    /// semantic proxy layer like [`WindowChrome::semantic_view`]; custom
    /// painting remains the controller's `paint` method. Caption keys match
    /// `WindowChrome` and the application button uses
    /// [`APP_WINDOW_TITLEBAR_APP_MENU_KEY`].
    pub fn semantic_view(&self) -> View {
        let mut children = Vec::with_capacity(5);
        if self.show_app_menu {
            children.push(
                View::button(
                    APP_WINDOW_TITLEBAR_APP_MENU_KEY,
                    self.control_label(AppWindowTitleBarControl::AppMenu),
                    ButtonStyle::Text,
                )
                .with_layout(Layout {
                    width: Some(APP_WINDOW_TITLEBAR_BRAND_WIDTH as f32),
                    height: Some(APP_WINDOW_TITLEBAR_HEIGHT as f32),
                    ..Layout::default()
                }),
            );
        }
        let (title_size, title_line) = AppDesktopDensity::BODY;
        children.push(
            View::text(APP_WINDOW_TITLEBAR_TITLE_KEY, self.title(), title_size)
                .with_text_format(TextFormat {
                    weight: 500.0,
                    line_height: Some(title_line / title_size),
                    overflow: TextOverflow::Ellipsis,
                    ..TextFormat::default()
                })
                .with_layout(Layout {
                    grow: 1.0,
                    height: Some(APP_WINDOW_TITLEBAR_HEIGHT as f32),
                    ..Layout::default()
                }),
        );
        for control in [
            AppWindowTitleBarControl::Minimize,
            AppWindowTitleBarControl::Maximize,
            AppWindowTitleBarControl::Close,
        ] {
            children.push(
                View::button(
                    control.key(),
                    self.control_label(control),
                    ButtonStyle::Text,
                )
                .with_layout(Layout {
                    width: Some(WINDOWS_CAPTION_BUTTON_WIDTH as f32),
                    height: Some(APP_WINDOW_TITLEBAR_HEIGHT as f32),
                    ..Layout::default()
                }),
            );
        }
        View::group(APP_WINDOW_TITLEBAR_ACCESSIBILITY_KEY, children).with_layout(Layout {
            direction: Direction::Row,
            grow: 1.0,
            height: Some(APP_WINDOW_TITLEBAR_HEIGHT as f32),
            ..Layout::default()
        })
    }
}

fn contains(rect: Rect, point: Point) -> bool {
    point.x >= rect.x0 && point.x < rect.x1 && point.y >= rect.y0 && point.y < rect.y1
}

#[cfg(test)]
mod tests {
    use super::*;
    use ui_core::{Size, UiTree};
    use ui_render::Size as RenderSize;

    fn viewport() -> Rect {
        Rect::new(0.0, 0.0, 900.0, 600.0)
    }

    fn colors() -> AppWindowTitleBarColors {
        AppWindowTitleBarColors::new(
            Color::rgb(248, 247, 252),
            Color::rgb(28, 27, 31),
            Color::rgb(72, 71, 79),
            Color::rgb(103, 80, 164),
            Color::rgb(255, 255, 255),
            Color::rgb(103, 80, 164),
        )
    }

    #[test]
    fn geometry_keeps_resize_priority_and_title_inside_drag_region() {
        let viewport = viewport();
        let bar = AppWindowTitleBar::new("设置 — Must You").with_app_name("Must You");
        let brand = AppWindowTitleBar::app_button_bounds(viewport);
        let inside_brand = Point::new(brand.x0 + 20.0, brand.y0 + 16.0);
        assert_eq!(
            bar.hit_test(viewport, inside_brand),
            AppWindowTitleBarHit::AppMenu
        );
        assert_eq!(
            bar.hit_test(viewport, Point::new(2.0, 2.0)),
            AppWindowTitleBarHit::Resize(ResizeEdge::TopLeft)
        );
        assert_eq!(
            bar.hit_test(viewport, Point::new(898.0, 2.0)),
            AppWindowTitleBarHit::Resize(ResizeEdge::TopRight)
        );
        assert_eq!(
            bar.hit_test(viewport, Point::new(140.0, 16.0)),
            AppWindowTitleBarHit::TitleBar
        );
        assert_eq!(
            bar.hit_test(viewport, Point::new(140.0, 80.0)),
            AppWindowTitleBarHit::Client
        );

        let close = WindowChrome::caption_bounds(viewport, CaptionButton::Close);
        assert_eq!(
            bar.hit_test(viewport, close.center()),
            AppWindowTitleBarHit::Caption(CaptionButton::Close)
        );

        let title = AppWindowTitleBar::title_bounds(viewport);
        let first_caption = WindowChrome::caption_bounds(viewport, CaptionButton::Minimize);
        assert_eq!(
            title.x0,
            APP_WINDOW_TITLEBAR_BRAND_WIDTH + APP_WINDOW_TITLEBAR_TITLE_INSET
        );
        assert_eq!(
            title.x1,
            first_caption.x0 - APP_WINDOW_TITLEBAR_TITLE_END_GAP
        );
        assert!(title.x1 > title.x0);
        assert_eq!(
            AppWindowTitleBar::app_mark_bounds(viewport).width(),
            APP_WINDOW_TITLEBAR_MARK_SIZE
        );

        let mut maximized = AppWindowTitleBar::new("Title");
        maximized.set_maximized(true);
        assert_eq!(
            maximized.hit_test(viewport, Point::new(2.0, 2.0)),
            AppWindowTitleBarHit::AppMenu
        );
    }

    #[test]
    fn pointer_actions_cover_drag_double_click_captions_and_system_menu() {
        let viewport = viewport();
        let mut bar = AppWindowTitleBar::new("文档 — Must You").with_app_name("Must You");
        let at = Duration::from_millis(100);
        let drag_point = Point::new(180.0, 16.0);
        assert_eq!(
            bar.pointer_down(viewport, drag_point, ChromePointerButton::Left, at),
            Some(WindowChromeAction::BeginDrag)
        );
        assert_eq!(
            bar.pointer_up(viewport, drag_point, ChromePointerButton::Left),
            None
        );
        assert_eq!(
            bar.pointer_down(
                viewport,
                Point::new(182.0, 17.0),
                ChromePointerButton::Left,
                at + Duration::from_millis(240),
            ),
            Some(WindowChromeAction::ToggleMaximize)
        );
        assert_eq!(
            bar.pointer_down(
                viewport,
                drag_point,
                ChromePointerButton::Left,
                at + Duration::from_millis(1000),
            ),
            Some(WindowChromeAction::BeginDrag)
        );
        assert_eq!(
            bar.pointer_down(viewport, drag_point, ChromePointerButton::Right, at),
            Some(WindowChromeAction::ShowSystemMenu {
                position: drag_point
            })
        );

        for (button, expected) in [
            (CaptionButton::Minimize, WindowChromeAction::Minimize),
            (CaptionButton::Maximize, WindowChromeAction::ToggleMaximize),
            (CaptionButton::Close, WindowChromeAction::Close),
        ] {
            let point = WindowChrome::caption_bounds(viewport, button).center();
            assert_eq!(
                bar.pointer_down(viewport, point, ChromePointerButton::Left, at),
                None
            );
            assert_eq!(
                bar.pointer_up(viewport, point, ChromePointerButton::Left),
                Some(expected)
            );
        }

        let brand = AppWindowTitleBar::app_button_bounds(viewport);
        let brand_point = brand.center();
        let expected_menu = WindowChromeAction::ShowSystemMenu {
            position: Point::new(brand.x0, brand.y1),
        };
        assert_eq!(
            bar.pointer_down(viewport, brand_point, ChromePointerButton::Left, at),
            None
        );
        assert_eq!(
            bar.pointer_up(viewport, brand_point, ChromePointerButton::Left),
            Some(expected_menu)
        );
        assert_eq!(
            bar.pointer_down(viewport, brand_point, ChromePointerButton::Right, at),
            Some(expected_menu)
        );

        // Leaving or moving outside cancels the pressed application mark.
        assert_eq!(
            bar.pointer_down(viewport, brand_point, ChromePointerButton::Left, at),
            None
        );
        bar.pointer_move(viewport, Point::new(180.0, 16.0));
        assert_eq!(
            bar.pointer_up(viewport, brand_point, ChromePointerButton::Left),
            None
        );

        bar.pointer_down(viewport, brand_point, ChromePointerButton::Left, at);
        bar.pointer_leave();
        assert_eq!(
            bar.pointer_up(viewport, brand_point, ChromePointerButton::Left),
            None
        );
    }

    #[test]
    fn keyboard_focus_activation_and_semantics_stay_in_sync() {
        let viewport = viewport();
        let mut bar = AppWindowTitleBar::new("设置")
            .with_app_name("Must You")
            .with_monogram("M");
        assert_eq!(bar.monogram(), "M");
        assert_eq!(bar.accessibility_label(), "Must You：设置 窗口标题栏");
        assert_eq!(
            bar.control_label(AppWindowTitleBarControl::AppMenu),
            "Must You 系统菜单"
        );
        assert_eq!(
            bar.control_label(AppWindowTitleBarControl::Maximize),
            "最大化"
        );
        assert_eq!(
            bar.focusable_controls(),
            vec![
                AppWindowTitleBarControl::AppMenu,
                AppWindowTitleBarControl::Minimize,
                AppWindowTitleBarControl::Maximize,
                AppWindowTitleBarControl::Close,
            ]
        );
        assert_eq!(
            bar.handle_key(viewport, KeyInput::Tab, false),
            None,
            "host handles entry into an unfocused title bar"
        );
        assert_eq!(
            bar.focus_next(false, true),
            Some(AppWindowTitleBarControl::AppMenu)
        );
        let brand = AppWindowTitleBar::app_button_bounds(viewport);
        assert_eq!(
            bar.activate_focused(viewport),
            Some(WindowChromeAction::ShowSystemMenu {
                position: Point::new(brand.x0, brand.y1)
            })
        );
        assert_eq!(
            bar.handle_key(viewport, KeyInput::Tab, false),
            Some(AppWindowTitleBarKeyResult::Consumed)
        );
        assert_eq!(
            bar.focused_control(),
            Some(AppWindowTitleBarControl::Minimize)
        );
        assert_eq!(
            bar.handle_key(viewport, KeyInput::Enter, false),
            Some(AppWindowTitleBarKeyResult::Action(
                WindowChromeAction::Minimize
            ))
        );
        assert_eq!(
            bar.handle_key(viewport, KeyInput::End, false),
            Some(AppWindowTitleBarKeyResult::Consumed)
        );
        assert_eq!(bar.focused_control(), Some(AppWindowTitleBarControl::Close));
        assert_eq!(
            bar.handle_key(viewport, KeyInput::Tab, false),
            Some(AppWindowTitleBarKeyResult::ReleaseFocus { backwards: false })
        );
        assert_eq!(bar.focused_control(), None);

        assert_eq!(
            bar.focus_next(true, false),
            Some(AppWindowTitleBarControl::Close)
        );
        assert_eq!(
            bar.handle_key(viewport, KeyInput::Enter, false),
            Some(AppWindowTitleBarKeyResult::Action(
                WindowChromeAction::Close
            ))
        );
        assert_eq!(
            bar.handle_key(viewport, KeyInput::Tab, true),
            Some(AppWindowTitleBarKeyResult::Consumed)
        );
        assert_eq!(
            bar.focused_control(),
            Some(AppWindowTitleBarControl::Maximize)
        );
        assert!(bar.focus(Some(AppWindowTitleBarControl::AppMenu)));
        assert_eq!(
            bar.handle_key(viewport, KeyInput::Tab, true),
            Some(AppWindowTitleBarKeyResult::ReleaseFocus { backwards: true })
        );
        assert_eq!(
            bar.action_for_click(APP_WINDOW_TITLEBAR_APP_MENU_KEY, viewport),
            Some(WindowChromeAction::ShowSystemMenu {
                position: Point::new(brand.x0, brand.y1)
            })
        );
        assert_eq!(
            bar.action_for_click(WindowChrome::CLOSE_KEY, viewport),
            Some(WindowChromeAction::Close)
        );

        bar.set_maximized(true);
        assert_eq!(
            bar.control_label(AppWindowTitleBarControl::Maximize),
            "还原"
        );
        assert!(bar.focus(Some(AppWindowTitleBarControl::Maximize)));
        assert_eq!(
            bar.activate_focused(viewport),
            Some(WindowChromeAction::ToggleMaximize)
        );
        assert!(bar.handle_key(viewport, KeyInput::Escape, false).is_some());
        assert_eq!(bar.focused_control(), None);

        let view = bar.semantic_view();
        let mut tree = UiTree::default();
        tree.reconcile(view).unwrap();
        tree.layout(Size::new(900.0, 600.0), |text, _, _| {
            Size::new(text.chars().count() as f32 * 7.0, 18.0)
        })
        .unwrap();
        let snapshot = tree.snapshot(0);
        let labels: Vec<_> = snapshot
            .semantic_nodes()
            .filter_map(|node| node.widget.label().map(str::to_owned))
            .collect();
        assert!(labels.contains(&"Must You 系统菜单".to_owned()));
        assert!(labels.contains(&"设置".to_owned()));
        assert!(labels.contains(&"最小化".to_owned()));
        assert!(labels.contains(&"还原".to_owned()));
        assert!(labels.contains(&"关闭".to_owned()));

        let without_menu = AppWindowTitleBar::new("Plain").with_app_menu(false);
        assert_eq!(without_menu.focusable_controls().len(), 3);
        assert_eq!(
            without_menu.action_for_click(APP_WINDOW_TITLEBAR_APP_MENU_KEY, viewport),
            None
        );
    }

    #[test]
    fn reduced_motion_snaps_and_paint_handles_long_titles_and_narrow_bounds() {
        let viewport = viewport();
        let mut bar = AppWindowTitleBar::new(
            "一个很长的文档标题，用来验证标题栏在可用宽度内省略而不是覆盖窗口按钮",
        )
        .with_app_name("Must You")
        .with_monogram("MY");
        let brand = AppWindowTitleBar::app_button_bounds(viewport);
        bar.pointer_move(viewport, brand.center());
        assert!(bar.needs_frame());
        bar.advance(Duration::from_millis(16), false);
        assert!(bar.needs_frame());
        bar.advance(Duration::from_millis(80), false);
        assert!(bar.needs_frame());
        bar.advance(Duration::from_millis(400), false);
        assert!(!bar.needs_frame());

        bar.pointer_down(
            viewport,
            brand.center(),
            ChromePointerButton::Left,
            Duration::ZERO,
        );
        assert!(bar.needs_frame());
        bar.advance(Duration::ZERO, true);
        assert!(!bar.needs_frame());

        let caption = WindowChrome::caption_bounds(viewport, CaptionButton::Maximize).center();
        bar.pointer_down(viewport, caption, ChromePointerButton::Left, Duration::ZERO);
        assert!(bar.needs_frame());
        bar.advance(Duration::ZERO, true);
        assert!(!bar.needs_frame());

        bar.focus(Some(AppWindowTitleBarControl::Maximize));
        let mut scene = Scene::default();
        let mut measure = |text: &str, style: TextStyle| {
            RenderSize::new(
                text.chars().count() as f64 * f64::from(style.size) * 0.58,
                f64::from(style.size * style.line_height.unwrap_or(1.2)),
            )
        };
        bar.paint(&mut scene, viewport, colors(), 1.25, &mut measure);
        bar.paint(
            &mut scene,
            Rect::new(0.0, 0.0, 16.0, 12.0),
            colors(),
            1.0,
            &mut measure,
        );
    }
}
