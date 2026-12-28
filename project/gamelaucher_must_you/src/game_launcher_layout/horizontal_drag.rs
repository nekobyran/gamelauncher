//! Decide between a horizontal strip drag, a page scroll, and a tap.
use crate::settings_ui::SettingsCategoryInput;
use rustui::{
    core::{Bounds, Input, Phase},
    flutterdesign::feedback::AppScrollZone,
};

enum Drag {
    Pending(f32, f32),
    Scrolling(f32),
}

#[derive(Default)]
pub(crate) struct HorizontalDrag {
    drag: Option<Drag>,
}

impl HorizontalDrag {
    pub(crate) fn intercept(
        &mut self,
        input: &Input,
        bounds: Bounds,
        zone: &mut AppScrollZone,
    ) -> SettingsCategoryInput {
        use SettingsCategoryInput::*;
        if zone.maximum() <= 0.0 {
            self.drag = None;
            return Pass;
        }
        match *input {
            Input::PointerButton {
                phase: Phase::Down,
                x,
                y,
            } => {
                self.drag = bounds.contains(x, y).then_some(Drag::Pending(x, y));
                Pass
            }
            Input::Pointer { x, y } => match self.drag {
                Some(Drag::Pending(start_x, start_y)) => {
                    let dx = x - start_x;
                    let dy = y - start_y;
                    if dy.abs() >= 8.0 && dy.abs() >= dx.abs() {
                        self.drag = None;
                        return Pass;
                    }
                    if dx.abs() < 8.0 {
                        return Pass;
                    }
                    self.drag = Some(Drag::Scrolling(x));
                    if zone.delta(dx, dy, false) {
                        CancelPointerAndRebuild
                    } else {
                        CancelPointer
                    }
                }
                Some(Drag::Scrolling(last)) => {
                    self.drag = Some(Drag::Scrolling(x));
                    if zone.delta(x - last, 0.0, false) {
                        Rebuild
                    } else {
                        Consumed
                    }
                }
                None => Pass,
            },
            Input::PointerButton {
                phase: Phase::Up, ..
            } => match self.drag.take() {
                Some(Drag::Scrolling(_)) => Consumed,
                _ => Pass,
            },
            Input::PointerCancel | Input::LoseFocus => {
                self.drag = None;
                Pass
            }
            _ => Pass,
        }
    }
}
