//! Mounted anchored-dropdown example shared by every Gallery host.
use std::time::Duration;

use ui_core::{
    Bounds, ColorRole, Command, Input, Layout, Phase, PointerDevice, Size, TextFormat, UiError,
    UiTree, View, Widget,
};
use ui_flutterdesign::controls::{
    AppAnchoredDropdown, AppDropdownItem, DropdownOutput, DropdownTouchPhase, DropdownUiContent,
    DropdownUiDispatch, DropdownUiOptions,
};
use ui_material3::Theme;
use ui_render::{CpuRenderer, Rect, Size as DrawSize, TextStyle};

const BASE: &str = "reference.dropdown";
const TRIGGER: &str = "reference.dropdown/trigger";

pub(super) struct DropdownPreview {
    menu: AppAnchoredDropdown<&'static str>,
    entry: View,
    overlay: Option<View>,
    anchor: Option<Bounds>,
    clip: Option<Bounds>,
    focus: Option<String>,
}

impl Default for DropdownPreview {
    fn default() -> Self {
        let mut items = vec![
            AppDropdownItem::new("alpha", "Alpha"),
            AppDropdownItem::new("bravo", "Bravo"),
            AppDropdownItem::new("charlie", "Charlie"),
        ];
        items[1].enabled = false;
        let mut menu = AppAnchoredDropdown::new(items);
        menu.value = Some("alpha");
        Self {
            menu,
            entry: View::group("reference.dropdown.entry", []),
            overlay: None,
            anchor: None,
            clip: None,
            focus: None,
        }
    }
}

impl DropdownPreview {
    pub fn prepare(
        &mut self,
        viewport: Size,
        card_width: f32,
        desktop: bool,
        theme: &Theme,
        renderer: &mut CpuRenderer,
    ) {
        let width = card_width.min(160.0).max(0.0);
        let viewport_rect = Rect::new(
            0.0,
            0.0,
            f64::from(viewport.width),
            f64::from(viewport.height),
        );
        let mut options = DropdownUiOptions::new(
            BASE,
            Rect::new(0.0, 0.0, f64::from(width), 40.0),
            viewport_rect,
        );
        options.reduced_motion = theme.config.reduce_motion;
        options.text_format = desktop.then_some(TextFormat {
            font_size: Some(13.0),
            line_height: Some(18.0 / 13.0),
            ..TextFormat::default()
        });
        let mut measure = |label: &str, mut style: TextStyle| {
            style.size = theme.text_dp(style.size);
            let metrics = renderer.measure_styled_text(label, style);
            DrawSize::new(f64::from(metrics.width), f64::from(metrics.height))
        };
        let trigger =
            self.menu
                .trigger_view_styled(options, &DropdownUiContent::default(), &mut measure);
        self.entry = View::new(
            "reference.dropdown.card",
            Widget::Surface {
                color: ColorRole::SurfaceContainer,
                radius: 22.0,
            },
        )
        .with_layout(Layout {
            padding: 20.0,
            gap: 10.0,
            ..Layout::default()
        })
        .with_children([
            View::new(
                "reference.dropdown.title",
                Widget::Text {
                    text: "Anchored dropdown".into(),
                    size: 22.0,
                    color: ColorRole::OnSurface,
                    heading: true,
                },
            ),
            trigger,
            View::text(
                "reference.dropdown.feedback",
                format!("Dropdown selected {}", self.menu.value.unwrap_or("none")),
                14.0,
            ),
        ]);

        self.overlay = self.anchor.and_then(|bounds| {
            options.trigger = ui_material3::rect(bounds);
            self.menu
                .overlay_view_styled(options, &DropdownUiContent::default(), &mut measure)
        });
    }

    pub fn entry(&self) -> View {
        self.entry.clone()
    }

    pub fn overlay(&self) -> Option<View> {
        self.overlay.clone()
    }

    /// Called after layout, so placement uses the mounted trigger's actual bounds.
    pub fn observe(&mut self, tree: &UiTree) -> bool {
        let geometry = tree.bounds_and_clip(TRIGGER);
        let anchor = geometry.map(|(bounds, _)| bounds);
        let changed = self.anchor != anchor;
        self.anchor = anchor;
        self.clip = geometry.map(|(_, clip)| clip);
        changed && self.menu.overlay_visible()
    }

    fn options(
        &self,
        viewport: Size,
        desktop: bool,
        reduced_motion: bool,
    ) -> Option<DropdownUiOptions<'static>> {
        let mut options = DropdownUiOptions::new(
            BASE,
            ui_material3::rect(self.anchor?),
            Rect::new(
                0.0,
                0.0,
                f64::from(viewport.width),
                f64::from(viewport.height),
            ),
        );
        options.reduced_motion = reduced_motion;
        options.text_format = desktop.then_some(TextFormat {
            font_size: Some(13.0),
            line_height: Some(18.0 / 13.0),
            ..TextFormat::default()
        });
        Some(options)
    }

    pub fn active(&self) -> bool {
        self.menu.overlay_visible()
    }

    pub fn animating(&self) -> bool {
        self.menu.is_animating()
    }

    pub fn advance(&mut self, elapsed: Duration, reduced_motion: bool) {
        self.menu.advance(elapsed.as_secs_f64(), reduced_motion);
    }

    pub fn dismiss(&mut self, reduced_motion: bool) {
        self.menu.close(reduced_motion);
        self.focus = None;
    }

    pub fn handles(&self, command: &Command) -> bool {
        matches!(command, Command::Click { key } if key.starts_with("reference.dropdown/"))
            || matches!(command, Command::Back if self.active())
    }

    pub fn command(
        &mut self,
        command: &Command,
        viewport: Size,
        desktop: bool,
        reduced_motion: bool,
    ) -> Option<DropdownUiDispatch<&'static str>> {
        let options = self.options(viewport, desktop, reduced_motion)?;
        Some(self.menu.handle_command(options, command))
    }

    pub fn input(
        &mut self,
        input: Input,
        tree: &mut UiTree,
        viewport: Size,
        desktop: bool,
        reduced_motion: bool,
        pointer: PointerDevice,
    ) -> Option<DropdownUiDispatch<&'static str>> {
        let options = self.options(viewport, desktop, reduced_motion)?;
        let visible_anchor = self.anchor?.intersection(self.clip?);
        let on_trigger = match &input {
            Input::Pointer { x, y } | Input::PointerButton { x, y, .. } => {
                visible_anchor.contains(*x, *y)
            }
            _ => false,
        };
        if !self.active() && !on_trigger {
            return None;
        }
        if self.active() && matches!(pointer, PointerDevice::Touch | PointerDevice::Stylus) {
            let touch = match &input {
                Input::PointerButton { x, y, phase } => Some((
                    if *phase == Phase::Down {
                        DropdownTouchPhase::Started
                    } else {
                        DropdownTouchPhase::Ended
                    },
                    *x,
                    *y,
                )),
                Input::Pointer { x, y } => Some((DropdownTouchPhase::Moved, *x, *y)),
                Input::PointerCancel => Some((DropdownTouchPhase::Cancelled, 0.0, 0.0)),
                _ => None,
            };
            if let Some((phase, x, y)) = touch {
                return Some(self.menu.dispatch_touch(tree, options, 0, phase, x, y));
            }
        }
        Some(self.menu.dispatch_input(tree, options, input))
    }

    pub fn apply(&mut self, result: DropdownUiDispatch<&'static str>) -> Option<Command> {
        if let Some(DropdownOutput::Selected(value)) = result.output {
            self.menu.value = Some(value);
        }
        if result.focus.is_some() {
            self.focus = result.focus;
        }
        result.host_command
    }

    pub fn focus_after_layout(&mut self, tree: &mut UiTree) -> Result<(), UiError> {
        if let Some(key) = self.focus.take() {
            tree.focus(&key)?;
        }
        Ok(())
    }
}
