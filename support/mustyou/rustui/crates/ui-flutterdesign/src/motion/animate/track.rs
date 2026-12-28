//! Non-destructive headline transitions and repeating, clipped content strips.
use super::*;

fn renamed(view: &mut View, prefix: &str) {
    view.key.insert_str(0, prefix);
    for child in &mut view.children {
        renamed(child, prefix);
    }
}

impl AppAnimate {
    pub fn index(&self) -> usize {
        self.index
    }
    pub fn set_index(&mut self, index: Option<usize>) {
        self.controlled = index.is_some();
        self.reset_clock();
        if let Some(i) = index {
            self.show_line(i.min(self.items.len().saturating_sub(1)), Duration::ZERO);
        }
    }
    fn show_line(&mut self, next: usize, age: Duration) {
        if self.index == next {
            return;
        }
        self.leaving = (!self.reduced && age < self.duration()).then_some(self.index);
        self.swap = age;
        self.index = next;
    }
    pub(super) fn advance_headline(&mut self, before: Duration, delta: Duration) -> Option<usize> {
        let Headline {
            interval, looping, ..
        } = self.effect
        else {
            return None;
        };
        let n = self.items.len();
        self.swap = self.swap.saturating_add(delta);
        if self.swap >= self.duration() {
            self.leaving = None;
        }
        if self.controlled || n < 2 || !looping && self.index == n - 1 {
            return None;
        }
        let period = interval.as_micros().max(1);
        let now = self.elapsed.saturating_sub(self.timing.delay).as_micros();
        let then = before.saturating_sub(self.timing.delay).as_micros();
        let steps = now / period - then / period;
        if steps == 0 {
            return None;
        }
        let next = if looping {
            (self.index + (steps % n as u128) as usize) % n
        } else {
            (self.index as u128 + steps).min((n - 1) as u128) as usize
        };
        // A delayed host frame may cross several intervals. Use the previous
        // displayed position rather than animating through a queue of pages.
        let age = if looping {
            now % period
        } else {
            now - ((then / period) + steps.min((n - 1 - self.index) as u128)) * period
        };
        if steps > 1 {
            self.index = (next + n - 1) % n;
        }
        self.show_line(next, Duration::from_micros(age as u64));
        Some(next)
    }
    pub(super) fn headline_view(&self, key: &str) -> View {
        let Headline { rise, .. } = self.effect else {
            unreachable!()
        };
        let width = self
            .items
            .iter()
            .map(|(_, s)| s.width)
            .fold(0_f32, f32::max);
        let height = self
            .items
            .iter()
            .map(|(_, s)| s.height)
            .fold(0_f32, f32::max);
        let mut lines = Vec::with_capacity(self.items.len());
        let t = if self.reduced || self.leaving.is_none() || self.duration().is_zero() {
            1.
        } else {
            (self.swap.as_secs_f64() / self.duration().as_secs_f64()).min(1.)
        };
        for (i, (view, size)) in self.items.iter().enumerate() {
            let active = i == self.index;
            let leaving = self.leaving == Some(i) && !self.reduced;
            let shown = active || leaving;
            let ease = if active || self.timing.easing != timing::ENTER {
                self.timing.easing
            } else {
                timing::EXIT
            };
            let v = ease.transform(t);
            let travel = if !shown {
                0.
            } else if active {
                1. - v
            } else {
                -v
            };
            let alpha = if !shown {
                0.
            } else if active {
                v
            } else {
                1. - v
            };
            let mut frame = AppAnimateFrame::default();
            frame.values.opacity = alpha;
            frame.values.offset.1 = travel * f64::from(rise.unwrap_or(size.height));
            let mut line = frame.apply(&format!("{key}.line.{i}"), view.clone(), *size);
            if !shown {
                line = line.with_semantics_excluded().with_input_excluded();
            }
            lines.push(at(
                line,
                if self.rtl { width - size.width } else { 0. },
                0.,
                *size,
            ));
        }
        layer(key.into(), lines, Size::new(width, height)).with_hard_clip_rect()
    }
    pub(super) fn travel(&self) -> f32 {
        let Marquee { vertical, gap, .. } = self.effect else {
            return 0.;
        };
        self.items
            .iter()
            .map(|(_, s)| {
                if vertical {
                    s.height + gap
                } else {
                    s.width + gap
                }
            })
            .sum()
    }
    pub(super) fn marquee_view(&self, key: &str) -> View {
        let Marquee {
            vertical,
            gap,
            copies,
            ..
        } = self.effect
        else {
            unreachable!()
        };
        let travel = self.travel();
        let cross = self
            .items
            .iter()
            .map(|(_, s)| if vertical { s.width } else { s.height })
            .fold(0_f32, f32::max);
        let length = if let Some(size) = self.viewport {
            if vertical { size.height } else { size.width }
        } else {
            (travel - gap).max(0.)
        };
        let size = if vertical {
            Size::new(cross, length)
        } else {
            Size::new(length, cross)
        };
        let offset = if self.reduced {
            0.
        } else {
            self.progress(0, 1) as f32 * travel
        };
        let mut children = Vec::new();
        for index in 0..copies.max(1) {
            let mut cursor = index as f32 * travel;
            for (view, child) in &self.items {
                let mut item = view.clone();
                if index > 0 {
                    renamed(&mut item, &format!("{key}.copy.{index}."));
                    item = item.with_semantics_excluded().with_input_excluded();
                }
                let (x, y) = if vertical {
                    ((cross - child.width) / 2., cursor)
                } else {
                    (
                        if self.rtl {
                            length - cursor - child.width
                        } else {
                            cursor
                        },
                        (cross - child.height) / 2.,
                    )
                };
                children.push(at(item, x, y, *child));
                cursor += gap + if vertical { child.height } else { child.width };
            }
        }
        let track = layer(format!("{key}.track"), children, size).with_visual_offset(
            if vertical {
                0.
            } else if self.rtl {
                offset
            } else {
                -offset
            },
            if vertical { -offset } else { 0. },
        );
        layer(key.into(), [at(track, 0., 0., size)], size).with_hard_clip_rect()
    }
}
