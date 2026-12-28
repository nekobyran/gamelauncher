use super::{AppDataGrid, AppGridEvent};
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use ui_core::{Input, KeyInput, Phase, Snapshot};
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

struct Capture {
    column: usize,
    start_x: f32,
    start_y: f32,
    initial: f32,
    moved: bool,
}

#[derive(Default)]
pub(super) struct ResizeState {
    capture: Option<Capture>,
    tap: Option<(usize, f32, f32, Instant)>,
}

impl ResizeState {
    pub(super) fn active(&self) -> bool {
        self.capture.is_some()
    }
}

impl AppDataGrid {
    pub(super) fn resize_input(
        &mut self,
        base: &str,
        input: &Input,
        snapshot: &Snapshot,
    ) -> Option<AppGridEvent> {
        match *input {
            Input::PointerButton {
                phase: Phase::Down,
                x,
                y,
            } => {
                let prefix = format!("{base}.resize.");
                let id = snapshot.nodes.iter().rev().find_map(|node| {
                    let id = node.key.strip_prefix(&prefix)?;
                    node.bounds.contains(x, y).then_some(id)
                });
                self.resize.capture = None;
                let Some(id) = id else {
                    self.resize.tap = None;
                    return None;
                };
                let column = self.columns.iter().position(|c| c.id == id)?;
                self.resize.capture = Some(Capture {
                    column,
                    start_x: x,
                    start_y: y,
                    initial: self.columns[column].width,
                    moved: false,
                });
                None
            }
            Input::Pointer { x, y }
            | Input::PointerButton {
                phase: Phase::Up,
                x,
                y,
            } => {
                let capture = self.resize.capture.as_mut()?;
                let column = capture.column;
                let dx = x - capture.start_x;
                let dy = y - capture.start_y;
                capture.moved |= dx.abs() >= 1. || dy.abs() >= 4.;
                let released = matches!(input, Input::PointerButton { .. });
                if !capture.moved {
                    if !released {
                        return None;
                    }
                    self.resize.capture = None;
                    let now = Instant::now();
                    if let Some((last, px, py, at)) = self.resize.tap.take()
                        && last == column
                        && now.duration_since(at) <= Duration::from_millis(300)
                        && (px - x).abs() <= 4.
                        && (py - y).abs() <= 4.
                    {
                        let id = self.columns[column].id.clone();
                        return self.resize_key(&id, KeyInput::Home, false);
                    }
                    self.resize.tap = Some((column, x, y, now));
                    return None;
                }
                // Anchor to the original width, so fractional pointer updates
                // and overshooting the minimum never accumulate rounding error.
                let width = (capture.initial + if self.rtl { -dx } else { dx })
                    .round()
                    .max(48.);
                self.resize.tap = None;
                if released {
                    self.resize.capture = None;
                }
                let col = &mut self.columns[column];
                if col.width == width {
                    return None;
                }
                col.width = width;
                Some(AppGridEvent::Resized(col.id.clone()))
            }
            Input::PointerCancel
            | Input::PointerLeft
            | Input::LoseFocus
            | Input::Key {
                key: KeyInput::Escape,
                ..
            } => {
                self.resize.tap = None;
                let capture = self.resize.capture.take()?;
                let col = &mut self.columns[capture.column];
                if col.width == capture.initial {
                    return None;
                }
                col.width = capture.initial;
                Some(AppGridEvent::Resized(col.id.clone()))
            }
            Input::Key {
                key,
                shift,
                shortcut: false,
            } if !self.resize.active() => {
                self.resize.tap = None;
                let prefix = format!("{base}.resize.");
                let node = snapshot.nodes.iter().find(|node| node.focused)?;
                self.resize_key(node.key.strip_prefix(&prefix)?, key, shift)
            }
            _ => None,
        }
    }
}
