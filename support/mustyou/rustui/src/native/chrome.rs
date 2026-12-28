//! Gallery integration for the optional Windows non-client titlebar.
use super::{AppContext, Input, Key, KeyInput, Native, Role, SemanticAction, WindowId};
use std::time::Duration;
use ui_core::{ColorRole, Snapshot};
use ui_flutterdesign::window_shell::{
    CaptionButton, CaptionVisualState, WINDOWS_TITLE_BAR_HEIGHT, WindowChrome, WindowChromeColors,
};
use ui_material3::{Theme, ThemeConfig};
use ui_platform::{
    SemanticBounds, SemanticNode, SemanticRole, Semantics,
    window_chrome::{ChromeCaptionButton, ChromeVisualState, WindowChromeCommand},
};
use ui_render::{Affine, Rect, Scene};

pub(super) const CONTENT_TOP: f64 = WINDOWS_TITLE_BAR_HEIGHT;
const GROUP_ID: u64 = u64::MAX - 3;
const MINIMIZE_ID: u64 = u64::MAX - 2;
const MAXIMIZE_ID: u64 = u64::MAX - 1;
const CLOSE_ID: u64 = u64::MAX;

pub(super) struct GalleryChrome {
    visual: WindowChrome,
    focused: Option<CaptionButton>,
    viewport: Rect,
    theme_config: Option<ThemeConfig>,
    theme: Option<Theme>,
    native_dark: Option<bool>,
}

impl GalleryChrome {
    pub(super) fn new(title: String) -> Self {
        Self {
            visual: WindowChrome::new(title),
            focused: None,
            viewport: Rect::ZERO,
            theme_config: None,
            theme: None,
            native_dark: None,
        }
    }

    pub(super) fn set_state(&mut self, state: ChromeVisualState) {
        self.visual.set_native_state(CaptionVisualState {
            hovered: state.hovered.map(caption),
            pressed: state.pressed.map(caption),
            maximized: state.maximized,
        });
    }

    pub(super) fn paint(
        &mut self,
        scene: &mut Scene,
        size: (f64, f64),
        snapshot: &Snapshot,
        config: ThemeConfig,
        elapsed: Duration,
        window: WindowId,
        ctx: &mut AppContext,
    ) -> bool {
        self.viewport = Rect::new(0.0, 0.0, size.0, size.1);
        if self.theme_config != Some(config) {
            self.theme = Some(Theme::new(config));
            self.theme_config = Some(config);
        }
        if self.native_dark != Some(config.dark) {
            ctx.set_window_chrome_theme(window, config.dark);
            self.native_dark = Some(config.dark);
        }
        let theme = self.theme.as_ref().expect("theme initialized");
        scene.transform_contents(Affine::translate((0.0, CONTENT_TOP)));
        let titlebar = WindowChrome::titlebar_bounds(self.viewport);
        scene.fill_rect(titlebar, 0.0, theme.color(ColorRole::Surface));
        if let Some(nav) = snapshot.nodes.iter().find(|node| node.key == "nav") {
            let width = f64::from(nav.bounds.width).clamp(0.0, size.0);
            scene.fill_rect(
                Rect::new(0.0, 0.0, width, titlebar.y1),
                0.0,
                theme.color(ColorRole::SurfaceContainer),
            );
        }
        self.visual.advance(elapsed, config.reduce_motion);
        self.visual.paint(
            scene,
            self.viewport,
            WindowChromeColors::new(
                theme.color(ColorRole::OnSurfaceVariant),
                theme.color(ColorRole::OnSurface),
            ),
        );
        if let Some(button) = self.focused {
            let bounds = WindowChrome::caption_bounds(self.viewport, button);
            if bounds.width() > 4.0 && bounds.height() > 4.0 {
                scene.stroke_rect(
                    Rect::new(
                        bounds.x0 + 2.0,
                        bounds.y0 + 2.0,
                        bounds.x1 - 2.0,
                        bounds.y1 - 2.0,
                    ),
                    2.0,
                    theme.color(ColorRole::Primary),
                    1.5,
                );
            }
        }
        self.visual.needs_frame()
    }

    pub(super) fn append_semantics(&self, semantics: &mut Semantics) {
        let root_id = semantics.root;
        for node in &mut semantics.nodes {
            node.bounds.y += CONTENT_TOP;
        }
        if let Some(root) = semantics.nodes.iter_mut().find(|node| node.id == root_id) {
            root.bounds = semantic_bounds(self.viewport);
        }
        semantics.nodes.push(SemanticNode {
            id: GROUP_ID,
            parent: Some(root_id),
            role: SemanticRole::Group,
            name: self.visual.semantic_label(),
            value: None,
            checked: None,
            selected: None,
            expanded: None,
            range: None,
            bounds: semantic_bounds(WindowChrome::titlebar_bounds(self.viewport)),
            disabled: false,
            input_excluded: false,
            obscured_input: false,
        });
        for button in [
            CaptionButton::Minimize,
            CaptionButton::Maximize,
            CaptionButton::Close,
        ] {
            let label = match button {
                CaptionButton::Minimize => "最小化",
                CaptionButton::Maximize if self.visual.state().maximized => "还原",
                CaptionButton::Maximize => "最大化",
                CaptionButton::Close => "关闭",
            };
            semantics.nodes.push(SemanticNode {
                id: button_id(button),
                parent: Some(GROUP_ID),
                role: SemanticRole::Button,
                name: label.into(),
                value: None,
                checked: None,
                selected: None,
                expanded: None,
                range: None,
                bounds: semantic_bounds(WindowChrome::caption_bounds(self.viewport, button)),
                disabled: false,
                input_excluded: false,
                obscured_input: false,
            });
        }
        if let Some(button) = self.focused {
            semantics.focus = Some(button_id(button));
        }
    }
}

impl<C: super::Content> Native<C> {
    pub(super) fn chrome_accessibility(
        &mut self,
        id: u64,
        action: &SemanticAction,
        window: WindowId,
        ctx: &mut AppContext,
    ) -> bool {
        if self.chrome.is_none() {
            return false;
        }
        let Some(button) = button_from_id(id) else {
            return false;
        };
        match action {
            SemanticAction::Focus => self.focus_chrome(button, window, ctx),
            SemanticAction::Click => activate(button, window, ctx),
            _ => (),
        }
        ctx.request_redraw(window);
        true
    }

    pub(super) fn chrome_key(
        &mut self,
        key: &Key,
        shift: bool,
        shortcut: bool,
        window: WindowId,
        ctx: &mut AppContext,
    ) -> bool {
        let Some(chrome) = &self.chrome else {
            return false;
        };
        let current = chrome.focused;
        let Some(key) = super::key_input(key) else {
            return false;
        };
        if shortcut {
            return false;
        }
        if key == KeyInput::Tab {
            let targets: Vec<_> = self
                .snapshot
                .as_ref()
                .map(|snapshot| {
                    snapshot
                        .nodes
                        .iter()
                        .filter(|node| node.widget.interactive() && !node.disabled)
                        .map(|node| (node.key.clone(), node.focused))
                        .collect()
                })
                .unwrap_or_default();
            let modal = self.snapshot.as_ref().is_some_and(|snapshot| {
                snapshot.nodes.iter().any(|node| node.role == Role::Dialog)
            });
            if let Some(button) = current {
                let next = match (button, shift) {
                    (CaptionButton::Minimize, false) => Some(CaptionButton::Maximize),
                    (CaptionButton::Maximize, false) => Some(CaptionButton::Close),
                    (CaptionButton::Close, true) => Some(CaptionButton::Maximize),
                    (CaptionButton::Maximize, true) => Some(CaptionButton::Minimize),
                    _ => None,
                };
                if let Some(next) = next {
                    self.focus_chrome(next, window, ctx);
                } else if let Some((key, _)) = if shift {
                    targets.last()
                } else {
                    targets.first()
                } {
                    self.chrome.as_mut().expect("chrome enabled").focused = None;
                    if let Err(error) = self.content.focus(key) {
                        self.report(error.to_string());
                    }
                    ctx.request_redraw(window);
                } else {
                    self.focus_chrome(
                        if shift {
                            CaptionButton::Close
                        } else {
                            CaptionButton::Minimize
                        },
                        window,
                        ctx,
                    );
                }
                return true;
            }
            if modal {
                return false;
            }
            let focused = targets.iter().position(|(_, focused)| *focused);
            let enters_chrome = match (focused, shift) {
                (Some(index), false) => index + 1 == targets.len(),
                (Some(0), true) | (None, true) => true,
                (None, false) => targets.is_empty(),
                _ => false,
            };
            if enters_chrome {
                self.focus_chrome(
                    if shift {
                        CaptionButton::Close
                    } else {
                        CaptionButton::Minimize
                    },
                    window,
                    ctx,
                );
                return true;
            }
            return false;
        }
        if let Some(button) = current {
            if matches!(key, KeyInput::Enter | KeyInput::Space) {
                activate(button, window, ctx);
                return true;
            }
        }
        false
    }

    fn focus_chrome(&mut self, button: CaptionButton, window: WindowId, ctx: &mut AppContext) {
        self.input(Input::LoseFocus, window, ctx);
        self.chrome.as_mut().expect("chrome enabled").focused = Some(button);
        ctx.request_redraw(window);
    }

    pub(super) fn clear_chrome_focus(&mut self) {
        if let Some(chrome) = &mut self.chrome {
            chrome.focused = None;
        }
    }
}

fn activate(button: CaptionButton, window: WindowId, ctx: &mut AppContext) {
    let command = match button {
        CaptionButton::Minimize => WindowChromeCommand::Minimize,
        CaptionButton::Maximize => WindowChromeCommand::ToggleMaximize,
        CaptionButton::Close => WindowChromeCommand::Close,
    };
    ctx.window_chrome_command(window, command);
}

fn caption(button: ChromeCaptionButton) -> CaptionButton {
    match button {
        ChromeCaptionButton::Minimize => CaptionButton::Minimize,
        ChromeCaptionButton::Maximize => CaptionButton::Maximize,
        ChromeCaptionButton::Close => CaptionButton::Close,
    }
}
fn button_id(button: CaptionButton) -> u64 {
    match button {
        CaptionButton::Minimize => MINIMIZE_ID,
        CaptionButton::Maximize => MAXIMIZE_ID,
        CaptionButton::Close => CLOSE_ID,
    }
}
fn button_from_id(id: u64) -> Option<CaptionButton> {
    match id {
        MINIMIZE_ID => Some(CaptionButton::Minimize),
        MAXIMIZE_ID => Some(CaptionButton::Maximize),
        CLOSE_ID => Some(CaptionButton::Close),
        _ => None,
    }
}
fn semantic_bounds(bounds: Rect) -> SemanticBounds {
    SemanticBounds {
        x: bounds.x0,
        y: bounds.y0,
        width: bounds.width(),
        height: bounds.height(),
    }
}
