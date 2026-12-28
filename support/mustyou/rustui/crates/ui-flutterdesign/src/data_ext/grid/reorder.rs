use super::{AppDataGrid, AppGridEvent, AppMotionTokens, Duration};
use ui_core::{Input, KeyInput, Phase, Snapshot};

pub(super) struct ColumnDrag {
    pub source: usize,
    pub offsets: Vec<f32>,
    start: f32,
    origin: f32,
}

impl AppDataGrid {
    /// While captured, Escape cancels the column drag before page navigation.
    pub fn is_dragging_column(&self) -> bool {
        self.drag_state.is_some() || self.resize.active()
    }

    /// Forward pointer and key events before ordinary clicks. Resize is
    /// independent of reordering. Drop zones stay fixed during a reorder.
    pub fn column_input(
        &mut self,
        base: &str,
        input: &Input,
        snapshot: &Snapshot,
        reduced: bool,
    ) -> Option<AppGridEvent> {
        if self.drag_state.is_none() {
            let captured = self.resize.active();
            let change = self.resize_input(base, input, snapshot);
            if captured || self.resize.active() || change.is_some() {
                return change;
            }
        }
        if !self.reorderable {
            self.drag_state = None;
            return None;
        }
        let (x, y, release) = match *input {
            Input::PointerButton {
                phase: Phase::Down,
                x,
                y,
            } => {
                self.drag_state = None;
                let prefix = format!("{base}.grip.");
                let id = snapshot.nodes.iter().rev().find_map(|node| {
                    node.bounds
                        .contains(x, y)
                        .then(|| node.key.strip_prefix(&prefix))
                        .flatten()
                })?;
                let source = self.columns.iter().position(|c| c.id == id)?;
                let offsets = (0..self.columns.len())
                    .map(|col| self.offset(col))
                    .collect::<Vec<_>>();
                self.drag_state = Some(ColumnDrag {
                    source,
                    start: x,
                    origin: offsets[source],
                    offsets,
                });
                return None;
            }
            Input::Pointer { x, y } => (x, y, false),
            Input::PointerButton {
                phase: Phase::Up,
                x,
                y,
            } => (x, y, true),
            Input::Key {
                key: KeyInput::Escape,
                ..
            }
            | Input::PointerCancel
            | Input::PointerLeft
            | Input::LoseFocus => {
                self.cancel_column_drag(reduced);
                return None;
            }
            _ => return None,
        };
        let source = self.drag_state.as_ref()?.source;
        let key = format!("{base}.moves");
        let Some(strip) = snapshot
            .nodes
            .iter()
            .find(|n| n.key == key)
            .map(|n| n.bounds)
        else {
            self.cancel_column_drag(reduced);
            return None;
        };
        if !strip.contains(x, y) {
            if release {
                self.cancel_column_drag(reduced);
            }
            return None;
        }
        let logical = if self.rtl {
            strip.right() - x
        } else {
            x - strip.x
        };
        let before = self.positions();
        let to = self
            .display
            .iter()
            .position(|&col| logical < before[col] + self.columns[col].width)
            .unwrap_or(self.display.len() - 1);
        let from = self.display.iter().position(|&col| col == source)?;
        let sign = if self.rtl { -1. } else { 1. };
        let drag = self.drag_state.as_mut()?;
        let width = self.columns[source].width;
        let dx = drag.origin + x - drag.start;
        let min = -before[source];
        drag.offsets[source] = sign * (sign * dx).clamp(min, (strip.width - width + min).max(min));
        for (pos, &col) in self.display.iter().enumerate() {
            if col == source {
                continue;
            }
            drag.offsets[col] = if from < pos && pos <= to {
                -sign * width
            } else if to <= pos && pos < from {
                sign * width
            } else {
                0.
            };
        }
        if !release {
            return None;
        }
        if from == to {
            self.cancel_column_drag(reduced);
            return None;
        }
        let id = self.columns[source].id.clone();
        let event = self.move_column(&id, to);
        if reduced {
            self.advance(Duration::ZERO, true);
        }
        event
    }

    fn cancel_column_drag(&mut self, reduced: bool) {
        if let Some(drag) = self.drag_state.take() {
            let sign = if self.rtl { -1. } else { 1. };
            self.offsets = drag.offsets.into_iter().map(|dx| sign * dx).collect();
            self.elapsed = if reduced {
                AppMotionTokens::GRID_REFLOW_DURATION
            } else {
                Duration::ZERO
            };
        }
    }
}
