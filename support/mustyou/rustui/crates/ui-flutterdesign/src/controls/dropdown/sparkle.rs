//! Android Material ink timelines adapted from Flutter 3.47.8 ink_sparkle.dart
//! and ink_highlight.dart.
//! Copyright 2014 The Flutter Authors. See Flutter-Framework-LICENSE.txt.

use crate::motion::flutter_cubic;
use std::hash::{BuildHasher, RandomState};
use ui_core::model::InkSparkleFrame;
use ui_render::Point;

/// Selects variation between taps or fixes the reference seed for capture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DropdownInkSparkle {
    Random,
    FixedSeed(f64),
}

impl DropdownInkSparkle {
    fn seed(self) -> f64 {
        match self {
            Self::Random => {
                let bits = RandomState::new().hash_one(0_u8) >> 11;
                bits as f64 * (1000.0 / (1_u64 << 53) as f64)
            }
            Self::FixedSeed(seed) => seed,
        }
    }
}

const DURATION: f64 = 0.617;
const PRESS_FADE_DURATION: f64 = 0.2;

#[derive(Clone, Debug)]
struct Splash {
    key: String,
    id: u64,
    position: Point,
    elapsed: f64,
    seed: f64,
}

#[derive(Clone, Debug)]
struct Highlight {
    key: String,
    active: bool,
    progress: f32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SparkleInk {
    next_id: u64,
    splashes: Vec<Splash>,
    highlights: Vec<Highlight>,
}

impl SparkleInk {
    pub fn begin(&mut self, key: &str, position: Point, mode: DropdownInkSparkle) {
        self.release();
        self.next_id += 1;
        self.splashes.push(Splash {
            key: key.to_owned(),
            id: self.next_id,
            position,
            elapsed: 0.0,
            seed: mode.seed(),
        });
        if let Some(highlight) = self.highlights.iter_mut().find(|ink| ink.key == key) {
            highlight.active = true;
        } else {
            self.highlights.push(Highlight {
                key: key.to_owned(),
                active: true,
                progress: 0.0,
            });
        }
    }

    pub fn release(&mut self) {
        for highlight in &mut self.highlights {
            highlight.active = false;
        }
    }

    pub fn advance(&mut self, seconds: f64, reduced_motion: bool) {
        if reduced_motion {
            self.splashes.clear();
            self.highlights.clear();
            return;
        }
        for splash in &mut self.splashes {
            splash.elapsed += seconds;
        }
        self.splashes.retain(|splash| splash.elapsed < DURATION);
        let delta = (seconds / PRESS_FADE_DURATION) as f32;
        self.highlights.retain_mut(|highlight| {
            highlight.progress = if highlight.active {
                (highlight.progress + delta).min(1.0)
            } else {
                (highlight.progress - delta).max(0.0)
            };
            highlight.active || highlight.progress > 0.0
        });
    }

    pub fn is_animating(&self) -> bool {
        !self.splashes.is_empty()
            || self.highlights.iter().any(|ink| {
                (ink.active && ink.progress < 1.0) || (!ink.active && ink.progress > 0.0)
            })
    }

    pub fn frames(
        &self,
        key: &str,
        width: f64,
        height: f64,
    ) -> impl Iterator<Item = (u64, InkSparkleFrame)> + '_ {
        let key = key.to_owned();
        self.splashes
            .iter()
            .filter(move |splash| splash.key == key && splash.elapsed > 0.0)
            .map(move |splash| {
                let t = splash.elapsed / DURATION;
                let radius_scale = flutter_cubic((t / 0.75).min(1.0), 0.4, 0.0, 0.2, 1.0);
                let toward_center = (radius_scale * 2.0).min(1.0);
                let center = [
                    (splash.position.x + (width / 2.0 - splash.position.x) * toward_center) as f32,
                    (splash.position.y + (height / 2.0 - splash.position.y) * toward_center) as f32,
                ];
                // The white-sparkle sequence has weights 13, 27 and 50 (sum 90).
                let alpha = |at: f64, end: f64| {
                    if at <= 0.13 {
                        at / 0.13
                    } else if at <= 0.4 {
                        1.0
                    } else {
                        (end - at) / (end - 0.4)
                    }
                };
                (
                    splash.id,
                    InkSparkleFrame {
                        center,
                        radius_scale: radius_scale as f32,
                        max_radius: (width.hypot(height) * 0.5 * 2.3) as f32,
                        alpha: alpha(t, 1.0) as f32,
                        sparkle_alpha: alpha(t * 0.9, 0.9) as f32,
                        turbulence_seed: splash.seed as f32,
                    },
                )
            })
    }

    pub fn highlight(&self, key: &str) -> Option<f32> {
        self.highlights
            .iter()
            .find(|highlight| highlight.key == key && highlight.progress > 0.0)
            .map(|highlight| highlight.progress)
    }
}
