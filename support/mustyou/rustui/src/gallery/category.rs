use std::time::Duration;

use ui_core::{Bounds, Command, Input, KeyInput, Phase, UiTree, View};
use ui_flutterdesign::layouts::{AppCategory, AppCategoryBar, AppCategoryBarViewOptions};
use ui_material3::{Theme, measure_styled};
use ui_render::CpuRenderer;

pub(super) const BAR_KEY: &str = "reference.categories";
const STRIP_KEY: &str = "reference.categories:tabs";

#[derive(Clone, Copy)]
enum StripDrag {
    Pending { x: f32, y: f32 },
    Scrolling { last_x: f32 },
    Indicator { origin: f32 },
}

pub(super) struct CategoryPreview {
    bar: AppCategoryBar,
    mounted: Option<View>,
    bounds: Option<Bounds>,
    pending_focus: Option<String>,
    clock: Duration,
    drag: Option<StripDrag>,
}

impl Default for CategoryPreview {
    fn default() -> Self {
        let categories = [
            ("overview", "Overview"),
            ("appearance", "Appearance"),
            ("notifications", "Notifications"),
            ("privacy", "Privacy"),
            ("keyboard", "Keyboard"),
            ("storage", "Storage"),
            ("advanced", "Advanced"),
        ]
        .into_iter()
        .map(|(key, label)| AppCategory {
            key: key.into(),
            label: label.into(),
        })
        .collect();
        Self {
            bar: AppCategoryBar::new(BAR_KEY, categories, 0),
            mounted: None,
            bounds: None,
            pending_focus: None,
            clock: Duration::ZERO,
            drag: None,
        }
    }
}

impl CategoryPreview {
    pub(super) fn mount(
        &mut self,
        width: f32,
        desktop: bool,
        theme: &Theme,
        text: &mut CpuRenderer,
    ) {
        let format = AppCategoryBar::label_format(desktop);
        let size = AppCategoryBar::label_size(desktop);
        let mut height: f32 = 0.0;
        let widths: Vec<_> = self
            .bar
            .categories
            .iter()
            .map(|item| {
                let measured = measure_styled(text, theme, &item.label, size, None, Some(format));
                height = height.max(measured.height);
                f64::from(measured.width)
            })
            .collect();
        self.mounted = Some(self.bar.view_scrolling(
            &AppCategoryBarViewOptions {
                width: f64::from(width),
                label_widths: &widths,
                max_label_height: f64::from(height),
                desktop,
                rtl: false,
                actions_width: 0.0,
                transparent_window: false,
            },
            Vec::new(),
        ));
    }

    pub(super) fn view(&self, desktop: bool) -> View {
        self.mounted
            .clone()
            .unwrap_or_else(|| self.bar.view(desktop, 20.0, false, Vec::new()))
    }

    pub(super) fn selected_label(&self) -> &str {
        &self.bar.categories[self.bar.selected_index].label
    }

    pub(super) fn command(&mut self, command: &Command, reduce_motion: bool) -> bool {
        let Some(index) = self.bar.handle_command(command) else {
            return false;
        };
        self.bar.set_selected(index, reduce_motion);
        true
    }

    pub(super) fn key(&mut self, key: KeyInput, tree: &UiTree, reduce_motion: bool) -> bool {
        let tab_has_focus = tree
            .focused_key()
            .is_some_and(|key| key.starts_with("reference.categories:category:"));
        if !tab_has_focus {
            return false;
        }
        if let Some(index) = self.bar.key_navigation(key, false) {
            self.bar.set_selected(index, reduce_motion);
            self.pending_focus = Some(self.bar.tab_key(index));
        }
        true
    }

    pub(super) fn advance(&mut self, elapsed: Duration, reduce_motion: bool) -> bool {
        self.clock = self.clock.saturating_add(elapsed);
        let moving = self.bar.needs_animation();
        if moving {
            self.bar.advance(elapsed, reduce_motion);
        }
        moving
    }

    pub(super) fn observe(&mut self, tree: &UiTree) -> Option<String> {
        self.bounds = tree
            .bounds_and_clip(STRIP_KEY)
            .map(|(bounds, clip)| bounds.intersection(clip));
        let key = self.pending_focus.as_ref()?;
        if tree
            .node_snapshot(key)
            .is_some_and(|n| !n.disabled && !n.semantics_excluded)
        {
            self.pending_focus.take()
        } else {
            None
        }
    }

    pub(super) fn is_dragging(&self) -> bool {
        matches!(
            self.drag,
            Some(StripDrag::Scrolling { .. } | StripDrag::Indicator { .. })
        )
    }

    pub(super) fn cancel_gesture(&mut self) {
        if matches!(self.drag, Some(StripDrag::Indicator { .. })) {
            self.bar.end_drag(true);
        }
        self.drag = None;
        self.pending_focus = None;
    }

    /// Keeps vertical panning in the parent scroll view, and cancels a tap
    /// when the category strip claims the horizontal pointer movement.
    pub(super) fn pointer(&mut self, input: &Input, touch: bool, reduced: bool) -> bool {
        match *input {
            Input::PointerButton {
                x,
                y,
                phase: Phase::Down,
            } => {
                if !touch && let Some(bounds) = self.bounds.filter(|bounds| bounds.contains(x, y)) {
                    let local = f64::from(x - bounds.x);
                    if self.bar.mouse_drag_contains(local) && self.bar.begin_drag(local, reduced) {
                        self.drag = Some(StripDrag::Indicator { origin: bounds.x });
                        return true;
                    }
                }
                self.drag = self
                    .bounds
                    .filter(|bounds| bounds.contains(x, y))
                    .map(|_| StripDrag::Pending { x, y });
                false
            }
            Input::Pointer { x, y } => match self.drag {
                Some(StripDrag::Indicator { origin }) => {
                    if let Some(index) = self.bar.drag_to(f64::from(x - origin)) {
                        self.bar.set_selected(index, reduced);
                    }
                    true
                }
                Some(StripDrag::Pending {
                    x: start_x,
                    y: start_y,
                }) => {
                    let dx = x - start_x;
                    if dx.abs() < 8.0 || dx.abs() <= (y - start_y).abs() {
                        return false;
                    }
                    self.bar.scroll_by_drag(f64::from(dx));
                    self.drag = Some(StripDrag::Scrolling { last_x: x });
                    true
                }
                Some(StripDrag::Scrolling { last_x }) => {
                    self.bar.scroll_by_drag(f64::from(x - last_x));
                    self.drag = Some(StripDrag::Scrolling { last_x: x });
                    true
                }
                None => false,
            },
            Input::PointerButton {
                phase: Phase::Up, ..
            } => match self.drag.take() {
                Some(StripDrag::Indicator { .. }) => {
                    if let Some(index) = self.bar.end_drag(reduced) {
                        self.bar.set_selected(index, reduced);
                    }
                    true
                }
                Some(StripDrag::Scrolling { .. }) => true,
                _ => false,
            },
            Input::PointerCancel | Input::LoseFocus => {
                self.cancel_gesture();
                false
            }
            _ => false,
        }
    }

    pub(super) fn wheel(&mut self, x: f32, y: f32, delta: f32, reduce_motion: bool) -> bool {
        if !self.bounds.is_some_and(|bounds| bounds.contains(x, y)) {
            return false;
        }
        if let Some(index) = self.bar.wheel(f64::from(delta), self.clock) {
            self.bar.set_selected(index, reduce_motion);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_slot_drag_changes_category_without_scrolling_the_strip() {
        let mut preview = CategoryPreview::default();
        let widths = vec![40.; preview.bar.categories.len()];
        preview.bar.view_scrolling(
            &AppCategoryBarViewOptions {
                width: 240.,
                label_widths: &widths,
                max_label_height: 18.,
                desktop: true,
                rtl: false,
                actions_width: 0.,
                transparent_window: false,
            },
            Vec::new(),
        );
        preview.bounds = Some(Bounds::new(100., 80., 240., 40.));
        let down = Input::PointerButton {
            x: 142.,
            y: 100.,
            phase: Phase::Down,
        };
        assert!(preview.pointer(&down, false, false));
        assert!(preview.pointer(&Input::Pointer { x: 202., y: 100. }, false, false));
        assert_eq!(preview.selected_label(), "Appearance");
        assert_eq!(preview.bar.scroll_offset(), 0.);
        assert!(preview.pointer(
            &Input::PointerButton {
                x: 202.,
                y: 100.,
                phase: Phase::Up
            },
            false,
            false
        ));
        assert!(!preview.is_dragging());
        assert!(!preview.pointer(&down, true, false));
        assert!(preview.pointer(&Input::Pointer { x: 108., y: 100. }, true, false));
        assert_eq!(preview.bar.scroll_offset(), 34.);
    }
}
