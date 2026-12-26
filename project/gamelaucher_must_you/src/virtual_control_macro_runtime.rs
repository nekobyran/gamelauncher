//! Executes one launcher-owned virtual-control macro while owning every key
//! and pointer it presses. Cancellation and completion always release held
//! input so a malformed sequence cannot leave the game stuck.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use crate::{
    runtime_overlay::virtual_keys_for_action,
    virtual_controls::{
        VirtualControlMacro, VirtualControlMacroPath, VirtualControlMacroPoint,
        VirtualControlMacroStep, VirtualControlMacroStepType,
    },
};

pub fn resolve_macro_key(key: &str) -> Option<i32> {
    virtual_keys_for_action(key).into_iter().next()
}

pub fn wait_interruptible(milliseconds: i32, cancel: &AtomicBool) -> bool {
    if milliseconds <= 0 {
        return !cancel.load(Ordering::SeqCst);
    }
    let deadline = Instant::now() + Duration::from_millis(milliseconds.max(0) as u64);
    loop {
        if cancel.load(Ordering::SeqCst) {
            return false;
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        thread::sleep((deadline - now).min(Duration::from_millis(10)));
    }
}

pub fn execute_macro(
    control_macro: &VirtualControlMacro,
    cancel: &AtomicBool,
    send_key: &dyn Fn(i32, bool) -> bool,
    send_pointer: &dyn Fn(u8, i32, i32) -> bool,
    send_click: &dyn Fn() -> bool,
) {
    let normalized = control_macro.normalized();
    if normalized.steps.is_empty() {
        return;
    }
    let mut runner = MacroRunner {
        cancel,
        send_key,
        send_pointer,
        send_click,
        pressed_keys: HashSet::new(),
        active_touches: HashMap::new(),
        macro_touch_positions: HashMap::new(),
    };
    let mut completed_loops = 0;
    while !cancel.load(Ordering::SeqCst)
        && (normalized.infinite_loop || completed_loops < normalized.loop_count)
    {
        for step in &normalized.steps {
            if cancel.load(Ordering::SeqCst) {
                break;
            }
            runner.execute_step(step);
            if !wait_interruptible(step.interval_ms, cancel) {
                break;
            }
        }
        completed_loops += 1;
    }
    runner.release_all();
}

struct MacroRunner<'a> {
    cancel: &'a AtomicBool,
    send_key: &'a dyn Fn(i32, bool) -> bool,
    send_pointer: &'a dyn Fn(u8, i32, i32) -> bool,
    send_click: &'a dyn Fn() -> bool,
    pressed_keys: HashSet<i32>,
    active_touches: HashMap<i32, (f64, f64)>,
    macro_touch_positions: HashMap<i32, (f64, f64)>,
}

impl MacroRunner<'_> {
    fn resolve_keys(&self, keys: &[String]) -> Vec<i32> {
        let mut seen = HashSet::new();
        let mut resolved = Vec::new();
        for key in keys {
            if let Some(code) = resolve_macro_key(key)
                && code > 0
                && seen.insert(code)
            {
                resolved.push(code);
            }
        }
        resolved
    }

    fn execute_step(&mut self, step: &VirtualControlMacroStep) {
        match step.r#type {
            VirtualControlMacroStepType::KeyDown => {
                for key_code in self.resolve_keys(&step.keys) {
                    if self.pressed_keys.insert(key_code) {
                        let _ = (self.send_key)(key_code, true);
                    }
                }
            }
            VirtualControlMacroStepType::KeyUp => {
                for key_code in self.resolve_keys(&step.keys) {
                    self.pressed_keys.remove(&key_code);
                    let _ = (self.send_key)(key_code, false);
                }
            }
            VirtualControlMacroStepType::KeyTap => {
                let mut tapped = Vec::new();
                for key_code in self.resolve_keys(&step.keys) {
                    if self.pressed_keys.insert(key_code) {
                        tapped.push(key_code);
                        let _ = (self.send_key)(key_code, true);
                    }
                }
                let _ = wait_interruptible(step.duration_ms, self.cancel);
                for key_code in tapped.into_iter().rev() {
                    if self.pressed_keys.remove(&key_code) {
                        let _ = (self.send_key)(key_code, false);
                    }
                }
            }
            VirtualControlMacroStepType::Wait => {
                let _ = wait_interruptible(step.duration_ms, self.cancel);
            }
            VirtualControlMacroStepType::Swipe => {
                if let Some(path) = step.paths.first() {
                    self.run_paths(&[path], step.duration_ms);
                }
            }
            VirtualControlMacroStepType::MultiPointTap => {
                self.tap_paths(&step.paths, step.duration_ms);
            }
            VirtualControlMacroStepType::MultiPointSwipe => {
                let paths: Vec<&VirtualControlMacroPath> = step.paths.iter().collect();
                self.run_paths(&paths, step.duration_ms);
            }
        }
    }

    fn tap_paths(&mut self, paths: &[VirtualControlMacroPath], duration_ms: i32) {
        let mut points = Vec::new();
        for (index, path) in paths.iter().enumerate() {
            if let Some(point) = path.points.first() {
                points.push((index as i32, (point.x, point.y)));
            }
        }
        for (pointer_id, position) in &points {
            self.touch(0, *pointer_id, *position);
        }
        let _ = wait_interruptible(duration_ms, self.cancel);
        for (pointer_id, position) in points.iter().rev() {
            self.touch(1, *pointer_id, *position);
        }
    }

    fn run_paths(&mut self, paths: &[&VirtualControlMacroPath], duration_ms: i32) {
        let usable: Vec<(i32, &VirtualControlMacroPath)> = paths
            .iter()
            .enumerate()
            .filter(|(_, path)| !path.points.is_empty())
            .map(|(index, path)| (index as i32, *path))
            .collect();
        if usable.is_empty() {
            return;
        }
        for (pointer_id, path) in &usable {
            let start = &path.points[0];
            self.touch(0, *pointer_id, (start.x, start.y));
        }
        let frame_count = ((duration_ms as f64 / 16.0).ceil() as i32).clamp(1, 120);
        let frame_delay = duration_ms / frame_count;
        for frame in 1..=frame_count {
            if self.cancel.load(Ordering::SeqCst) {
                break;
            }
            let progress = f64::from(frame) / f64::from(frame_count);
            for (pointer_id, path) in &usable {
                let point = point_along(&path.points, progress);
                self.touch(0, *pointer_id, point);
            }
            if !wait_interruptible(frame_delay, self.cancel) {
                break;
            }
        }
        for (pointer_id, path) in usable.iter().rev() {
            let position = self
                .active_touches
                .get(pointer_id)
                .copied()
                .or_else(|| path.points.last().map(|point| (point.x, point.y)))
                .unwrap_or((0.5, 0.5));
            self.touch(1, *pointer_id, position);
        }
    }

    fn touch(&mut self, phase: u8, pointer_id: i32, position: (f64, f64)) {
        let normalized = (position.0.clamp(0.0, 1.0), position.1.clamp(0.0, 1.0));
        match phase {
            1 => {
                if self.active_touches.remove(&pointer_id).is_none() {
                    return;
                }
            }
            _ => {
                self.active_touches.insert(pointer_id, normalized);
            }
        }
        let previous = self.macro_touch_positions.get(&pointer_id).copied();
        match phase {
            0 => {
                let first_pointer = self.macro_touch_positions.is_empty();
                self.macro_touch_positions.insert(pointer_id, normalized);
                if first_pointer {
                    let _ = (self.send_pointer)(1, 0, 0);
                }
            }
            2 => {
                self.macro_touch_positions.insert(pointer_id, normalized);
                if let Some(previous) = previous {
                    let dx = ((normalized.0 - previous.0) * 640.0).round() as i32;
                    let dy = ((normalized.1 - previous.1) * 360.0).round() as i32;
                    let _ = (self.send_pointer)(0, dx, dy);
                }
            }
            1 => {
                self.macro_touch_positions.remove(&pointer_id);
                if pointer_id == 0 && self.macro_touch_positions.is_empty() {
                    let _ = (self.send_pointer)(2, 0, 0);
                } else {
                    let _ = (self.send_click)();
                }
            }
            _ => {}
        }
    }

    fn release_all(&mut self) {
        let touches: Vec<(i32, (f64, f64))> = self
            .active_touches
            .iter()
            .map(|(pointer_id, position)| (*pointer_id, *position))
            .collect();
        self.active_touches.clear();
        for (pointer_id, position) in touches.into_iter().rev() {
            self.touch(1, pointer_id, position);
        }
        let mut keys: Vec<i32> = self.pressed_keys.iter().copied().collect();
        keys.sort_unstable();
        self.pressed_keys.clear();
        for key_code in keys.into_iter().rev() {
            let _ = (self.send_key)(key_code, false);
        }
    }
}

fn point_along(points: &[VirtualControlMacroPoint], progress: f64) -> (f64, f64) {
    if points.len() == 1 {
        return (points[0].x, points[0].y);
    }
    let scaled = progress.clamp(0.0, 1.0) * (points.len() - 1) as f64;
    let start_index = (scaled.floor() as usize).min(points.len() - 2);
    let local = scaled - start_index as f64;
    let start = &points[start_index];
    let end = &points[start_index + 1];
    (
        start.x + (end.x - start.x) * local,
        start.y + (end.y - start.y) * local,
    )
}

pub fn spawn_cancel_token() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    fn macro_with(steps: Vec<VirtualControlMacroStep>, loop_count: i32) -> VirtualControlMacro {
        VirtualControlMacro {
            steps,
            loop_count,
            infinite_loop: false,
        }
    }

    #[test]
    fn key_tap_and_loop_release_keys_in_order() {
        let calls = Rc::new(RefCell::new(Vec::new()));
        let key_calls = Rc::clone(&calls);
        let macro_value = macro_with(
            vec![VirtualControlMacroStep {
                id: "tap".into(),
                r#type: VirtualControlMacroStepType::KeyTap,
                keys: vec!["a".into(), "ctrl".into()],
                paths: Vec::new(),
                interval_ms: 0,
                duration_ms: 2,
            }],
            2,
        );
        let cancel = AtomicBool::new(false);
        execute_macro(
            &macro_value,
            &cancel,
            &|key, pressed| {
                key_calls.borrow_mut().push((key, pressed));
                true
            },
            &|_, _, _| true,
            &|| true,
        );
        assert_eq!(
            *calls.borrow(),
            vec![
                (0x41, true),
                (0x11, true),
                (0x11, false),
                (0x41, false),
                (0x41, true),
                (0x11, true),
                (0x11, false),
                (0x41, false),
            ]
        );
    }

    #[test]
    fn multi_point_tap_maps_pointers_to_pointer_phases() {
        let calls = Rc::new(RefCell::new(Vec::<String>::new()));
        let event_calls = Rc::clone(&calls);
        let macro_value = macro_with(
            vec![VirtualControlMacroStep {
                id: "tap".into(),
                r#type: VirtualControlMacroStepType::MultiPointTap,
                keys: Vec::new(),
                paths: vec![
                    VirtualControlMacroPath {
                        points: vec![VirtualControlMacroPoint { x: 0.25, y: 0.5 }],
                    },
                    VirtualControlMacroPath {
                        points: vec![VirtualControlMacroPoint { x: 0.75, y: 0.5 }],
                    },
                ],
                interval_ms: 0,
                duration_ms: 1,
            }],
            1,
        );
        let cancel = AtomicBool::new(false);
        execute_macro(
            &macro_value,
            &cancel,
            &|_, _| true,
            &|phase, dx, dy| {
                event_calls
                    .borrow_mut()
                    .push(format!("pointer:{phase}:{dx}:{dy}"));
                true
            },
            &|| {
                event_calls.borrow_mut().push("click".into());
                true
            },
        );
        assert_eq!(
            *calls.borrow(),
            vec!["pointer:1:0:0", "click", "pointer:2:0:0"]
        );
    }

    #[test]
    fn cancellation_releases_held_key() {
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let event_calls = Arc::clone(&calls);
        let mut macro_value = macro_with(
            vec![
                VirtualControlMacroStep {
                    id: "down".into(),
                    r#type: VirtualControlMacroStepType::KeyDown,
                    keys: vec!["a".into()],
                    paths: Vec::new(),
                    interval_ms: 0,
                    duration_ms: 0,
                },
                VirtualControlMacroStep {
                    id: "wait".into(),
                    r#type: VirtualControlMacroStepType::Wait,
                    keys: Vec::new(),
                    paths: Vec::new(),
                    interval_ms: 0,
                    duration_ms: 5_000,
                },
            ],
            1,
        );
        macro_value.infinite_loop = true;
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let handle = thread::spawn(move || {
            execute_macro(
                &macro_value,
                &worker_cancel,
                &|key, pressed| {
                    event_calls.lock().unwrap().push((key, pressed));
                    true
                },
                &|_, _, _| true,
                &|| true,
            );
        });
        thread::sleep(Duration::from_millis(30));
        cancel.store(true, Ordering::SeqCst);
        handle.join().unwrap();
        assert_eq!(
            *calls.lock().unwrap(),
            vec![(0x41, true), (0x41, false)]
        );
    }
}
