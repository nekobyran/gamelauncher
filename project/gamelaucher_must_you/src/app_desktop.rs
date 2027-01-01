//! AppWindowsShell owns the caption geometry, hit targets and motion.
//! The Win32 adapter owns dragging, non-client clicks and the system menu.
use super::*;
use rustui::{
    core::{Direction, Layout},
    flutterdesign::window_shell::{
        AppWindowsShell, CaptionButton, CaptionVisualState, ShellPlatform, ShellViewport,
        WindowChrome, WindowChromeAction, WindowChromeColors,
    },
    platform::window_chrome::{ChromeCaptionButton, ChromeVisualState, WindowChromeCommand},
    render::{Rect, Scene},
};

pub(super) struct DesktopShell {
    shell: AppWindowsShell,
    dark: Option<bool>,
}

impl DesktopShell {
    pub(super) fn new() -> Self {
        Self {
            shell: AppWindowsShell::new(ShellPlatform::Windows, "Game Launcher"),
            dark: None,
        }
    }

    pub(super) fn inset(&self) -> f64 {
        self.shell.viewport(ShellViewport::default()).padding.top
    }

    pub(super) fn wrap(&self, page: View, width: f64, height: f64) -> View {
        let titlebar = View::group(
            "launcher.caption",
            [
                crate::game_launcher_layout::flex_spacer("launcher.caption.drag"),
                self.shell.chrome.semantic_view(),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            width: Some(width as f32),
            height: Some(self.inset() as f32),
            ..Layout::default()
        });
        self.shell.view(
            View::group("launcher.window", [titlebar, page]).with_layout(Layout {
                width: Some(width as f32),
                height: Some((height + self.inset()) as f32),
                stretch_children: true,
                ..Layout::default()
            }),
        )
    }

    pub(super) fn handle(&self, window: WindowId, command: &Command, ctx: &mut AppContext) -> bool {
        let Command::Click { key } = command else {
            return false;
        };
        let action = match self.shell.chrome.action_for_key(key) {
            Some(WindowChromeAction::Minimize) => WindowChromeCommand::Minimize,
            Some(WindowChromeAction::ToggleMaximize) => WindowChromeCommand::ToggleMaximize,
            Some(WindowChromeAction::Close) => WindowChromeCommand::Close,
            _ => return false,
        };
        ctx.window_chrome_command(window, action);
        true
    }

    pub(super) fn sync(&mut self, state: ChromeVisualState) -> bool {
        let button = |value| match value {
            ChromeCaptionButton::Minimize => CaptionButton::Minimize,
            ChromeCaptionButton::Maximize => CaptionButton::Maximize,
            ChromeCaptionButton::Close => CaptionButton::Close,
        };
        let changed = self.shell.chrome.state().maximized != state.maximized;
        self.shell.chrome.set_native_state(CaptionVisualState {
            hovered: state.hovered.map(button),
            pressed: state.pressed.map(button),
            maximized: state.maximized,
        });
        changed
    }

    pub(super) fn moving(&self) -> bool {
        self.shell.chrome.needs_frame()
    }

    pub(super) fn paint(
        &mut self,
        window: WindowId,
        scene: &mut Scene,
        size: Size,
        timing: FrameTiming,
        theme: &Theme,
        ctx: &mut AppContext,
    ) {
        if self.dark != Some(theme.config.dark) {
            ctx.set_window_chrome_theme(window, theme.config.dark);
            self.dark = Some(theme.config.dark);
        }
        let rect = Rect::new(0., 0., f64::from(size.width), f64::from(size.height));
        scene.fill_rect(
            WindowChrome::titlebar_bounds(rect),
            0.,
            theme.color(ColorRole::Surface),
        );
        self.shell
            .chrome
            .advance(timing.motion_elapsed(), timing.reduce_motion);
        self.shell.chrome.paint(
            scene,
            rect,
            WindowChromeColors::new(
                theme.color(ColorRole::OnSurfaceVariant),
                theme.color(ColorRole::OnSurface),
            ),
        );
    }
}
