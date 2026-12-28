//! Shared playback clock and visibility policy for Material Plus effects.
use super::*;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppAnimateTrigger {
    #[default]
    Mount,
    Visible,
    Hover,
    Manual,
}
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppAnimateMode {
    #[default]
    Enter,
    Exit,
}
#[derive(Debug, Clone, Copy)]
pub struct AppAnimateTiming {
    pub mode: AppAnimateMode,
    pub duration: Option<Duration>,
    pub delay: Duration,
    pub stagger: Duration,
    pub duration_step_micros: i64,
    pub easing: AppMotionCurve,
    pub repeat: Option<u32>,
    pub alternate: bool,
    pub reverse: bool,
    pub paused: bool,
    pub once: bool,
    pub threshold: f64,
    pub(super) trigger: AppAnimateTrigger,
}
pub(super) const ENTER: AppMotionCurve = AppMotionCurve::Cubic(0.05, 0.7, 0.1, 1.);
pub(super) const EXIT: AppMotionCurve = AppMotionCurve::Cubic(0.3, 0., 0.8, 0.15);
const LINEAR: AppMotionCurve = AppMotionCurve::Cubic(0., 0., 1., 1.);
const STANDARD: AppMotionCurve = AppMotionCurve::Cubic(0.2, 0., 0., 1.);
impl AppAnimateTiming {
    pub(super) fn for_effect(effect: &AppAnimateEffect) -> Self {
        let easing = match effect {
            Blink { .. } | Float { .. } | Shake { .. } => STANDARD,
            Lighting { .. } | Scramble { .. } | Typing { .. } | Marquee { .. } => LINEAR,
            _ => ENTER,
        };
        let endless = matches!(
            effect,
            Blink { .. } | Float { .. } | Lighting { .. } | Marquee { .. } | Headline { .. }
        );
        Self {
            mode: AppAnimateMode::Enter,
            duration: None,
            delay: Duration::ZERO,
            stagger: Duration::from_millis(match effect {
                Appear { .. } => 80,
                Split { .. } => 40,
                _ => 0,
            }),
            duration_step_micros: 0,
            easing,
            repeat: if endless { None } else { Some(1) },
            alternate: false,
            reverse: false,
            paused: false,
            once: true,
            threshold: 0.2,
            trigger: if matches!(effect, Shake { .. }) {
                AppAnimateTrigger::Manual
            } else {
                AppAnimateTrigger::Mount
            },
        }
    }
}

impl AppAnimate {
    pub(super) fn reset_clock(&mut self) {
        self.elapsed = Duration::ZERO;
        self.delayed_starts.clear();
    }
    pub fn trigger(&self) -> AppAnimateTrigger {
        self.timing.trigger
    }
    pub fn set_trigger(&mut self, trigger: AppAnimateTrigger) {
        if self.timing.trigger == trigger {
            return;
        }
        self.timing.trigger = trigger;
        self.started = match trigger {
            AppAnimateTrigger::Mount => true,
            AppAnimateTrigger::Manual => self.playing,
            AppAnimateTrigger::Visible => {
                self.visible > 0. && self.visible >= self.timing.threshold
            }
            AppAnimateTrigger::Hover => self.hovered || self.focused,
        };
        self.reset_clock();
    }
    pub fn set_playing(&mut self, playing: bool) {
        if playing != self.playing && self.trigger() == AppAnimateTrigger::Manual {
            self.started = playing;
            self.reset_clock();
        }
        self.playing = playing;
    }
    /// visible is the fraction of this component inside the host viewport.
    pub fn set_activity(&mut self, visible: f64, hovered: bool, focused: bool, reduced: bool) {
        let entered = hovered && !self.hovered || focused && !self.focused;
        self.visible = visible.clamp(0., 1.);
        self.hovered = hovered;
        self.focused = focused;
        if reduced != self.reduced {
            self.reset_clock();
            self.swap = Duration::ZERO;
            self.leaving = None;
            self.reduced = reduced;
        }
        match self.trigger() {
            AppAnimateTrigger::Visible => {
                if self.visible > 0. && self.visible >= self.timing.threshold {
                    if !self.started {
                        self.replay();
                    }
                } else if !self.timing.once {
                    self.started = false;
                    self.reset_clock();
                }
            }
            AppAnimateTrigger::Hover => {
                if entered {
                    self.replay();
                } else if !hovered && !focused && self.timing.repeat.is_none() {
                    self.started = false;
                    self.reset_clock();
                }
            }
            _ => {}
        }
    }
    pub fn replay(&mut self) {
        self.started = true;
        self.reset_clock();
    }
    pub fn elapsed(&self) -> Duration {
        self.elapsed
    }
    pub fn duration(&self) -> Duration {
        if let Some(span) = self.timing.duration {
            return span;
        }
        let exit = self.timing.mode == AppAnimateMode::Exit;
        let ms = match self.effect {
            Fade { .. } if exit => 200,
            Fade { .. } | Counter { .. } => 300,
            Rotate { .. } if exit => 300,
            Rotate { .. } | Headline { .. } => 500,
            Blink { .. } => 1000,
            Float { .. } => 6000,
            Scramble { .. } => 1200,
            Lighting { .. } => 3000,
            Marquee { speed, .. } if speed > 0. => {
                return Duration::from_micros(
                    (f64::from(self.travel()) / speed * 1e6).round() as u64
                );
            }
            Typing {
                ref text, speed, ..
            } => {
                return Duration::from_micros(
                    (1e6 / speed.max(1.)).round() as u64 * effect_text::grapheme_count(text) as u64,
                );
            }
            Grow { .. } | Reveal { .. } | Zoom { .. } | Slide { .. } if exit => 200,
            _ => 400,
        };
        Duration::from_millis(ms)
    }
    fn held(&self) -> bool {
        self.timing.paused
            || self.reduced
            || !self.started
            || self.visible == 0. && self.timing.repeat.is_none()
            || matches!(self.effect,Marquee{speed,pause_on_hover,..} if self.timing.duration.is_none()&&speed<=0.||pause_on_hover&&self.hovered)
    }
    fn schedule(&self, index: usize, count: usize) -> (u128, u128) {
        let t = self.timing;
        let step = if t.reverse && !matches!(self.effect, Marquee { .. } | Lighting { .. }) {
            count.saturating_sub(index + 1)
        } else {
            index
        };
        let staggered = !t.stagger.is_zero() || matches!(self.effect, Appear { .. } | Split { .. });
        let step = if staggered { step } else { 0 };
        let delay = t.delay.as_micros() + step as u128 * t.stagger.as_micros();
        let duration = (self.duration().as_micros() as i128
            + step as i128 * i128::from(t.duration_step_micros))
        .max(0);
        let start = self.delayed_starts.get(&delay).copied().unwrap_or(delay);
        (start, duration as u128)
    }
    pub fn progress(&self, index: usize, count: usize) -> f64 {
        if self.reduced {
            return 1.;
        }
        let (delay, duration) = self.schedule(index, count);
        let elapsed = self.elapsed.as_micros();
        let passes = self.timing.repeat.map(|n| u128::from(n.max(1)));
        let t = if !self.started || elapsed < delay {
            0.
        } else {
            let age = elapsed - delay;
            if duration == 0 || passes.is_some_and(|n| age >= duration * n) {
                if self.timing.alternate && passes.is_some_and(|n| n % 2 == 0) {
                    0.
                } else {
                    1.
                }
            } else {
                let index = age / duration;
                let part = (age % duration) as f64 / duration as f64;
                if self.timing.alternate && index % 2 == 1 {
                    1. - part
                } else {
                    part
                }
            }
        };
        let backwards = match self.effect {
            Lighting { .. } | Marquee { .. } => self.timing.reverse,
            Fade { .. }
            | Grow { .. }
            | Rotate { .. }
            | Slide { .. }
            | Zoom { .. }
            | Reveal { .. } => self.timing.mode == AppAnimateMode::Exit,
            _ => false,
        };
        let t = if backwards { 1. - t } else { t };
        match self.effect {
            Blink { .. }
            | Float { .. }
            | Shake { .. }
            | Scramble { .. }
            | Lighting { .. }
            | Typing { .. } => t,
            _ => self.timing.easing.transform(t),
        }
    }
    fn item_count(&self, items: usize) -> usize {
        if let Split {
            ref text,
            characters,
            ..
        } = self.effect
        {
            effect_text::split_text(text, characters).len().max(1)
        } else {
            items.max(1)
        }
    }
    // A delayed controller receives its zero-time tick at the first vsync
    // after the timer fires. A long frame can release several items together.
    fn release_timers(&mut self, previous: Duration, items: usize) {
        let base = self.timing.delay.as_micros();
        let gap = self.timing.stagger.as_micros();
        let now = self.elapsed.as_micros();
        let previous = previous.as_micros();
        if now < base || now == previous {
            return;
        }
        if gap == 0 {
            if previous < base {
                self.delayed_starts.insert(base, now);
            }
            return;
        }
        let first = if previous < base {
            0
        } else {
            (previous - base) / gap + 1
        };
        let last = (now - base) / gap;
        if last < first {
            return;
        }
        for step in first..=last.min(self.item_count(items) as u128 - 1) {
            self.delayed_starts.insert(base + step * gap, now);
        }
    }
    pub fn is_animating(&self) -> bool {
        self.is_animating_count(self.items.len())
    }
    pub(crate) fn is_animating_count(&self, items: usize) -> bool {
        if self.reduced {
            return false;
        }
        if matches!(self.effect, Typing { caret: Some(_), .. }) && self.visible > 0. {
            return true;
        }
        if self.held() {
            return false;
        }
        if let Headline { looping, .. } = self.effect {
            return self.leaving.is_some()
                || (!self.controlled
                    && self.items.len() > 1
                    && (looping || self.index + 1 < self.items.len()));
        }
        if let Typing { .. } = self.effect {
            return !self.typing_state().1;
        }
        let Some(repeat) = self.timing.repeat else {
            return !self.duration().is_zero();
        };
        let count = self.item_count(items);
        [0, count - 1].into_iter().any(|i| {
            let (delay, span) = self.schedule(i, count);
            self.elapsed.as_micros() < delay + span * u128::from(repeat.max(1))
        })
    }
    /// Returns a new headline index for a local, automatically advancing
    /// reel. Controlled headlines are changed only by set_index.
    pub fn advance(&mut self, delta: Duration) -> Option<usize> {
        self.advance_count(delta, self.items.len())
    }
    pub(crate) fn advance_count(&mut self, delta: Duration, count: usize) -> Option<usize> {
        if !self.reduced && self.visible > 0. {
            self.caret_elapsed = self.caret_elapsed.saturating_add(delta);
        }
        if self.held() {
            return None;
        }
        let before = self.elapsed;
        self.elapsed = self.elapsed.saturating_add(delta);
        self.release_timers(before, count);
        if matches!(self.effect, Headline { .. }) {
            self.advance_headline(before, delta)
        } else {
            None
        }
    }
}
