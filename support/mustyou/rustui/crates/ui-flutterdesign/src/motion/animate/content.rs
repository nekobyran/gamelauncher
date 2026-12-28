//! Single-line counter, split text and grapheme-aware typing effects.
use super::*;

impl AppAnimate {
    pub(super) fn typing_state(&self) -> (usize, bool) {
        let Typing {
            ref text,
            speed,
            hold,
            erase,
            erase_speed,
            ..
        } = self.effect
        else {
            return (0, true);
        };
        let count = effect_text::grapheme_count(text);
        if count == 0 || self.reduced {
            return (count, true);
        }
        if !self.started || self.elapsed.is_zero() || self.elapsed < self.timing.delay {
            return (0, false);
        }
        // The first character is revealed by the initial delay timer,
        // not after one additional character interval.
        let elapsed = (self.elapsed - self.timing.delay).as_micros();
        let step = self.timing.duration.map_or_else(
            || (1_000_000. / speed.max(1.)).round() as u128,
            |span| span.as_micros() / count as u128,
        );
        let delete = (1_000_000. / erase_speed.unwrap_or(speed * 2.).max(1.)).round() as u128;
        let entering = step * (count - 1) as u128;
        let hold_until = entering + hold.as_micros();
        let cycle = (hold_until
            + if erase {
                delete * (count - 1) as u128
            } else {
                0
            }
            + step)
            .max(1);
        let turn = elapsed / cycle;
        let offset = elapsed % cycle;
        if self.timing.repeat.is_some_and(|n| {
            turn >= u128::from(n.max(1)) || turn + 1 == u128::from(n.max(1)) && offset >= entering
        }) {
            return (count, true);
        }
        let shown = if offset < entering {
            1 + (offset / step) as usize
        } else if offset < hold_until {
            count
        } else if erase && delete != 0 {
            count.saturating_sub(1 + ((offset - hold_until) / delete) as usize)
        } else {
            0
        };
        (shown, false)
    }
    pub fn current_text(&self) -> Option<String> {
        match &self.effect {
            Counter { from, to, format } => {
                let t = self.progress(0, 1);
                let value = from * (1. - t) + to * t;
                Some(format.unwrap_or(effect_text::grouped_number)(value))
            }
            Scramble {
                text,
                alphabet,
                spread,
                tick,
            } => {
                let t = self.progress(0, 1);
                let length = self.duration().as_micros();
                let beat = (t * length as f64 / tick.as_micros().clamp(1, 1 << 40) as f64).floor()
                    as usize;
                Some(effect_text::scramble(text, alphabet, t, *spread, beat))
            }
            Typing { text, .. } => {
                Some(effect_text::prefix(text, self.typing_state().0).to_owned())
            }
            Split { text, .. } => Some(text.clone()),
            _ => None,
        }
    }
    fn text_measure(&self, font: &mut CpuRenderer, s: &str) -> Size {
        let scale = self.text_scale;
        let style = TextStyle {
            size: self.style.size * scale,
            ..self.style
        };
        let direction = if self.rtl {
            TextDirection::RightToLeft
        } else {
            TextDirection::LeftToRight
        };
        let metrics = font.measure_styled_text_in_direction(s, style, None, direction);
        Size::new(
            if s.is_empty() { 0. } else { metrics.width },
            style
                .line_height
                .map_or(metrics.height, |v| (v * style.size).round()),
        )
    }
    fn label(&self, id: String, text: &str) -> View {
        View::new(
            id,
            Widget::Text {
                text: text.to_owned(),
                size: self.style.size,
                color: self.text_color,
                heading: false,
            },
        )
        .with_text_format(TextFormat {
            line_height: self.style.line_height,
            weight: self.style.weight,
            letter_spacing: self.style.letter_spacing,
            rtl: Some(self.rtl),
            platform_even_leading: true,
            ..Default::default()
        })
        .with_semantics_excluded()
        .with_input_excluded()
    }
    pub(super) fn text_view(&self, key: &str, font: &mut CpuRenderer) -> View {
        if let Split {
            ref text,
            characters,
            alignment,
            ..
        } = self.effect
        {
            return self.split_view(key, font, text, characters, alignment);
        }
        let value = self
            .current_text()
            .expect("a text effect produces a string");
        let spoken = match &self.effect {
            Counter { to, format, .. } => format.unwrap_or(effect_text::grouped_number)(*to),
            Scramble { text, .. } | Typing { text, .. } => text.clone(),
            _ => unreachable!(),
        };
        let mut reserve = self.text_measure(font, &value);
        let mut children = Vec::new();
        if let Typing { text, caret, .. } = &self.effect {
            let mark = caret.as_deref().unwrap_or("");
            reserve = self.text_measure(font, &format!("{text}{mark}"));
            if !mark.is_empty()
                && (self.reduced || self.caret_elapsed.as_micros() % 1_000_000 < 550_000)
            {
                let typed = self.text_measure(font, &value);
                let cursor = self.text_measure(font, mark);
                let x = if self.rtl {
                    reserve.width - typed.width - cursor.width
                } else {
                    typed.width
                };
                let v = self.label(format!("{key}.caret"), mark);
                children.push(at(v, x, 0., cursor));
            }
        }
        if !value.is_empty() {
            let size = self.text_measure(font, &value);
            let x = if self.rtl {
                reserve.width - size.width
            } else {
                0.
            };
            let child = self.label(format!("{key}.text"), &value);
            children.push(at(child, x, 0., size));
        }
        layer(key.into(), children, reserve)
            .with_semantic_role(Role::Text)
            .with_semantic_value(spoken)
    }
    fn split_view(
        &self,
        key: &str,
        font: &mut CpuRenderer,
        text: &str,
        characters: bool,
        alignment: AppAnimateAlignment,
    ) -> View {
        // A word remains a wrap unit even if its letters animate separately.
        // Scripts which do not need word separators can wrap per grapheme.
        let limit = self.viewport.map_or(f32::INFINITY, |s| s.width);
        let groups = effect_text::split_text(text, false);
        let mut rows = Vec::<(Vec<(String, Size)>, f32)>::new();
        let mut row = Vec::new();
        let (mut width, mut max_width, mut height) = (0_f32, 0_f32, 0_f32);
        let mut count = 0;
        for word in groups {
            let glue=word.chars().any(|c|matches!(c as u32,0x0e00..=0x0eff|0x1000..=0x109f|0x1780..=0x17ff|0x3040..=0x30ff|0x3400..=0x9fff|0x20000..=0x323af));
            let pieces = effect_text::split_text(&word, characters);
            let mut word_width = 0.;
            let mut block = Vec::new();
            for part in pieces {
                let size = self.text_measure(font, &part);
                height = height.max(size.height);
                word_width += size.width;
                block.push((part, size));
            }
            count += block.len();
            if !glue && width + word_width > limit && !row.is_empty() {
                max_width = max_width.max(width);
                rows.push((std::mem::take(&mut row), width));
                width = 0.;
            }
            for (part, size) in block {
                if glue && width + size.width > limit && !row.is_empty() {
                    max_width = max_width.max(width);
                    rows.push((std::mem::take(&mut row), width));
                    width = 0.;
                }
                width += size.width;
                row.push((part, size));
            }
        }
        if !row.is_empty() {
            max_width = max_width.max(width);
            rows.push((row, width));
        }
        let full_width = max_width.min(limit);
        let mut offset = 0.;
        let mut items = Vec::with_capacity(count);
        for (row, width) in rows {
            let mut left = match alignment {
                AppAnimateAlignment::Start => 0.,
                AppAnimateAlignment::Center => (full_width - width) / 2.,
                AppAnimateAlignment::End => full_width - width,
            };
            for (part, size) in row {
                let i = items.len();
                let child = self.label(format!("{key}.text.{i}"), &part);
                let view =
                    self.frame(i, count, size)
                        .apply(&format!("{key}.piece.{i}"), child, size);
                let x = if self.rtl {
                    full_width - size.width - left
                } else {
                    left
                };
                items.push(at(view, x, offset, size));
                left += size.width;
            }
            offset += height;
        }
        layer(key.into(), items, Size::new(full_width, offset))
            .with_semantic_role(Role::Text)
            .with_semantic_value(text)
    }
}
