//! Renderer-independent motion geometry owned by the public runtime.
//!
//! The host supplies the timing curve and paints the returned geometry. This
//! module shares the physical sampler, stable-key reflow identity and
//! shared-surface hand-off ownership across the runtime and widget libraries.

use crate::model::{Bounds, CornerRadii, Key};
use serde::Serialize;
use std::collections::HashMap;
use std::fmt;
use std::time::Duration;

#[path = "spring.rs"]
mod spring;
pub use spring::*;

/// A stable-key surface that hands its geometry from a source to a target.
#[derive(Clone, Debug, PartialEq)]
pub struct SharedElementSpec {
    pub key: Key,
    pub source: Bounds,
    pub target: Bounds,
    pub source_radii: CornerRadii,
    pub target_radii: CornerRadii,
    pub surface_role: Option<String>,
    pub z_order: i32,
    pub clip: Option<Bounds>,
    pub duration: Duration,
}

impl SharedElementSpec {
    pub fn new(key: impl Into<Key>, source: Bounds, target: Bounds) -> Self {
        Self {
            key: key.into(),
            source,
            target,
            source_radii: CornerRadii::default(),
            target_radii: CornerRadii::default(),
            surface_role: None,
            z_order: 0,
            clip: None,
            duration: Duration::from_millis(280),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SharedElementFrame {
    pub key: Key,
    pub bounds: Bounds,
    pub corner_radii: CornerRadii,
    pub surface_role: Option<String>,
    pub z_order: i32,
    pub clip: Option<Bounds>,
    pub progress: f32,
    pub animating: bool,
}

#[derive(Clone, Debug)]
struct SharedElement {
    spec: SharedElementSpec,
    from: Bounds,
    from_radii: CornerRadii,
    visible: Bounds,
    visible_radii: CornerRadii,
    progress: f32,
    elapsed: Duration,
    animating: bool,
}

impl SharedElement {
    fn frame(&self) -> SharedElementFrame {
        SharedElementFrame {
            key: self.spec.key.clone(),
            bounds: self.visible,
            corner_radii: self.visible_radii,
            surface_role: self.spec.surface_role.clone(),
            z_order: self.spec.z_order,
            clip: self.spec.clip,
            progress: self.progress,
            animating: self.animating,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharedElementError {
    DuplicateKey,
}

impl fmt::Display for SharedElementError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateKey => f.write_str("shared element key already has an owner"),
        }
    }
}

impl std::error::Error for SharedElementError {}

/// At most one logical owner per stable key. The registry keeps the interpolated
/// geometry in one retained overlay layer; `release` returns ownership to the
/// real node once the hand-off finishes.
#[derive(Clone, Debug, Default)]
pub struct SharedElementRegistry {
    entries: Vec<SharedElement>,
}

impl SharedElementRegistry {
    pub fn open(
        &mut self,
        spec: SharedElementSpec,
        reduce_motion: bool,
    ) -> Result<(), SharedElementError> {
        if self.entries.iter().any(|entry| entry.spec.key == spec.key) {
            return Err(SharedElementError::DuplicateKey);
        }
        let animating = !reduce_motion && !spec.duration.is_zero();
        let progress = if animating { 0.0 } else { 1.0 };
        let visible = if animating { spec.source } else { spec.target };
        let visible_radii = if animating {
            spec.source_radii
        } else {
            spec.target_radii
        };
        let from = spec.source;
        let from_radii = spec.source_radii;
        self.entries.push(SharedElement {
            spec,
            from,
            from_radii,
            visible,
            visible_radii,
            progress,
            elapsed: Duration::ZERO,
            animating,
        });
        Ok(())
    }

    /// Continue a running hand-off from its current visible geometry.
    pub fn retarget(
        &mut self,
        key: &str,
        target: Bounds,
        target_radii: CornerRadii,
        duration: Duration,
        reduce_motion: bool,
    ) -> bool {
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.spec.key == key) else {
            return false;
        };
        entry.from = entry.visible;
        entry.from_radii = entry.visible_radii;
        entry.spec.target = target;
        entry.spec.target_radii = target_radii;
        entry.spec.duration = duration;
        entry.elapsed = Duration::ZERO;
        if reduce_motion || duration.is_zero() {
            entry.visible = target;
            entry.visible_radii = target_radii;
            entry.progress = 1.0;
            entry.animating = false;
        } else {
            entry.progress = 0.0;
            entry.animating = true;
        }
        true
    }

    /// Advance all hand-offs with the caller's curve. Returns whether any entry
    /// is still animating.
    pub fn advance(&mut self, elapsed: Duration, curve: impl Fn(f32) -> f32) -> bool {
        let mut active = false;
        for entry in &mut self.entries {
            if !entry.animating {
                continue;
            }
            entry.elapsed = entry.elapsed.saturating_add(elapsed);
            let duration = entry.spec.duration.as_secs_f32();
            if duration <= 0.0 {
                entry.progress = 1.0;
                entry.visible = entry.spec.target;
                entry.visible_radii = entry.spec.target_radii;
                entry.animating = false;
                continue;
            }
            if entry.elapsed.as_secs_f32() >= duration {
                entry.progress = 1.0;
                entry.visible = entry.spec.target;
                entry.visible_radii = entry.spec.target_radii;
                entry.animating = false;
            } else {
                entry.progress = (entry.elapsed.as_secs_f32() / duration).clamp(0.0, 1.0);
                let t = curve(entry.progress).clamp(0.0, 1.0);
                entry.visible = entry.from.lerp(entry.spec.target, t);
                entry.visible_radii = entry.from_radii.lerp(entry.spec.target_radii, t);
                active = true;
            }
        }
        active
    }

    pub fn frame(&self, key: &str) -> Option<SharedElementFrame> {
        self.entries
            .iter()
            .find(|entry| entry.spec.key == key)
            .map(SharedElement::frame)
    }

    pub fn frames(&self) -> impl Iterator<Item = SharedElementFrame> + '_ {
        self.entries.iter().map(SharedElement::frame)
    }

    pub fn is_animating(&self) -> bool {
        self.entries.iter().any(|entry| entry.animating)
    }

    pub fn contains(&self, key: &str) -> bool {
        self.entries.iter().any(|entry| entry.spec.key == key)
    }

    /// Hand the surface back to the real node. The host paints the final frame
    /// before releasing so the node never flickers.
    pub fn release(&mut self, key: &str) -> bool {
        let Some(index) = self.entries.iter().position(|entry| entry.spec.key == key) else {
            return false;
        };
        self.entries.remove(index);
        true
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReflowEntry {
    pub key: Key,
    pub from: Bounds,
    pub to: Bounds,
    pub visible: Bounds,
    pub entering: bool,
    pub exiting: bool,
}

/// Stable-key layout reflow. Sorting, filtering and insertion move the same
/// identity instead of assigning item A's motion to item B by index.
#[derive(Clone, Debug, Default)]
pub struct KeyedReflow {
    entries: Vec<ReflowEntry>,
    duration: Duration,
    elapsed: Duration,
    animating: bool,
}

impl KeyedReflow {
    pub fn retarget(
        &mut self,
        target: impl IntoIterator<Item = (Key, Bounds)>,
        duration: Duration,
        reduce_motion: bool,
    ) {
        let previous: HashMap<Key, Bounds> = self
            .entries
            .iter()
            .map(|entry| (entry.key.clone(), entry.visible))
            .collect();
        let mut next = Vec::new();
        for (key, to) in target {
            let (from, entering) = match previous.get(&key) {
                Some(visible) => (*visible, false),
                // A never-rendered item appears at its layout position instead
                // of flying in from an unrelated old rectangle.
                None => (to, true),
            };
            next.push(ReflowEntry {
                key,
                from,
                to,
                visible: from,
                entering,
                exiting: false,
            });
        }
        self.entries = next;
        self.duration = duration;
        self.elapsed = Duration::ZERO;
        self.animating = !reduce_motion && !duration.is_zero();
        if !self.animating {
            self.finish();
        }
    }

    /// Advance; returns whether any visible geometry is still moving.
    pub fn advance(&mut self, elapsed: Duration, curve: impl Fn(f32) -> f32) -> bool {
        if !self.animating {
            return false;
        }
        self.elapsed = self.elapsed.saturating_add(elapsed);
        let duration = self.duration.as_secs_f32();
        if duration <= 0.0 || self.elapsed.as_secs_f32() >= duration {
            self.finish();
            return false;
        }
        let progress = (self.elapsed.as_secs_f32() / duration).clamp(0.0, 1.0);
        let t = curve(progress).clamp(0.0, 1.0);
        for entry in &mut self.entries {
            entry.visible = entry.from.lerp(entry.to, t);
        }
        true
    }

    /// Keep a removed item at its last visible geometry while the host fades it
    /// out; the next retarget drops it unless the key returns.
    pub fn retire(&mut self, key: &str) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.key == key) {
            entry.exiting = true;
            entry.from = entry.visible;
            entry.to = entry.visible;
        }
    }

    pub fn rect(&self, key: &str) -> Option<Bounds> {
        self.entries
            .iter()
            .find(|entry| entry.key == key)
            .map(|entry| entry.visible)
    }

    pub fn entries(&self) -> &[ReflowEntry] {
        &self.entries
    }

    pub fn is_animating(&self) -> bool {
        self.animating
    }

    pub fn progress(&self) -> f32 {
        if self.duration.is_zero() {
            return 1.0;
        }
        (self.elapsed.as_secs_f32() / self.duration.as_secs_f32()).clamp(0.0, 1.0)
    }

    pub fn finish(&mut self) {
        for entry in &mut self.entries {
            entry.visible = entry.to;
        }
        self.entries.retain(|entry| !entry.exiting);
        self.animating = false;
        self.elapsed = self.duration;
    }
}

/// DevTools frame record. `rustui` exposes it by frame id with the same clock
/// used for painting, so captured geometry, hit owner and semantics owner refer
/// to one logical frame.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MotionFrameRecord {
    pub frame_id: u64,
    pub elapsed_ms: f64,
    pub reflow_progress: f32,
    pub reflow_animating: bool,
    pub shared_elements: Vec<SharedElementFrame>,
    pub reflow: Vec<ReflowEntry>,
    pub hit_owner: Option<String>,
    pub semantics_owner: Option<String>,
}

impl MotionFrameRecord {
    pub fn capture(
        frame_id: u64,
        elapsed_ms: f64,
        registry: &SharedElementRegistry,
        reflow: &KeyedReflow,
        hit_owner: Option<String>,
        semantics_owner: Option<String>,
    ) -> Self {
        Self {
            frame_id,
            elapsed_ms,
            reflow_progress: reflow.progress(),
            reflow_animating: reflow.is_animating(),
            shared_elements: registry.frames().collect(),
            reflow: reflow.entries().to_vec(),
            hit_owner,
            semantics_owner,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_element_retarget_continues_from_visible_geometry() {
        let mut registry = SharedElementRegistry::default();
        let mut spec = SharedElementSpec::new(
            "card",
            Bounds::new(0.0, 0.0, 100.0, 50.0),
            Bounds::new(100.0, 100.0, 300.0, 200.0),
        );
        spec.duration = Duration::from_millis(100);
        registry.open(spec, false).unwrap();
        registry.advance(Duration::from_millis(50), |t| t);
        let midway = registry.frame("card").unwrap();
        assert_eq!(midway.bounds, Bounds::new(50.0, 50.0, 200.0, 125.0));

        assert!(registry.retarget(
            "card",
            Bounds::new(200.0, 0.0, 300.0, 200.0),
            CornerRadii::default(),
            Duration::from_millis(100),
            false,
        ));
        registry.advance(Duration::from_millis(50), |t| t);
        let retargeted = registry.frame("card").unwrap();
        assert_eq!(retargeted.bounds, Bounds::new(125.0, 25.0, 250.0, 162.5));
        registry.advance(Duration::from_millis(50), |t| t);
        assert_eq!(
            registry.frame("card").unwrap().bounds,
            Bounds::new(200.0, 0.0, 300.0, 200.0)
        );
        assert!(!registry.is_animating());
        assert_eq!(
            registry.open(
                SharedElementSpec::new("card", Bounds::default(), Bounds::default()),
                false
            ),
            Err(SharedElementError::DuplicateKey)
        );
        assert!(registry.release("card"));
        assert!(!registry.contains("card"));
    }

    #[test]
    fn keyed_reflow_moves_identity_not_index() {
        let mut reflow = KeyedReflow::default();
        let rect = |x: f32| Bounds::new(x, 0.0, 100.0, 50.0);
        reflow.retarget(
            [
                ("a".to_owned(), rect(0.0)),
                ("b".to_owned(), rect(200.0)),
                ("c".to_owned(), rect(100.0)),
            ],
            Duration::from_millis(100),
            false,
        );
        reflow.advance(Duration::from_millis(100), |t| t);
        assert_eq!(reflow.rect("b"), Some(rect(200.0)));

        reflow.retarget(
            [
                ("b".to_owned(), rect(0.0)),
                ("c".to_owned(), rect(100.0)),
                ("a".to_owned(), rect(200.0)),
            ],
            Duration::from_millis(100),
            false,
        );
        reflow.advance(Duration::from_millis(25), |t| t);
        assert_eq!(reflow.rect("a").unwrap().x, 50.0);
        assert_eq!(reflow.rect("b").unwrap().x, 150.0);
        assert_eq!(reflow.rect("c").unwrap().x, 100.0);

        reflow.retarget(
            [
                ("b".to_owned(), rect(0.0)),
                ("c".to_owned(), rect(100.0)),
                ("d".to_owned(), rect(200.0)),
            ],
            Duration::from_millis(100),
            false,
        );
        assert_eq!(reflow.rect("d"), Some(rect(200.0)));
        assert!(
            reflow
                .entries()
                .iter()
                .find(|entry| entry.key == "d")
                .unwrap()
                .entering
        );
        assert!(!reflow.entries().iter().any(|entry| entry.key == "a"));
    }

    #[test]
    fn frame_record_captures_one_logical_frame() {
        let mut registry = SharedElementRegistry::default();
        let mut spec = SharedElementSpec::new(
            "card",
            Bounds::new(0.0, 0.0, 100.0, 50.0),
            Bounds::new(100.0, 100.0, 300.0, 200.0),
        );
        spec.duration = Duration::from_millis(100);
        registry.open(spec, false).unwrap();
        registry.advance(Duration::from_millis(50), |t| t);
        let mut reflow = KeyedReflow::default();
        reflow.retarget(
            [("a".to_owned(), Bounds::new(0.0, 0.0, 10.0, 10.0))],
            Duration::from_millis(80),
            false,
        );
        let record = MotionFrameRecord::capture(
            42,
            16.7,
            &registry,
            &reflow,
            Some("card".to_owned()),
            Some("card".to_owned()),
        );
        assert_eq!(record.frame_id, 42);
        assert_eq!(record.shared_elements.len(), 1);
        assert_eq!(record.shared_elements[0].bounds.x, 50.0);
        assert_eq!(record.hit_owner.as_deref(), Some("card"));
        assert_eq!(record.semantics_owner.as_deref(), Some("card"));
        fn assert_serializable<T: serde::Serialize>(_: &T) {}
        assert_serializable(&record);
    }
}
