use std::time::Duration;

use crate::motion::{AppMotionController, AppMotionSpeed, AppMotionTokens};
use ui_core::{Direction, Layout, View, model::ButtonStyle};
use ui_render::{BezPath, Color, Point, Rect, Scene};

/// Caption hover and press blend restricted colors, so they use the shared
/// Standard Effects fade rather than a spatial spring.
pub(crate) struct CaptionEffect {
    motion: AppMotionController,
    active: bool,
}

impl CaptionEffect {
    pub(crate) fn new() -> Self {
        Self {
            motion: AppMotionController::new(
                AppMotionTokens::fade_for(AppMotionSpeed::Standard),
                0.0,
                false,
            ),
            active: false,
        }
    }

    pub(crate) fn update(&mut self, active: bool, elapsed: Duration, reduced: bool) {
        self.motion.set_reduce_motion(reduced);
        if active != self.active {
            self.active = active;
            self.motion.retarget(f64::from(u8::from(active)));
        }
        self.motion.advance(elapsed);
    }

    pub(crate) fn needs_frame(&self, active: bool) -> bool {
        active != self.active || self.motion.is_animating()
    }

    pub(crate) fn amount(&self) -> f32 {
        self.motion.channels().effects.value as f32
    }
}

pub const WINDOWS_TITLE_BAR_HEIGHT: f64 = 32.0;
pub const WINDOWS_CAPTION_BUTTON_WIDTH: f64 = 46.0;
pub const WINDOWS_RESIZE_BORDER: f64 = 8.0;
pub const WINDOWS_MINIMUM_SIZE: (f64, f64) = (720.0, 560.0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptionButton {
    Minimize,
    Maximize,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeEdge {
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowChromeHit {
    Client,
    TitleBar,
    Caption(CaptionButton),
    Resize(ResizeEdge),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WindowChromeAction {
    Minimize,
    ToggleMaximize,
    Close,
    BeginDrag,
    BeginResize(ResizeEdge),
    ShowSystemMenu { position: Point },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChromePointerButton {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct CaptionVisualState {
    pub hovered: Option<CaptionButton>,
    pub pressed: Option<CaptionButton>,
    pub maximized: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct WindowChromeColors {
    pub foreground: Color,
    pub on_surface: Color,
    pub close_hover: Color,
    pub close_pressed: Color,
    pub close_foreground: Color,
}

impl WindowChromeColors {
    pub fn new(foreground: Color, on_surface: Color) -> Self {
        Self {
            foreground,
            on_surface,
            close_hover: Color::rgb(232, 17, 35),
            close_pressed: Color::rgb(197, 15, 31),
            close_foreground: Color::rgb(255, 255, 255),
        }
    }
}

/// Logical-pixel geometry; physical pointer coordinates must be converted by
/// the host once, before invoking these methods.
pub struct WindowChrome {
    pub title: String,
    state: CaptionVisualState,
    hover: [CaptionEffect; 3],
    press: [CaptionEffect; 3],
    last_title_click: Option<(Duration, Point)>,
    pub double_click_interval: Duration,
    pub double_click_distance: f64,
}

impl WindowChrome {
    pub const MINIMIZE_KEY: &'static str = "window-chrome:minimize";
    pub const MAXIMIZE_KEY: &'static str = "window-chrome:maximize";
    pub const CLOSE_KEY: &'static str = "window-chrome:close";

    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            state: CaptionVisualState::default(),
            hover: std::array::from_fn(|_| CaptionEffect::new()),
            press: std::array::from_fn(|_| CaptionEffect::new()),
            last_title_click: None,
            double_click_interval: Duration::from_millis(500),
            double_click_distance: 4.0,
        }
    }

    pub fn state(&self) -> CaptionVisualState {
        self.state
    }

    /// Name for a host-provided titlebar semantics container. The current
    /// core `Group` view has no accessible-name field of its own.
    pub fn semantic_label(&self) -> String {
        format!("{} 窗口标题栏", self.title)
    }
    pub fn set_native_state(&mut self, state: CaptionVisualState) {
        self.state = state;
    }

    pub fn titlebar_bounds(viewport: Rect) -> Rect {
        Rect::new(
            viewport.x0,
            viewport.y0,
            viewport.x1,
            (viewport.y0 + WINDOWS_TITLE_BAR_HEIGHT).min(viewport.y1),
        )
    }

    pub fn caption_bounds(viewport: Rect, button: CaptionButton) -> Rect {
        let index = button_index(button) as f64;
        let start =
            viewport.x1 - 3.0 * WINDOWS_CAPTION_BUTTON_WIDTH + index * WINDOWS_CAPTION_BUTTON_WIDTH;
        let x0 = start.clamp(viewport.x0, viewport.x1);
        Rect::new(
            x0,
            viewport.y0,
            (start + WINDOWS_CAPTION_BUTTON_WIDTH).clamp(viewport.x0, viewport.x1),
            (viewport.y0 + WINDOWS_TITLE_BAR_HEIGHT).min(viewport.y1),
        )
    }

    pub fn hit_test(&self, viewport: Rect, point: Point) -> WindowChromeHit {
        if !contains(viewport, point) {
            return WindowChromeHit::Client;
        }
        if !self.state.maximized {
            let l = point.x < viewport.x0 + WINDOWS_RESIZE_BORDER;
            let r = point.x >= viewport.x1 - WINDOWS_RESIZE_BORDER;
            let t = point.y < viewport.y0 + WINDOWS_RESIZE_BORDER;
            let b = point.y >= viewport.y1 - WINDOWS_RESIZE_BORDER;
            let edge = match (l, r, t, b) {
                (true, _, true, _) => Some(ResizeEdge::TopLeft),
                (_, true, true, _) => Some(ResizeEdge::TopRight),
                (true, _, _, true) => Some(ResizeEdge::BottomLeft),
                (_, true, _, true) => Some(ResizeEdge::BottomRight),
                (true, _, _, _) => Some(ResizeEdge::Left),
                (_, true, _, _) => Some(ResizeEdge::Right),
                (_, _, true, _) => Some(ResizeEdge::Top),
                (_, _, _, true) => Some(ResizeEdge::Bottom),
                _ => None,
            };
            if let Some(edge) = edge {
                return WindowChromeHit::Resize(edge);
            }
        }
        if contains(Self::titlebar_bounds(viewport), point) {
            for button in [
                CaptionButton::Minimize,
                CaptionButton::Maximize,
                CaptionButton::Close,
            ] {
                if contains(Self::caption_bounds(viewport, button), point) {
                    return WindowChromeHit::Caption(button);
                }
            }
            return WindowChromeHit::TitleBar;
        }
        WindowChromeHit::Client
    }

    /// For native non-client hit testing, feed its visual state through
    /// `set_native_state`; do not also dispatch these fallback pointer actions.
    pub fn pointer_move(&mut self, viewport: Rect, point: Point) {
        self.state.hovered = match self.hit_test(viewport, point) {
            WindowChromeHit::Caption(button) => Some(button),
            _ => None,
        };
        if self.state.pressed != self.state.hovered {
            self.state.pressed = None;
        }
    }

    pub fn pointer_leave(&mut self) {
        self.state.hovered = None;
        self.state.pressed = None;
    }

    pub fn pointer_down(
        &mut self,
        viewport: Rect,
        point: Point,
        button: ChromePointerButton,
        at: Duration,
    ) -> Option<WindowChromeAction> {
        let hit = self.hit_test(viewport, point);
        match (button, hit) {
            (ChromePointerButton::Left, WindowChromeHit::Caption(caption)) => {
                self.state.hovered = Some(caption);
                self.state.pressed = Some(caption);
                None
            }
            (ChromePointerButton::Left, WindowChromeHit::TitleBar) => {
                let double = self.last_title_click.is_some_and(|(previous, origin)| {
                    at.checked_sub(previous)
                        .is_some_and(|delta| delta <= self.double_click_interval)
                        && (point.x - origin.x).abs() <= self.double_click_distance
                        && (point.y - origin.y).abs() <= self.double_click_distance
                });
                self.last_title_click = if double { None } else { Some((at, point)) };
                Some(if double {
                    WindowChromeAction::ToggleMaximize
                } else {
                    WindowChromeAction::BeginDrag
                })
            }
            (ChromePointerButton::Left, WindowChromeHit::Resize(edge)) => {
                Some(WindowChromeAction::BeginResize(edge))
            }
            (ChromePointerButton::Right, WindowChromeHit::TitleBar) => {
                Some(WindowChromeAction::ShowSystemMenu { position: point })
            }
            _ => None,
        }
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
        let pressed = self.state.pressed.take()?;
        self.state.hovered = match self.hit_test(viewport, point) {
            WindowChromeHit::Caption(caption) => Some(caption),
            _ => None,
        };
        (self.state.hovered == Some(pressed)).then(|| caption_action(pressed))
    }

    pub fn action_for_key(&self, key: &str) -> Option<WindowChromeAction> {
        match key {
            Self::MINIMIZE_KEY => Some(WindowChromeAction::Minimize),
            Self::MAXIMIZE_KEY => Some(WindowChromeAction::ToggleMaximize),
            Self::CLOSE_KEY => Some(WindowChromeAction::Close),
            _ => None,
        }
    }

    /// A separate accessible overlay tree, laid out at the right edge of the
    /// titlebar. Its nodes are semantic proxies; `paint` supplies their visuals.
    pub fn semantic_view(&self) -> View {
        let labels = [
            (Self::MINIMIZE_KEY, "最小化"),
            (
                Self::MAXIMIZE_KEY,
                if self.state.maximized {
                    "还原"
                } else {
                    "最大化"
                },
            ),
            (Self::CLOSE_KEY, "关闭"),
        ];
        View::group(
            "window-chrome:caption",
            labels.map(|(key, label)| {
                View::button(key, label, ButtonStyle::Text).with_layout(Layout {
                    width: Some(WINDOWS_CAPTION_BUTTON_WIDTH as f32),
                    height: Some(WINDOWS_TITLE_BAR_HEIGHT as f32),
                    ..Layout::default()
                })
            }),
        )
        .with_layout(Layout {
            direction: Direction::Row,
            width: Some((WINDOWS_CAPTION_BUTTON_WIDTH * 3.0) as f32),
            height: Some(WINDOWS_TITLE_BAR_HEIGHT as f32),
            ..Layout::default()
        })
    }

    pub fn needs_frame(&self) -> bool {
        [
            CaptionButton::Minimize,
            CaptionButton::Maximize,
            CaptionButton::Close,
        ]
        .into_iter()
        .enumerate()
        .any(|(i, button)| {
            self.hover[i].needs_frame(self.state.hovered == Some(button))
                || self.press[i].needs_frame(self.state.pressed == Some(button))
        })
    }

    pub fn advance(&mut self, elapsed: Duration, reduced_motion: bool) {
        for (i, button) in [
            CaptionButton::Minimize,
            CaptionButton::Maximize,
            CaptionButton::Close,
        ]
        .into_iter()
        .enumerate()
        {
            self.hover[i].update(self.state.hovered == Some(button), elapsed, reduced_motion);
            self.press[i].update(self.state.pressed == Some(button), elapsed, reduced_motion);
        }
    }

    pub fn paint(&self, scene: &mut Scene, viewport: Rect, colors: WindowChromeColors) {
        let transparent = Color::rgba(0, 0, 0, 0);
        for (i, button) in [
            CaptionButton::Minimize,
            CaptionButton::Maximize,
            CaptionButton::Close,
        ]
        .into_iter()
        .enumerate()
        {
            let bounds = Self::caption_bounds(viewport, button);
            let (hover, press) = if button == CaptionButton::Close {
                (colors.close_hover, colors.close_pressed)
            } else {
                (
                    colors.on_surface.with_alpha(0.08),
                    colors.on_surface.with_alpha(0.12),
                )
            };
            let hover_amount = self.hover[i].amount();
            let press_amount = self.press[i].amount();
            let background = transparent
                .lerp_srgba(hover, hover_amount)
                .lerp_srgba(press, press_amount);
            if background.alpha() > 0. {
                scene.fill_rect(bounds, 0.0, background);
            }
            let foreground = if button == CaptionButton::Close {
                colors
                    .foreground
                    .lerp_srgba(colors.close_foreground, hover_amount.max(press_amount))
            } else {
                colors.foreground
            };
            paint_glyph(scene, bounds, button, self.state.maximized, foreground);
        }
    }
}

fn contains(rect: Rect, point: Point) -> bool {
    point.x >= rect.x0 && point.x < rect.x1 && point.y >= rect.y0 && point.y < rect.y1
}
fn button_index(button: CaptionButton) -> usize {
    match button {
        CaptionButton::Minimize => 0,
        CaptionButton::Maximize => 1,
        CaptionButton::Close => 2,
    }
}
fn caption_action(button: CaptionButton) -> WindowChromeAction {
    match button {
        CaptionButton::Minimize => WindowChromeAction::Minimize,
        CaptionButton::Maximize => WindowChromeAction::ToggleMaximize,
        CaptionButton::Close => WindowChromeAction::Close,
    }
}
fn paint_glyph(
    scene: &mut Scene,
    bounds: Rect,
    button: CaptionButton,
    maximized: bool,
    color: Color,
) {
    let x = bounds.center().x - 5.0;
    let y = bounds.center().y - 5.0;
    let mut path = BezPath::new();
    match (button, maximized) {
        (CaptionButton::Minimize, _) => {
            path.move_to((x + 1.0, y + 5.0));
            path.line_to((x + 9.0, y + 5.0));
        }
        (CaptionButton::Maximize, false) => {
            scene.stroke_rounded_rect(
                Rect::new(x + 1.0, y + 1.0, x + 9.0, y + 9.0),
                0.0,
                color,
                1.0,
            );
            return;
        }
        (CaptionButton::Maximize, true) => {
            path.move_to((x + 3.0, y + 1.0));
            path.line_to((x + 9.0, y + 1.0));
            path.line_to((x + 9.0, y + 7.0));
            scene.stroke_path(path, color, 1.0);
            scene.stroke_rounded_rect(
                Rect::new(x + 1.0, y + 3.0, x + 7.0, y + 9.0),
                0.0,
                color,
                1.0,
            );
            return;
        }
        (CaptionButton::Close, _) => {
            path.move_to((x + 1.0, y + 1.0));
            path.line_to((x + 9.0, y + 9.0));
            // The caption painter composites the two antialiased strokes separately.
            scene.stroke_path(path, color, 1.0);
            path = BezPath::new();
            path.move_to((x + 9.0, y + 1.0));
            path.line_to((x + 1.0, y + 9.0));
        }
    }
    scene.stroke_path(path, color, 1.0);
}

#[test]
fn expressive_caption_effect_preserves_velocity_and_snaps() {
    let mut chrome = WindowChrome::new("设置");
    chrome.set_native_state(CaptionVisualState {
        hovered: Some(CaptionButton::Close),
        ..Default::default()
    });
    chrome.advance(Duration::from_millis(40), false);
    let before = chrome.hover[2].motion.progress();
    assert!((before.value - (1.0 - 2.6 * (-1.6_f64).exp())).abs() < 1e-8);
    chrome.pointer_leave();
    chrome.advance(Duration::ZERO, false);
    assert_eq!(chrome.hover[2].motion.progress().velocity, before.velocity);
    assert_eq!(chrome.hover[2].motion.progress().value, before.value);
    chrome.advance(Duration::from_millis(4), false);
    assert!(f64::from(chrome.hover[2].amount()) > before.value);
    chrome.advance(Duration::ZERO, true);
    assert_eq!(chrome.hover[2].amount(), 0.0);
    assert!(!chrome.needs_frame());
}
