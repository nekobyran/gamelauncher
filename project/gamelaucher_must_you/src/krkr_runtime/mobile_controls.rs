//! The same applied profile, command names and macro interpreter as the editor.
use super::*;
use crate::{
    runtime_overlay::virtual_keys_for_action,
    virtual_control_macro_runtime::{execute_macro, spawn_cancel_token},
    virtual_controls::{
        PointerAction, VirtualControlElement as Element, VirtualControlElementType as Kind,
        VirtualControlMacro, VirtualControlStore, is_action_valid, resolve_pointer_action,
    },
};
use rustui::{core::Bounds, platform::TouchPhase};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

enum MacroEvent {
    Key(i32, bool),
    Pointer(u8, i32, i32),
    Click,
}

struct RunningMacro {
    cancel: Arc<AtomicBool>,
    events: mpsc::Receiver<MacroEvent>,
}

impl Drop for RunningMacro {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

struct Contact {
    index: usize,
    origin: (f32, f32),
    last: (f32, f32),
    travel: f32,
    started: Instant,
    keys: Vec<i32>,
    button: Option<i32>,
    repeat: Option<Instant>,
    down: bool,
}

#[derive(Default)]
pub(super) struct Controls {
    contacts: HashMap<u64, Contact>,
    macros: HashMap<usize, RunningMacro>,
    held: HashMap<i32, usize>,
    buttons: HashMap<i32, usize>,
}

fn size(viewport: (f32, f32), settings: &AppSettings) -> (f32, f32, f32) {
    let edge = settings.virtual_controls_safe_margin as f32;
    (
        edge,
        (viewport.0 - 2.0 * edge).max(1.0),
        (viewport.1 - 2.0 * edge).max(1.0),
    )
}

fn rect(item: &Element, viewport: (f32, f32), settings: &AppSettings) -> Bounds {
    let (edge, w, h) = size(viewport, settings);
    let scale = settings.virtual_controls_scale as f32;
    let width = (w * item.width as f32 * scale).max(48.0);
    let height = (h * item.height as f32 * scale).max(48.0);
    let x = edge + (w * item.x as f32).clamp(0.0, (w - width).max(0.0));
    let y = edge + (h * item.y as f32).clamp(0.0, (h - height).max(0.0));
    Bounds::new(x, y, width, height)
}

fn directions(action: &str, box_: Bounds, point: (f32, f32)) -> Vec<i32> {
    let dx = point.0 - box_.x - box_.width / 2.0;
    let dy = point.1 - box_.y - box_.height / 2.0;
    let dead = box_.width.min(box_.height) * 0.16;
    let [left, right, up, down] = if action.eq_ignore_ascii_case("wasd") {
        [65, 68, 87, 83]
    } else {
        [37, 39, 38, 40]
    };
    [
        (dx <= -dead, left),
        (dx >= dead, right),
        (dy <= -dead, up),
        (dy >= dead, down),
    ]
    .into_iter()
    .filter_map(|(active, key)| active.then_some(key))
    .collect()
}

// All contacts and macros share a keyboard. Release the final owner only.
fn transition(held: &mut HashMap<i32, usize>, code: i32, down: bool) -> bool {
    if down {
        let count = held.entry(code).or_default();
        *count += 1;
        *count == 1
    } else if let Some(count) = held.get_mut(&code) {
        *count -= 1;
        if *count == 0 {
            held.remove(&code);
            true
        } else {
            false
        }
    } else {
        false
    }
}

impl KrkrRuntimeUi {
    pub(super) fn render_controls(
        &self,
        layers: &mut Vec<View>,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) {
        for (index, element) in self.overlay.virtual_profile.elements.iter().enumerate() {
            if !is_action_valid(element.r#type, &element.action) {
                continue;
            }
            let b = rect(element, (width, height), &self.settings);
            let active = self
                .mobile
                .controls
                .contacts
                .values()
                .any(|v| v.index == index)
                || self.mobile.controls.macros.contains_key(&index);
            let id = format!("krkr.controls.{}", element.id);
            let radius = b.width.min(b.height) * element.corner_radius_ratio as f32 / 2.0;
            let mut items = Vec::new();
            let mut caption = |key: &str, text: &str, x: f32, y: f32| {
                let format = TextFormat {
                    weight: 500.0,
                    overflow: TextOverflow::Ellipsis,
                    platform_even_leading: true,
                    ..Default::default()
                };
                let m = measure_styled(font, theme, text, 14.0, None, Some(format));
                let w = (m.width.ceil() + 1.0).min(b.width);
                items.push(
                    View::new(
                        format!("{id}.{key}"),
                        Widget::Text {
                            text: text.to_owned(),
                            size: 14.0,
                            color: ColorRole::OnSurface,
                            heading: false,
                        },
                    )
                    .with_text_format(format)
                    .with_layout(Layout {
                        width: Some(w),
                        height: Some(m.height),
                        absolute: Some(AbsolutePosition {
                            left: (b.width * x - w / 2.0).max(0.0),
                            top: (b.height * y - m.height / 2.0).max(0.0),
                        }),
                        ..Layout::default()
                    }),
                );
            };
            if matches!(element.r#type, Kind::Dpad | Kind::Joystick) {
                for (key, text, x, y) in [
                    ("up", "▲", 0.5, 0.2),
                    ("down", "▼", 0.5, 0.8),
                    ("left", "◀", 0.2, 0.5),
                    ("right", "▶", 0.8, 0.5),
                ] {
                    caption(key, text, x, y);
                }
            }
            if element.r#type == Kind::Joystick {
                let size = (b.width.min(b.height) * 0.25).min(20.0);
                let icon = crate::virtual_control_icons::surface_icon(element)
                    .unwrap_or(MaterialIcon::SportsEsportsOutlined);
                items.push(
                    View::new(
                        format!("{id}.icon"),
                        Widget::Icon { icon, size, color: ColorRole::OnSurface },
                    )
                    .with_layout(Layout {
                        width: Some(size),
                        height: Some(size),
                        absolute: Some(AbsolutePosition {
                            left: (b.width - size) / 2.0,
                            top: (b.height - size) / 2.0,
                        }),
                        ..Default::default()
                    })
                    .with_semantics_excluded(),
                );
            } else if element.r#type != Kind::Dpad {
                items = crate::virtual_control_icons::preview_content(
                    &id, element, b.width, b.height, ColorRole::OnSurface,
                );
            }
            let mut surface = View::new(
                id,
                Widget::Surface {
                    color: if active {
                        ColorRole::PrimaryContainer
                    } else {
                        ColorRole::SurfaceContainerHigh
                    },
                    radius,
                },
            )
            .with_layout(Layout {
                width: Some(b.width),
                height: Some(b.height),
                absolute: Some(AbsolutePosition {
                    left: b.x,
                    top: b.y,
                }),
                ..Layout::default()
            })
            .with_opacity(
                (self.settings.virtual_controls_opacity * element.opacity).clamp(0.15, 1.0) as f32,
            )
            .with_children(items);
            if self.settings.virtual_controls_edit_mode_enabled {
                surface = surface.with_surface_border(ColorRole::Primary, 2.0, 1.0);
            }
            layers.push(surface);
        }
    }

    fn control_key(&mut self, vk: i32, down: bool) {
        let key = krkr_engine::logical_key_from_virtual_key(vk);
        if key != 0 && transition(&mut self.mobile.controls.held, key, down) {
            self.send_logical_key(key, down);
        }
    }

    fn control_pointer(&mut self, kind: u32, button: i32, dx: f64, dy: f64) {
        let (w, h) = self.current_surface_size().unwrap_or(self.viewport);
        let p = self
            .touch
            .cursor
            .unwrap_or((f64::from(w) * 0.5, f64::from(h) * 0.5));
        let pos = if kind == INPUT_POINTER_MOVE {
            (
                (p.0 + dx).clamp(0.0, f64::from(w.saturating_sub(1))),
                (p.1 + dy).clamp(0.0, f64::from(h.saturating_sub(1))),
            )
        } else {
            p
        };
        self.touch.cursor = Some(pos);
        let flags = self.mobile.controls.buttons.keys().fold(0, |a, b| {
            a | match b {
                0 => 8,
                1 => 16,
                2 => 32,
                _ => 0,
            }
        });
        self.send_input(pointer_input(kind, pos.0, pos.1, dx, dy, 0, button, flags));
    }

    fn control_button(&mut self, button: i32, down: bool) {
        if transition(&mut self.mobile.controls.buttons, button, down) {
            self.control_pointer(
                if down {
                    INPUT_POINTER_DOWN
                } else {
                    INPUT_POINTER_UP
                },
                button,
                0.0,
                0.0,
            );
        }
    }

    fn set_directions(&mut self, c: &mut Contact, keys: Vec<i32>) {
        for key in c.keys.iter().rev().filter(|key| !keys.contains(key)) {
            self.control_key(*key, false);
        }
        for key in keys.iter().filter(|key| !c.keys.contains(key)) {
            self.control_key(*key, true);
        }
        c.keys = keys;
    }

    fn toggle_control_macro(&mut self, index: usize, sequence: VirtualControlMacro) {
        if let Some(task) = self.mobile.controls.macros.get(&index) {
            task.cancel.store(true, Ordering::Release);
            return;
        }
        let cancel = spawn_cancel_token();
        let stop = cancel.clone();
        let (tx, events) = mpsc::sync_channel(48);
        let result = std::thread::Builder::new()
            .name("krkr-control".into())
            .spawn(move || {
                execute_macro(
                    &sequence,
                    &stop,
                    &|key, down| tx.send(MacroEvent::Key(key, down)).is_ok(),
                    &|kind, x, y| tx.send(MacroEvent::Pointer(kind, x, y)).is_ok(),
                    &|| tx.send(MacroEvent::Click).is_ok(),
                );
            });
        match result {
            Ok(_) => {
                self.mobile
                    .controls
                    .macros
                    .insert(index, RunningMacro { cancel, events });
            }
            Err(error) => self.mobile_error(format!("无法运行按键宏。{error}")),
        }
    }

    pub(super) fn control_contact(
        &mut self,
        id: u64,
        phase: TouchPhase,
        point: (f32, f32),
        viewport: (f32, f32),
        scale: f64,
    ) -> Option<bool> {
        if !self.settings.virtual_controls_enabled {
            return None;
        }
        let begin = phase == TouchPhase::Started;
        let end = matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled);
        let mut c = if begin {
            let (index, _) = self
                .overlay
                .virtual_profile
                .elements
                .iter()
                .enumerate()
                .rev()
                .find(|(_, item)| {
                    is_action_valid(item.r#type, &item.action)
                        && rect(item, viewport, &self.settings).contains(point.0, point.1)
                })?;
            if self
                .mobile
                .controls
                .contacts
                .values()
                .any(|v| v.index == index)
            {
                return Some(false);
            }
            if self.settings.virtual_controls_haptic_feedback_enabled
                && let Err(error) = crate::android_host::control_haptic()
            {
                eprintln!("Virtual control feedback failed: {error}");
            }
            Contact {
                index,
                origin: point,
                last: point,
                travel: 0.0,
                started: Instant::now(),
                keys: Vec::new(),
                button: None,
                repeat: None,
                down: true,
            }
        } else {
            self.mobile.controls.contacts.remove(&id)?
        };
        let item = self.overlay.virtual_profile.elements[c.index].clone();
        let dx = point.0 - c.last.0;
        let dy = point.1 - c.last.1;
        c.travel = c
            .travel
            .max((point.0 - c.origin.0).hypot(point.1 - c.origin.1));
        c.last = point;
        if self.settings.virtual_controls_edit_mode_enabled {
            let (_, w, h) = size(viewport, &self.settings);
            let updated = &mut self.overlay.virtual_profile.elements[c.index];
            updated.x += f64::from(dx / w);
            updated.y += f64::from(dy / h);
            updated.normalize();
            if end
                && let Err(error) =
                    VirtualControlStore::new().update(self.overlay.virtual_profile.clone())
            {
                self.mobile_error(format!("虚拟键位置保存失败。{error}"));
            }
        } else {
            let pointer = resolve_pointer_action(&item.action);
            match item.r#type {
                Kind::Dpad | Kind::Joystick => {
                    let keys = if end {
                        vec![]
                    } else {
                        directions(&item.action, rect(&item, viewport, &self.settings), point)
                    };
                    self.set_directions(&mut c, keys);
                }
                Kind::Touchpad => {
                    if phase == TouchPhase::Moved {
                        if pointer == PointerAction::Scroll {
                            self.control_pointer(
                                INPUT_POINTER_SCROLL,
                                0,
                                f64::from(dx),
                                f64::from(dy),
                            );
                        } else {
                            let (_, _, sx, sy) = self.map_pointer_to_surface(
                                f64::from(point.0),
                                f64::from(point.1),
                                viewport.0,
                                viewport.1,
                                scale,
                            );
                            self.control_pointer(
                                INPUT_POINTER_MOVE,
                                0,
                                f64::from(dx) * sx,
                                f64::from(dy) * sy,
                            );
                        }
                    }
                    if phase == TouchPhase::Ended
                        && pointer == PointerAction::RelativeTapClick
                        && c.travel <= 12.0
                        && c.started.elapsed() <= Duration::from_millis(240)
                    {
                        self.control_button(0, true);
                        self.control_button(0, false);
                    }
                }
                Kind::Button | Kind::Group => {
                    if begin {
                        if let Some(sequence) = item.r#macro {
                            self.toggle_control_macro(c.index, sequence);
                        } else {
                            c.button = match pointer {
                                PointerAction::LeftClick => Some(0),
                                PointerAction::RightClick => Some(1),
                                PointerAction::MiddleClick => Some(2),
                                _ => None,
                            };
                            if let Some(button) = c.button {
                                self.control_button(button, true);
                            } else {
                                c.keys = virtual_keys_for_action(&item.action);
                                if !self.settings.virtual_controls_combo_keys_enabled {
                                    c.keys.truncate(1);
                                }
                                for &key in &c.keys {
                                    self.control_key(key, true);
                                }
                                if self.settings.virtual_controls_rapid_fire_enabled
                                    && !c.keys.is_empty()
                                {
                                    c.repeat = Some(Instant::now() + Duration::from_millis(90));
                                }
                            }
                        }
                    }
                    if (end || !self.settings.virtual_controls_long_press_enabled) && c.down {
                        if let Some(button) = c.button.take() {
                            self.control_button(button, false);
                        }
                        for &key in c.keys.iter().rev() {
                            self.control_key(key, false);
                        }
                        c.repeat = None;
                        c.down = false;
                    }
                }
            }
        }
        if !end {
            self.mobile.controls.contacts.insert(id, c);
        }
        Some(true)
    }

    pub(super) fn poll_controls(&mut self, now: Instant) -> bool {
        let mut actions = Vec::new();
        let mut changed = false;
        for c in self.mobile.controls.contacts.values_mut() {
            if let Some(next) = c.repeat
                && now >= next
            {
                c.down = !c.down;
                c.repeat = Some(now + Duration::from_millis(90));
                actions.extend(c.keys.iter().map(|&vk| MacroEvent::Key(vk, c.down)));
            }
        }
        self.mobile.controls.macros.retain(|_, task| {
            for _ in 0..48 {
                match task.events.try_recv() {
                    Ok(event) => actions.push(event),
                    Err(TryRecvError::Disconnected) => {
                        changed = true;
                        return false;
                    }
                    Err(TryRecvError::Empty) => return true,
                }
            }
            true
        });
        for action in actions {
            match action {
                MacroEvent::Key(vk, down) => self.control_key(vk, down),
                MacroEvent::Pointer(0, x, y) => {
                    self.control_pointer(INPUT_POINTER_MOVE, 0, f64::from(x), f64::from(y))
                }
                MacroEvent::Pointer(kind, _, _) => self.control_button(0, kind == 1),
                MacroEvent::Click => {
                    self.control_button(0, true);
                    self.control_button(0, false);
                }
            }
        }
        changed
    }

    pub(super) fn release_controls(&mut self) {
        let controls = std::mem::take(&mut self.mobile.controls);
        drop(controls.macros);
        for key in controls.held.into_keys() {
            self.send_logical_key(key, false);
        }
        for button in controls.buttons.into_keys() {
            self.control_pointer(INPUT_POINTER_UP, button, 0.0, 0.0);
        }
    }
}
