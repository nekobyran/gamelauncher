//! Material Plus UI 1.14.0 picker.dart, field.dart and bidi.dart (MIT).
use super::*;

#[derive(Clone, Copy)]
pub(in crate::feedback) struct Type {
    pub size: f32,
    pub line: f32,
    pub tracking: f32,
    pub weight: f32,
}
impl Type {
    pub const SMALL: Self = Self {
        size: 12.,
        line: 16.,
        tracking: 0.4,
        weight: 400.,
    };
    pub const LABEL: Self = Self {
        size: 14.,
        line: 20.,
        tracking: 0.1,
        weight: 500.,
    };
    pub fn body(size: FeedbackSize) -> Self {
        if matches!(size, FeedbackSize::Xs | FeedbackSize::Sm) {
            Self {
                size: 14.,
                line: 20.,
                tracking: 0.25,
                weight: 400.,
            }
        } else {
            Self {
                size: 16.,
                line: 24.,
                tracking: 0.5,
                weight: 400.,
            }
        }
    }
    pub fn width(self, font: &mut CpuRenderer, s: &str, scale: f32, rtl: bool) -> f32 {
        if s.is_empty() {
            return 0.;
        }
        let direction = if rtl {
            TextDirection::RightToLeft
        } else {
            TextDirection::LeftToRight
        };
        font.measure_styled_text_in_direction(
            s,
            TextStyle {
                size: self.size * scale,
                weight: self.weight,
                letter_spacing: self.tracking,
                line_height: Some(self.line / self.size),
            },
            None,
            direction,
        )
        .width
    }
    pub fn text(self, id: String, s: &str, ink: ColorRole, dir: Option<bool>) -> View {
        View::new(
            id,
            Widget::Text {
                text: s.to_owned(),
                size: self.size,
                color: ink,
                heading: false,
            },
        )
        .with_text_format(TextFormat {
            weight: self.weight,
            letter_spacing: self.tracking,
            line_height: Some(self.line / self.size),
            rtl: dir,
            platform_even_leading: true,
            overflow: TextOverflow::Ellipsis,
            ..Default::default()
        })
        .with_input_excluded()
        .with_semantics_excluded()
    }
}

pub(super) fn place(mut v: View, x: f32, y: f32, w: f32, h: f32) -> View {
    v.layout.absolute = Some(AbsolutePosition { left: x, top: y });
    v.layout.width = Some(w);
    v.layout.height = Some(h);
    v
}

fn glyph(id: String, icon: VectorIcon, size: f32, color: ColorRole, alpha: u8) -> View {
    View::new(
        id,
        Widget::VectorIcon {
            icon,
            size,
            color,
            alpha,
        },
    )
    .with_semantics_excluded()
    .with_input_excluded()
}
impl AppPicker {
    fn widest(&self, font: &mut CpuRenderer, style: Type) -> f32 {
        // The trigger reserves the same sample strings as upstream, including
        // the additional noon case. Nothing here participates in hit testing.
        let mut max: f32 = 0.;
        let mut used = std::collections::BTreeSet::new();
        for index in 0u8..=24 {
            let (month, day, hour) = if index == 24 {
                (1, 22, 12)
            } else {
                (index % 12 + 1, 21 + index % 7, index)
            };
            let sample = Date::from_calendar_date(2027, Month::try_from(month).unwrap(), day)
                .unwrap()
                .with_hms(hour, 58, 58)
                .unwrap();
            let text = self.format_value(sample);
            if used.insert(text.clone()) {
                max = max.max(style.width(font, &text, self.text_scale, self.rtl));
            }
        }
        max
    }

    /// The popup can be hosted in a separate overlay with popup_view.
    pub fn view(&self, key: &str, font: &mut CpuRenderer, available: f32) -> View {
        use ColorRole::*;
        let i = self.size as usize;
        let style = Type::body(self.size);
        let line = (style.line * self.text_scale).round();
        let h = ([32_f32, 40., 56., 64., 72.][i]).max(line);
        let icon = [16., 18., 20., 22., 24.][i];
        let pad = [8., 12., 16., 16., 20.][i];
        let start = pad + if self.show_start_icon { icon + 8. } else { 0. };
        let empty = self.value.is_empty();
        let clear = self.clearable && !empty && self.usable();
        let tail = if clear { 40. } else { pad };
        let range = self.kind == AppPickerKind::Range;
        let separator = if range { icon + 12. } else { 0. };
        let mut slots = Vec::with_capacity(2);
        let widest = if self.full_width {
            0.
        } else {
            self.widest(font, style)
        };
        for (date, hint) in [
            (self.value.start, &self.placeholder),
            (self.value.end, &self.end_placeholder),
        ] {
            let text = date
                .map(|v| self.format_value(v))
                .unwrap_or_else(|| hint.clone().unwrap_or_default());
            let ideal = widest
                .max(style.width(font, &text, self.text_scale, self.rtl))
                .max(
                    hint.as_ref()
                        .map_or(0., |s| style.width(font, s, self.text_scale, self.rtl)),
                );
            slots.push((text, ideal, date.is_none()));
            if !range {
                break;
            }
        }
        let focused = self.focused && !self.open && !self.disabled;
        let invalid = self.error_message.is_some();
        let label = self.label.as_ref().map(|s| {
            if self.required {
                format!("{s} *")
            } else {
                s.clone()
            }
        });
        let raised = label.is_none()
            || !self.floating_label
            || !empty
            || self.open
            || self.show_start_icon
            || focused;
        let label_ty = if raised { Type::SMALL } else { style };
        let label_width = label
            .as_ref()
            .map_or(0., |s| label_ty.width(font, s, self.text_scale, self.rtl));
        let preferred = start + tail + separator + slots.iter().map(|s| s.1).sum::<f32>();
        let supporting = self.error_message.as_ref().or(self.description.as_ref());
        let support_width = supporting.map_or(0., |s| {
            Type::SMALL.width(font, s, self.text_scale, self.rtl) + 2. * pad
        });
        let width = if self.full_width {
            available
        } else {
            preferred
                .max(label_width + 2. * pad)
                .max(support_width)
                .min(available)
        };
        let room = (width - start - tail - separator).max(0.) / (slots.len() as f32);
        let x = |offset: f32, w: f32| if self.rtl { width - offset - w } else { offset };
        let mut body = Vec::new();
        let accent = if invalid {
            Error
        } else if focused {
            Primary
        } else {
            OnSurfaceVariant
        };
        let muted = if self.disabled {
            OnSurface
        } else {
            OnSurfaceVariant
        };
        let ink = if self.disabled {
            OnSurface
        } else if invalid || focused {
            accent
        } else if self.hovered {
            OnSurface
        } else {
            Outline
        };
        let symbol = |id: &str, kind| {
            glyph(
                format!("{key}.{id}"),
                kind,
                icon,
                muted,
                if self.disabled { 97 } else { 255 },
            )
        };
        if self.show_start_icon {
            let default_icon = if self.kind == AppPickerKind::Time {
                VectorIcon::PickerClock
            } else {
                VectorIcon::PickerCalendar
            };
            body.push(place(
                symbol("leading", self.start_icon.unwrap_or(default_icon)),
                x(pad, icon),
                (h - icon) * 0.5,
                icon,
                icon,
            ));
        }
        let mut offset = start;
        for (index, (s, preferred, placeholder)) in slots.into_iter().enumerate() {
            let cell = if self.full_width {
                room
            } else {
                preferred.min(room)
            };
            if !s.is_empty() && (!placeholder || raised) {
                let color = if placeholder { muted } else { OnSurface };
                let dir = Some(self.rtl);
                let w = style.width(font, &s, self.text_scale, self.rtl).min(cell);
                let t = style
                    .text(format!("{key}.value.{index}"), &s, color, dir)
                    .disabled(self.disabled);
                body.push(place(t, x(offset, w), (h - line) / 2., w, line));
            }
            offset += cell;
            if range && index == 0 {
                offset += 6.;
                let arrow = symbol("separator", VectorIcon::PickerRange { rtl: self.rtl });
                body.push(place(arrow, x(offset, icon), (h - icon) / 2., icon, icon));
                offset += icon + 6.;
            }
        }
        let mut gap = (0_f32, 0_f32);
        if let Some(label) = label {
            let w = label_width.min((width - 2. * pad).max(0.));
            let th = label_ty.size * self.text_scale;
            let lx = x(pad, w);
            let y = if raised { -th / 2. } else { (h - th) / 2. };
            if raised {
                gap = ((lx - 4.).max(0.), lx + w + 4.);
            }
            let ty = Type {
                line: label_ty.size,
                ..label_ty
            };
            let title = ty
                .text(format!("{key}.label"), &label, accent, Some(self.rtl))
                .disabled(self.disabled);
            body.push(place(title, lx, y, w, th));
        }
        let outline = glyph(
            format!("{key}.outline"),
            VectorIcon::PickerOutline {
                stroke: if focused { 2 } else { 1 },
                gap_start: gap.0.to_bits(),
                gap_end: gap.1.to_bits(),
            },
            h,
            ink,
            if self.disabled { 31 } else { 255 },
        );
        body.push(place(outline, 0., 0., width, h));
        let name = self
            .semantic_label
            .as_ref()
            .or(self.label.as_ref())
            .or(self.placeholder.as_ref())
            .cloned()
            .unwrap_or_default();
        let trigger = View::new(format!("{key}.trigger"), Widget::HitTarget { label: name })
            .with_semantic_expanded(self.open)
            .with_semantic_value(self.display_value())
            .disabled(self.disabled);
        body.push(place(trigger, 0., 0., width, h));
        if clear {
            let clear_button = View::new(
                format!("{key}.clear"),
                Widget::HitTarget {
                    label: self.labels.clear.to_owned(),
                },
            )
            .with_hit_target_style(
                HitTargetStyle::new(OnSurfaceVariant, 16., 0.08, 0.1, 0.1)
                    .with_keyboard_focus_only(),
            )
            .with_children([place(
                symbol("clear.glyph", VectorIcon::PickerClear),
                (32. - icon) / 2.,
                (32. - icon) / 2.,
                icon,
                icon,
            )]);
            body.push(place(
                clear_button,
                x(width - 36., 32.),
                (h - 32.) / 2.,
                32.,
                32.,
            ));
        }
        let mut total = h;
        if let Some(s) = supporting {
            let w = (width - pad * 2.).max(0.);
            let th = Type::SMALL.line * self.text_scale;
            let t = Type::SMALL
                .text(
                    format!("{key}.support"),
                    s,
                    if invalid { Error } else { muted },
                    Some(self.rtl),
                )
                .disabled(self.disabled);
            body.push(place(t, pad, h + 4., w, th));
            total += 4. + th;
        }
        View::group(key.to_owned(), body).with_layout(Layout {
            width: Some(width),
            height: Some(total),
            ..Default::default()
        })
    }
}
