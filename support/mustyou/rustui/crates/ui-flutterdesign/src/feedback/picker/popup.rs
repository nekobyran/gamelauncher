//! Portal content and interaction for the four Material Plus pickers.
use super::field::{Type, place};
use super::*;
use ui_core::Size;

fn divider(id: String, x: f32, y: f32, w: f32, h: f32) -> View {
    place(
        View::new(
            id,
            Widget::Surface {
                color: ColorRole::OutlineVariant,
                radius: 0.,
            },
        )
        .with_semantics_excluded()
        .with_input_excluded(),
        x,
        y,
        w,
        h,
    )
}
impl AppPicker {
    pub fn command(&mut self, key: &str, cmd: &Command, reduced: bool) -> AppPickerEvent {
        let Command::Click { key: id } = cmd else {
            return AppPickerEvent::default();
        };
        let Some(id) = id.strip_prefix(key).and_then(|s| s.strip_prefix('.')) else {
            return AppPickerEvent::default();
        };
        if !self.usable() {
            return AppPickerEvent::default();
        }
        if id == "trigger" {
            return self.request_open(!self.open);
        }
        if id == "clear" {
            return self.clear();
        }
        if !self.open {
            return AppPickerEvent::default();
        }
        match id {
            "done" | "dismiss" => return self.request_open(false),
            "now" => return self.select_now(),
            "reset" if self.clearable => {
                let mut result = self.clear();
                let close = self.request_open(false);
                result.open = close.open;
                result.focus_trigger = close.focus_trigger;
                return result;
            }
            _ => {}
        }
        if let Some(index) = id.strip_prefix("preset.").and_then(|s| s.parse().ok()) {
            return self.select_preset(index);
        }
        if let Some((col, raw)) = id.strip_prefix("clock.").and_then(|s| s.split_once('.'))
            && let Ok(col) = col.parse::<usize>()
            && let Ok(raw) = raw.parse::<u8>()
            && let Some(&unit) = self.time_units().get(col)
        {
            return self.select_time(unit, raw);
        }
        self.refresh_calendar();
        for second in [false, true] {
            if !self.has_calendar() || (second && !self.two_months()) {
                continue;
            }
            let suffix = if second { "following" } else { "calendar" };
            if id.strip_prefix(suffix).is_some_and(|s| s.starts_with('.')) {
                self.clock.active = false;
                let model = if second {
                    &mut self.following
                } else {
                    &mut self.calendar
                };
                let event = model.command(&format!("{key}.{suffix}"), cmd, reduced);
                return self.calendar_event(event, second, reduced);
            }
        }
        AppPickerEvent::default()
    }

    pub fn key(&mut self, key: KeyInput, reduced: bool) -> AppPickerEvent {
        if !self.usable() {
            return AppPickerEvent::default();
        }
        if matches!(key, KeyInput::Delete | KeyInput::Backspace) && !self.open {
            return self.clear();
        }
        if !self.open {
            return if matches!(
                key,
                KeyInput::Enter | KeyInput::Space | KeyInput::Down | KeyInput::Up
            ) {
                self.request_open(true)
            } else {
                AppPickerEvent::default()
            };
        }
        if key == KeyInput::Escape {
            return self.request_open(false);
        }
        if self.clock.active {
            return self.clock_key(key);
        }
        if key == KeyInput::Tab {
            if self.has_clock() {
                self.focus_clock(AppTimeUnit::Hour);
                return AppPickerEvent {
                    focus_changed: true,
                    ..Default::default()
                };
            }
            return self.request_open(false);
        }
        let event = self.calendar.key(key, reduced);
        self.calendar_event(event, false, reduced)
    }
    pub fn page_key(&mut self, delta: i32, shift: bool, reduced: bool) -> AppPickerEvent {
        if !self.open || !self.usable() {
            return AppPickerEvent::default();
        }
        if self.clock.active {
            return self.clock_page(delta);
        }
        let event = self.calendar.page_key(delta, shift, reduced);
        self.calendar_event(event, false, reduced)
    }
    pub fn preview_key(&mut self, base: &str, hovered: Option<&str>) -> bool {
        let date = hovered
            .and_then(|s| s.strip_prefix(base))
            .and_then(|id| {
                id.strip_prefix(".calendar.cell.")
                    .or_else(|| id.strip_prefix(".following.cell."))
            })
            .and_then(|s| s.parse::<i32>().ok())
            .and_then(|v| Date::from_julian_day(v).ok());
        self.hover_date(date)
    }
    pub fn scroll_popup(&mut self, dx: f32, dy: f32) {
        self.horizontal = (self.horizontal + dx).max(0.);
        self.vertical = (self.vertical + dy).max(0.);
    }
    pub fn scroll_presets(&mut self, dy: f32) {
        self.preset_scroll = (self.preset_scroll + dy).max(0.);
    }
    fn step_height(&self) -> f32 {
        [32., 32., 40., 40., 56.][self.size as usize]
    }
    fn action(
        &self,
        font: &mut CpuRenderer,
        id: String,
        label: &str,
        solid: bool,
        disabled: bool,
    ) -> View {
        let h = self.step_height();
        let pad = if h == 32. {
            12.
        } else if h == 40. {
            16.
        } else {
            24.
        };
        let style = if h > 40. {
            Type {
                size: 16.,
                line: 24.,
                tracking: 0.15,
                weight: 500.,
            }
        } else {
            Type::LABEL
        };
        let tw = style.width(font, label, self.text_scale, self.rtl);
        let th = (style.line * self.text_scale).round();
        let w = tw + 2. * pad;
        let [primary, on_primary, ..] = self.color.roles();
        let ink = if solid { on_primary } else { primary };
        let mut children = Vec::new();
        if solid {
            let face = View::new(
                format!("{id}.fill"),
                Widget::Surface {
                    color: primary,
                    radius: h / 2.,
                },
            )
            .with_semantics_excluded()
            .with_input_excluded();
            children.push(place(face, 0., 0., w, h));
        }
        let text = style
            .text(format!("{id}.label"), label, ink, Some(self.rtl))
            .disabled(disabled);
        children.push(place(text, pad, (h - th) / 2., tw, th));
        View::new(
            id,
            Widget::HitTarget {
                label: label.to_owned(),
            },
        )
        .with_hit_target_style(
            HitTargetStyle::new(ink, h / 2., 0.08, 0.1, 0.1).with_keyboard_focus_only(),
        )
        .with_children(children)
        .disabled(disabled)
        .with_layout(Layout {
            width: Some(w),
            height: Some(h),
            ..Default::default()
        })
    }
    fn actions(&self, key: &str, font: &mut CpuRenderer) -> Vec<View> {
        let mut actions = Vec::new();
        let mut add = |suffix: &str, label: &str, filled, disabled| {
            actions.push(self.action(font, format!("{key}.{suffix}"), label, filled, disabled))
        };
        if self.clearable {
            add("reset", self.labels.clear, false, false);
        }
        if self.show_now_button && self.kind != AppPickerKind::Range {
            let caption = if self.kind == AppPickerKind::Date {
                match self.precision {
                    AppDatePrecision::Day => self.labels.today,
                    AppDatePrecision::Month => self.labels.this_month,
                    AppDatePrecision::Year => self.labels.this_year,
                }
            } else {
                self.labels.now
            };
            add("now", caption, false, self.now_blocked());
        }
        if self.kind == AppPickerKind::DateTime
            || (self.kind == AppPickerKind::Time && !self.close_on_select)
        {
            add("done", self.labels.done, true, false);
        }
        actions
    }
    fn preset_panel(&self, key: &str, font: &mut CpuRenderer) -> View {
        let h = self.step_height();
        let height = (h * self.presets.len() as f32).min(self.side() * 8.);
        let offset = self
            .preset_scroll
            .min(h * self.presets.len() as f32 - height);
        let mut children = Vec::new();
        let mut width = 0_f32;
        for (i, preset) in self.presets.iter().enumerate() {
            let action = self.action(
                font,
                format!("{key}.preset.{i}"),
                &preset.label,
                false,
                false,
            );
            let w = action.layout.width.unwrap();
            width = width.max(w);
            children.push(place(action, 0., i as f32 * h - offset, w, h));
        }
        if self.rtl {
            for item in &mut children {
                item.layout.absolute.as_mut().unwrap().left =
                    width + 7. - item.layout.width.unwrap();
            }
        }
        let x = if self.rtl { 0. } else { width + 6. };
        children.push(divider(format!("{key}.presets.line"), x, 0., 1., height));
        View::group(format!("{key}.presets"), children)
            .with_hard_clip_rect()
            .with_semantic_role(Role::ScrollView)
            .with_layout(Layout {
                width: Some(width + 7.),
                height: Some(height),
                ..Default::default()
            })
    }
    /// Use in an overlay four logical pixels from the trigger. Pass the
    /// actual free viewport so long rows and paired calendars can scroll.
    pub fn popup_view(&self, key: &str, font: &mut CpuRenderer, available: Size) -> Option<View> {
        if !self.open {
            return None;
        }
        let pad = [6., 8., 10., 12., 14.][self.size as usize];
        let mut parts = Vec::new();
        if self.kind == AppPickerKind::Range && !self.presets.is_empty() {
            parts.push(self.preset_panel(key, font));
        }
        if self.has_calendar() {
            parts.push(self.calendar.view(&format!("{key}.calendar"), font));
            if self.two_months() {
                parts.push(self.following.view(&format!("{key}.following"), font));
            }
        }
        if self.kind == AppPickerKind::DateTime {
            let height = parts[0].layout.height.unwrap();
            parts.push(divider(format!("{key}.divider"), 0., 0., 1., height));
        }
        if self.has_clock() {
            parts.push(self.clock_view(key, font));
        }
        let mut width = parts.iter().map(|v| v.layout.width.unwrap()).sum::<f32>()
            + 8. * (parts.len() - 1) as f32;
        let mut height = parts
            .iter()
            .map(|v| v.layout.height.unwrap())
            .fold(0., f32::max);
        let mut children = Vec::new();
        let actions = self.actions(key, font);
        let hint = if self.kind == AppPickerKind::Range {
            dates::range_hint(
                self.anchor,
                dates::PickerDateRange {
                    start: self.value.start.map(|v| v.date()),
                    end: self.value.end.map(|v| v.date()),
                },
                &self.labels,
            )
        } else {
            None
        };
        let action_width = actions
            .iter()
            .map(|v| v.layout.width.unwrap() + 4.)
            .sum::<f32>();
        width = width.max((action_width - 4.).max(0.));
        let x = |offset: f32, w: f32| if self.rtl { width - offset - w } else { offset };
        let mut offset = 0.;
        for part in parts {
            let w = part.layout.width.unwrap();
            let h = part.layout.height.unwrap();
            children.push(place(part, x(offset, w), 0., w, h));
            offset += w + 8.;
        }
        if hint.is_some() || !actions.is_empty() {
            height += 6.;
            children.push(divider(format!("{key}.footer.line"), 0., height, width, 1.));
            height += 7.;
            let h = if actions.is_empty() {
                (Type::SMALL.line * self.text_scale).round()
            } else {
                self.step_height()
            };
            let mut end = width;
            for action in actions.into_iter().rev() {
                let w = action.layout.width.unwrap();
                end -= w;
                children.push(place(action, x(end, w), height, w, h));
                end -= 4.;
            }
            if let Some(s) = hint {
                let ty = Type::SMALL;
                let th = (ty.line * self.text_scale).round();
                let tw = ty
                    .width(font, s, self.text_scale, self.rtl)
                    .min(end.max(0.));
                let text = ty.text(
                    format!("{key}.hint"),
                    s,
                    ColorRole::OnSurfaceVariant,
                    Some(self.rtl),
                );
                children.push(place(text, x(0., tw), height + (h - th) / 2., tw, th));
            }
            height += h;
        }
        let viewport = Size::new(
            width.min((available.width - 2. * pad).max(0.)),
            height.min((available.height - 2. * pad).max(0.)),
        );
        let dx = self.horizontal.min(width - viewport.width);
        let dy = self.vertical.min(height - viewport.height);
        let origin = if self.rtl {
            viewport.width - width + dx
        } else {
            -dx
        };
        let content = place(
            View::group(format!("{key}.content"), children),
            origin,
            -dy,
            width,
            height,
        );
        let scroller = View::group(format!("{key}.scroll"), [content])
            .with_hard_clip_rect()
            .with_semantic_role(Role::ScrollView);
        Some(
            View::new(
                format!("{key}.popup"),
                Widget::Surface {
                    color: ColorRole::SurfaceContainer,
                    radius: 12.,
                },
            )
            .with_box_shadows(footer::shadows(2))
            .with_semantic_role(Role::Dialog)
            .with_children([place(scroller, pad, pad, viewport.width, viewport.height)])
            .with_layout(Layout {
                width: Some(viewport.width + 2. * pad),
                height: Some(viewport.height + 2. * pad),
                ..Default::default()
            }),
        )
    }
}
