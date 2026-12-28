use super::AppRating;
use ui_core::{AbsolutePosition, Command, KeyInput, Layout, Role, View, Widget};

#[derive(Clone, Copy, Default)]
pub enum RatingSize {
    Xs,
    Sm,
    #[default]
    Md,
    Lg,
    Xl,
}

impl RatingSize {
    fn dimensions(self) -> (f32, f32) {
        match self {
            Self::Xs => (16., 2.),
            Self::Sm => (20., 2.),
            Self::Md => (24., 4.),
            Self::Lg => (30., 4.),
            Self::Xl => (36., 6.),
        }
    }
}

/// Fractional selection uses integer ticks. One part preserves whole stars.
pub struct RatingFrame {
    pub size: RatingSize,
    pub parts: u8,
    pub ticks: u16,
    pub preview: Option<u16>,
    pub rtl: bool,
    pub disabled: bool,
    pub clearable: bool,
}

impl RatingFrame {
    pub fn new(parts: u8, ticks: u16) -> Self {
        Self {
            size: RatingSize::Md,
            parts: parts.max(1),
            ticks,
            preview: None,
            rtl: false,
            disabled: false,
            clearable: true,
        }
    }

    pub fn change(&self, rating: &AppRating, key: KeyInput) -> Option<u16> {
        if self.disabled || rating.read_only {
            return None;
        }
        let end = u16::from(rating.max) * u16::from(self.parts);
        let tick = self.ticks.min(end);
        let next = match (key, self.rtl) {
            (KeyInput::Home, _) => 0,
            (KeyInput::End, _) => end,
            (KeyInput::Up, _) | (KeyInput::Left, true) | (KeyInput::Right, false) => {
                (tick + 1).min(end)
            }
            (KeyInput::Down, _) | (KeyInput::Left, false) | (KeyInput::Right, true) => {
                tick.saturating_sub(1)
            }
            _ => return None,
        };
        (next != tick).then_some(next)
    }

    pub fn select(&self, rating: &AppRating, base: &str, command: &Command) -> Option<u16> {
        let Command::Click { key } = command else {
            return None;
        };
        let tick = key
            .strip_prefix(base)?
            .strip_prefix(".tick.")?
            .parse::<u16>()
            .ok()?;
        if self.disabled
            || rating.read_only
            || tick == 0
            || tick > u16::from(rating.max) * u16::from(self.parts)
        {
            return None;
        }
        Some(if self.clearable && tick == self.ticks {
            0
        } else {
            tick
        })
    }
}

impl AppRating {
    /// Custom slots are clipped from the reading edge. The host can use
    /// an icon, a vector mark or a themed surface for the two layers.
    pub fn with_slots(
        &self,
        key: &str,
        frame: &RatingFrame,
        mut mark: impl FnMut(String, bool) -> View,
    ) -> View {
        let (side, gap) = frame.size.dimensions();
        let count = u16::from(self.max);
        let parts = u16::from(frame.parts);
        let ticks = if self.read_only || frame.disabled {
            frame.ticks
        } else {
            frame.preview.unwrap_or(frame.ticks)
        };
        let width = (side + gap) * f32::from(count) - gap;
        let rect = |left, w| Layout {
            width: Some(w),
            height: Some(side),
            absolute: Some(AbsolutePosition { left, top: 0. }),
            ..Default::default()
        };
        let mut children = Vec::new();
        for index in 0..count {
            let x = f32::from(if frame.rtl { count - 1 - index } else { index }) * (side + gap);
            let id = format!("{key}.mark.{index}");
            let fill =
                side * f32::from(ticks.saturating_sub(index * parts).min(parts)) / f32::from(parts);
            children.push(
                mark(format!("{id}.empty"), false)
                    .with_layout(rect(x, side))
                    .with_semantics_excluded(),
            );
            if fill > 0. {
                let inset = if frame.rtl { side - fill } else { 0. };
                let full = mark(format!("{id}.full"), true).with_layout(rect(-inset, side));
                children.push(
                    View::group(format!("{id}.clip"), [full])
                        .with_layout(rect(x + inset, fill))
                        .with_hard_clip_rect()
                        .with_semantics_excluded(),
                );
            }
            if self.read_only {
                continue;
            }
            let unit = side / f32::from(parts);
            for part in 0..parts {
                let tick = index * parts + part + 1;
                let left = x + unit * f32::from(if frame.rtl { parts - 1 - part } else { part });
                children.push(
                    View::new(
                        format!("{key}.tick.{tick}"),
                        Widget::HitTarget {
                            label: format!(
                                "{} {} / {}",
                                self.label,
                                f32::from(tick) / f32::from(parts),
                                count
                            ),
                        },
                    )
                    .with_layout(rect(left, unit))
                    .with_semantic_role(Role::Radio)
                    .with_semantic_selected(frame.ticks == tick)
                    .disabled(frame.disabled),
                );
            }
        }
        View::group(key, children)
            .with_layout(Layout {
                width: Some(width),
                height: Some(side),
                ..Default::default()
            })
            .with_semantic_value(format!(
                "{} {} / {}",
                self.label,
                f32::from(frame.ticks) / f32::from(parts),
                count
            ))
    }
}
