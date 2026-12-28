//! Independent Rust adaptation of the current FlutterDesign WindowChrome,
//! AppWindowsShell and Web viewport contracts. The local reference is
//! copyright (c) 2026 nekobyran, all rights reserved; the public repository
//! separately identifies Apache-2.0 for published source:
//! <https://github.com/nekobyran/flutter-design>.
//!
//! The titlebar is a separately painted and hit-tested overlay. The root page
//! stays full-height; children receive the caption inset rather than being moved.

mod chrome;
mod shell;

pub use chrome::*;
pub use shell::*;

#[test]
fn caption_hit_boundaries_preserve_resize_and_cancel_pressed_close() {
    use std::time::Duration;
    use ui_render::{Point, Rect};
    let mut chrome = WindowChrome::new("Must You");
    let bounds = Rect::new(0.0, 0.0, 900.0, 680.0);
    let close = WindowChrome::caption_bounds(bounds, CaptionButton::Close);
    let edge = Point::new(899.0, 1.0);
    assert_eq!(
        chrome.hit_test(bounds, edge),
        WindowChromeHit::Resize(ResizeEdge::TopRight)
    );
    chrome.set_native_state(CaptionVisualState {
        maximized: true,
        ..Default::default()
    });
    assert_eq!(
        chrome.hit_test(bounds, edge),
        WindowChromeHit::Caption(CaptionButton::Close)
    );
    assert_eq!(
        chrome.hit_test(bounds, Point::new(close.x0, 16.0)),
        WindowChromeHit::Caption(CaptionButton::Close)
    );
    assert_eq!(
        chrome.hit_test(bounds, Point::new(close.x1, 16.0)),
        WindowChromeHit::Client
    );
    let button = ChromePointerButton::Left;
    chrome.pointer_down(bounds, close.center(), button, Duration::ZERO);
    chrome.pointer_leave();
    assert_eq!(chrome.pointer_up(bounds, close.center(), button), None);
    assert_eq!(
        chrome.action_for_key(WindowChrome::MAXIMIZE_KEY),
        Some(WindowChromeAction::ToggleMaximize)
    );
}

#[test]
fn shell_acrylic_is_armed_before_transparency_and_escape_consumes_one_layer() {
    use crate::backdrop::AppAcrylicMaterial;
    use ui_render::Color;
    let shell = AppWindowsShell::new(ShellPlatform::Windows, "Must You");
    let surface = Color::rgb(248, 247, 252);
    for (visible, progress, expected) in [
        (false, 1.0, [248, 247, 252, 255]),
        (true, 0.5, [248, 247, 252, 128]),
        (true, 1.0, [0, 0, 0, 0]),
    ] {
        assert_eq!(
            shell
                .window_fill(surface, AppAcrylicMaterial { visible, progress })
                .to_rgba8(),
            expected
        );
    }
    let viewport = shell.viewport(ShellViewport::default());
    assert_eq!(viewport.padding.top, WINDOWS_TITLE_BAR_HEIGHT);
    assert_eq!(viewport.view_padding.top, WINDOWS_TITLE_BAR_HEIGHT);
    assert_eq!(
        shell.dispatch_escape(|| true, true, true, true),
        EscapeDisposition::CloseTransient
    );
    assert_eq!(
        shell.dispatch_escape(|| false, true, true, true),
        EscapeDisposition::PopRoute
    );
    assert_eq!(
        shell.dispatch_escape(|| false, false, true, true),
        EscapeDisposition::ConsumeEditable
    );
    assert_eq!(
        shell.dispatch_escape(|| false, false, false, true),
        EscapeDisposition::RootHandler
    );
    let mut web = AppWindowsShell::new(ShellPlatform::Web, "Must You");
    assert!(!web.can_request_focus());
    web.complete_first_layout();
    assert!(web.can_request_focus());
    assert!(web.web_viewport.update(800.0, 500.0, 1.0).unwrap());
    let mut before = ShellViewport::default();
    before.view_insets.bottom = 100.0;
    before.padding.bottom = 24.0;
    let after = web.viewport(before);
    assert_eq!(after.view_insets.bottom, 300.0);
    assert_eq!(after.padding.bottom, 0.0);
}
