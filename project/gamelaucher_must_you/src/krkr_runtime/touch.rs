//! Input dispatch shared by all KRKR titles. Matches the Flutter EngineSurface
//! pointer profiles and uses the engine's physical surface coordinates.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use rustui::platform::TouchPhase;

use super::{KrkrRuntimePhase, KrkrRuntimeUi};
use crate::krkr_engine::{INPUT_POINTER_DOWN, INPUT_POINTER_MOVE, INPUT_POINTER_UP, pointer_input};

const PRIMARY: i32 = 0x08;
type Point = (f64, f64);

struct Contact {
    started: Instant,
    origin: Point,
    previous: Point,
    position: Point,
    residual: Point,
    travel: f64,
    dragging: bool,
}

#[derive(Default)]
pub(super) struct TouchInput {
    contacts: HashMap<u64, Contact>,
    pub(super) cursor: Option<Point>,
    surface: (u32, u32),
}

impl TouchInput {
    fn resize(&mut self, size: (u32, u32)) {
        let old = self.surface;
        if old == size {
            return;
        }
        self.surface = size;
        let remap = |value: f64, from: u32, to: u32| {
            (value / f64::from(from.max(1)) * f64::from(to))
                .clamp(0.0, f64::from(to.saturating_sub(1)))
        };
        let position = |p: Point| (remap(p.0, old.0, size.0), remap(p.1, old.1, size.1));
        self.cursor = self.cursor.map(position);
        for contact in self.contacts.values_mut() {
            contact.position = position(contact.position);
            contact.residual = (0.0, 0.0);
        }
    }
}

impl KrkrRuntimeUi {
    pub(super) fn on_surface_touch(
        &mut self,
        id: u64,
        phase: TouchPhase,
        local: Point,
        viewport: (f32, f32),
        scale: f64,
    ) {
        self.cursor_logical = local;
        if self.phase != KrkrRuntimePhase::Running {
            return;
        }
        let started = phase == TouchPhase::Started;
        // A contact belongs to the target where it started. Do not leave a
        // pressed game button behind when the pointer crosses the overlay.
        if started && self.overlay_can_capture_pointer(viewport.0, viewport.1) {
            return;
        }
        let mode = self.settings.touch_mode.as_str();
        let relative = mode != "direct";
        let dragging = matches!(mode, "direct" | "relative");
        let (x, y, sx, sy) =
            self.map_pointer_to_surface(local.0, local.1, viewport.0, viewport.1, scale);
        let size = self.current_surface_size().unwrap_or(self.viewport);
        self.touch.resize(size);
        if started {
            let position = if relative {
                self.touch
                    .cursor
                    .unwrap_or((f64::from(size.0) / 2.0, f64::from(size.1) / 2.0))
            } else {
                (x, y)
            };
            self.touch.contacts.insert(
                id,
                Contact {
                    started: Instant::now(),
                    origin: local,
                    previous: local,
                    position,
                    residual: (0.0, 0.0),
                    travel: 0.0,
                    dragging,
                },
            );
        }
        let Some(contact) = self.touch.contacts.get_mut(&id) else {
            return;
        };
        let previous = contact.position;
        contact.travel = contact
            .travel
            .max((local.0 - contact.origin.0).hypot(local.1 - contact.origin.1));
        let ended = matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled);
        if !relative {
            contact.position = (x, y);
        } else if phase == TouchPhase::Moved {
            let dx = (local.0 - contact.previous.0) * sx + contact.residual.0;
            let dy = (local.1 - contact.previous.1) * sy + contact.residual.1;
            if dx.hypot(dy) < self.settings.touch_dead_zone {
                contact.residual = (dx, dy);
            } else {
                let sensitivity = self.settings.touch_sensitivity;
                contact.position = (
                    (previous.0 + dx * sensitivity).clamp(0.0, f64::from(size.0.saturating_sub(1))),
                    (previous.1 + dy * sensitivity).clamp(0.0, f64::from(size.1.saturating_sub(1))),
                );
                contact.residual = (0.0, 0.0);
            }
        }
        contact.previous = local;
        let (px, py) = contact.position;
        let click = phase == TouchPhase::Ended
            && matches!(mode, "trackpad" | "gesture")
            && contact.travel <= 12.0
            && contact.started.elapsed() <= Duration::from_millis(240);
        if relative {
            self.touch.cursor = Some(contact.position);
        }
        if ended {
            self.touch.contacts.remove(&id);
        }
        let pointer = id as i32;
        if click {
            for kind in [INPUT_POINTER_DOWN, INPUT_POINTER_UP] {
                self.send_input(pointer_input(kind, px, py, 0.0, 0.0, pointer, 0, PRIMARY));
            }
        } else if dragging || phase == TouchPhase::Moved {
            let event_type = match phase {
                TouchPhase::Started => INPUT_POINTER_DOWN,
                TouchPhase::Moved => INPUT_POINTER_MOVE,
                TouchPhase::Ended | TouchPhase::Cancelled => INPUT_POINTER_UP,
            };
            self.send_input(pointer_input(
                event_type,
                px,
                py,
                px - previous.0,
                py - previous.1,
                pointer,
                0,
                if dragging { PRIMARY } else { 0 },
            ));
        }
    }

    pub(super) fn release_touches(&mut self) {
        for (id, contact) in std::mem::take(&mut self.touch.contacts) {
            if contact.dragging {
                let (x, y) = contact.position;
                self.send_input(pointer_input(
                    INPUT_POINTER_UP,
                    x,
                    y,
                    0.0,
                    0.0,
                    id as i32,
                    0,
                    PRIMARY,
                ));
            }
        }
    }
}
