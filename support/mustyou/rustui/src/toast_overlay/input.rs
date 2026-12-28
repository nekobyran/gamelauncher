use super::{Instant, ToastOverlay};
use std::{collections::VecDeque, time::Duration};
use ui_core::{Input, KeyInput, Phase};
use ui_material3::Theme;
use ui_render::CpuRenderer;

pub(super) struct ToastPointer {
    id: u64,
    x: f32,
    y: f32,
    drag_origin: Option<f32>,
    width: f64,
    rect: ui_render::Rect,
    samples: VecDeque<(Instant, f32, f32)>,
}

impl ToastPointer {
    fn record(&mut self, x: f32, y: f32) {
        if self.samples.len() == 20 {
            self.samples.pop_front();
        }
        self.samples.push_back((Instant::now(), x, y));
    }

    fn velocity(&self) -> (f64, f64) {
        let Some(&(newest, _, _)) = self.samples.back() else {
            return (0.0, 0.0);
        };
        if newest.elapsed() > Duration::from_millis(40) {
            return (0.0, 0.0);
        }
        let mut matrix = [[0.0; 5]; 3];
        let mut count = 0;
        let mut previous = newest;
        for &(at, x, y) in self.samples.iter().rev() {
            if newest.duration_since(at) > Duration::from_millis(100)
                || previous.duration_since(at) > Duration::from_millis(40)
            {
                break;
            }
            previous = at;
            let t = -newest.duration_since(at).as_secs_f64() * 1000.0;
            let terms = [1.0, t, t * t];
            for row in 0..3 {
                for col in 0..3 {
                    matrix[row][col] += terms[row] * terms[col];
                }
                matrix[row][3] += terms[row] * f64::from(x);
                matrix[row][4] += terms[row] * f64::from(y);
            }
            count += 1;
        }
        if count < 3 {
            return (0.0, 0.0);
        }
        for col in 0..3 {
            let pivot = (col..3)
                .max_by(|a, b| matrix[*a][col].abs().total_cmp(&matrix[*b][col].abs()))
                .unwrap();
            matrix.swap(col, pivot);
            let divisor = matrix[col][col];
            if divisor.abs() < 1e-12 {
                return (0.0, 0.0);
            }
            for j in col..5 {
                matrix[col][j] /= divisor;
            }
            for row in 0..3 {
                if row != col {
                    let factor = matrix[row][col];
                    for j in col..5 {
                        matrix[row][j] -= factor * matrix[col][j];
                    }
                }
            }
        }
        (matrix[1][3] * 1000.0, matrix[1][4] * 1000.0)
    }
}

impl ToastOverlay {
    pub(super) fn toast_input(
        &mut self,
        input: &Input,
        theme: &Theme,
        text: &mut CpuRenderer,
    ) -> bool {
        match *input {
            Input::PointerButton {
                x,
                y,
                phase: Phase::Down,
            } => {
                let Some((id, _, rect)) = self.toast_semantics.iter().rev().find(|(_, _, rect)| {
                    f64::from(x) >= rect.x0
                        && f64::from(x) <= rect.x1
                        && f64::from(y) >= rect.y0
                        && f64::from(y) <= rect.y1
                }) else {
                    self.clear_focus();
                    return false;
                };
                self.toast_focused = Some(*id);
                self.toast_pointer = Some(ToastPointer {
                    id: *id,
                    x,
                    y,
                    drag_origin: None,
                    width: rect.width(),
                    rect: *rect,
                    samples: VecDeque::from([(Instant::now(), x, y)]),
                });
                true
            }
            Input::Pointer { x, y } => {
                let Some(pointer) = &mut self.toast_pointer else {
                    return false;
                };
                pointer.record(x, y);
                if pointer.drag_origin.is_none() {
                    let dx = x - pointer.x;
                    let dy = y - pointer.y;
                    if dx.abs() > 18.0 && dx.abs() > dy.abs() {
                        pointer.drag_origin = Some(x);
                    }
                }
                if let Some(origin) = pointer.drag_origin {
                    self.toast_host
                        .drag(pointer.id, f64::from(x - origin), false);
                }
                true
            }
            Input::PointerButton {
                x,
                y,
                phase: Phase::Up,
            } => {
                let Some(pointer) = self.toast_pointer.take() else {
                    return false;
                };
                if pointer.drag_origin.is_some() {
                    let (velocity_x, velocity_y) = pointer.velocity();
                    self.toast_host.end_drag_with_velocity(
                        &mut self.toasts.controller().borrow_mut(),
                        pointer.id,
                        pointer.width,
                        velocity_x,
                        velocity_y,
                    );
                } else if pointer
                    .rect
                    .contains(ui_render::Point::new(f64::from(x), f64::from(y)))
                {
                    self.open_toast_detail(pointer.id, pointer.rect, theme, text);
                }
                true
            }
            Input::Key {
                key: KeyInput::Enter | KeyInput::Space,
                ..
            } => {
                let Some((id, _, rect)) = self
                    .toast_semantics
                    .iter()
                    .find(|(id, _, _)| Some(*id) == self.toast_focused)
                else {
                    return false;
                };
                self.open_toast_detail(*id, *rect, theme, text);
                true
            }
            Input::PointerCancel | Input::LoseFocus => {
                if matches!(input, Input::LoseFocus) {
                    self.clear_focus();
                }
                if let Some(pointer) = self.toast_pointer.take() {
                    self.toast_host.cancel_drag(pointer.id, pointer.width);
                    return !matches!(input, Input::LoseFocus);
                }
                false
            }
            _ => false,
        }
    }
}
