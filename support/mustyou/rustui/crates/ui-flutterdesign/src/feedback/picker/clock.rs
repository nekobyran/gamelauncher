//! Time column selection, scroll and keyboard traversal, matching MPTimeGrid.
use super::field::{Type, place};
use super::*;

#[derive(Default)]
pub(super) struct ClockState {
    selected_column: usize,
    offsets: [f32; 4],
    focus: [usize; 4],
    pub active: bool,
}

impl AppPicker {
    fn time_base(&self) -> PrimitiveDateTime {
        if self.kind == AppPickerKind::Time {
            dates::time_picker_base(self.value.start, self.reference_date, self.mounted)
        } else {
            dates::date_time_picker_base(self.value.start, self.now.date())
        }
    }
    pub(super) fn now_value(&self) -> PrimitiveDateTime {
        if self.kind == AppPickerKind::Time {
            dates::time_picker_now(
                self.now,
                self.reference_date.unwrap_or(self.mounted).date(),
                self.show_seconds,
            )
        } else {
            dates::date_time_picker_now(self.now, self.show_seconds)
        }
    }
    pub(super) fn now_blocked(&self) -> bool {
        let current = self.now_value();
        match self.kind {
            AppPickerKind::Date => !self.day_allowed(current.date()),
            AppPickerKind::Time => self.time_blocked(current, AppTimeUnit::Second),
            AppPickerKind::DateTime => {
                !self.day_allowed(current.date()) || self.time_blocked(current, AppTimeUnit::Second)
            }
            AppPickerKind::Range => true,
        }
    }
    pub fn select_now(&mut self) -> AppPickerEvent {
        if !self.show_now_button || self.now_blocked() || !self.usable() {
            return AppPickerEvent::default();
        }
        let now = self.now_value();
        if self.kind == AppPickerKind::Date {
            return self.select_date(now.date());
        }
        let time_only = self.kind == AppPickerKind::Time;
        if !time_only {
            self.show_month(now.date(), true);
        }
        let event = self.commit(AppDateRange::single(Some(now)), time_only);
        if !time_only {
            self.reset_clock();
        }
        event
    }
    pub fn time_blocked(&self, at: PrimitiveDateTime, unit: AppTimeUnit) -> bool {
        let skip = self
            .should_disable_time
            .as_ref()
            .map(|f| f as &dyn Fn(PrimitiveDateTime, AppTimeUnit) -> bool);
        match self.kind {
            AppPickerKind::Time => dates::time_option_disabled(
                at,
                unit,
                self.min.map(|x| x.time()),
                self.max.map(|x| x.time()),
                skip,
            ),
            AppPickerKind::DateTime => {
                dates::date_time_time_option_disabled(at, unit, self.min, self.max, skip)
            }
            _ => true,
        }
    }
    pub fn time_units(&self) -> Vec<AppTimeUnit> {
        if !self.has_clock() {
            return Vec::new();
        }
        dates::time_units(self.is_12h(), self.show_seconds)
    }
    pub fn time_rows(&self, unit: AppTimeUnit) -> Vec<u8> {
        let steps = PickerTimeSteps {
            hour: i32::from(self.hour_step),
            minute: i32::from(self.minute_step),
            second: i32::from(self.second_step),
        };
        dates::time_column(unit, self.is_12h(), self.show_seconds, steps).unwrap_or_default()
    }
    fn selected_row(&self, unit: AppTimeUnit) -> Option<u8> {
        self.value
            .start
            .map(|value| dates::time_selected_raw(value, unit, self.is_12h()))
    }
    pub fn select_time(&mut self, unit: AppTimeUnit, raw: u8) -> AppPickerEvent {
        if !self.usable() || !self.has_clock() {
            return AppPickerEvent::default();
        }
        let Some(index) = self.time_rows(unit).iter().position(|&v| v == raw) else {
            return AppPickerEvent::default();
        };
        let Some(at) = dates::time_candidate(self.time_base(), unit, raw, self.is_12h()) else {
            return AppPickerEvent::default();
        };
        if self.time_blocked(at, unit) {
            return AppPickerEvent::default();
        }
        self.clock.active = true;
        self.clock.selected_column = self.time_units().iter().position(|&x| x == unit).unwrap();
        self.reveal(unit, index);
        self.commit(
            AppDateRange::single(Some(at)),
            self.kind == AppPickerKind::Time && self.close_on_select,
        )
    }
    pub(super) fn side(&self) -> f32 {
        [28., 32., 40., 44., 48.][self.size as usize]
    }
    fn reveal(&mut self, unit: AppTimeUnit, index: usize) {
        let side = self.side();
        let top = index as f32 * (side + 2.);
        self.clock.focus[unit as usize] = index;
        let offset = &mut self.clock.offsets[unit as usize];
        *offset = (*offset).clamp((top - 6. * side).max(0.), top);
    }
    pub fn scroll_time(&mut self, unit: AppTimeUnit, delta: f32) -> bool {
        let rows = self.time_rows(unit);
        if !self.open || rows.is_empty() {
            return false;
        }
        let side = self.side();
        let max = (rows.len() as f32 * (side + 2.) - 2. - 7. * side).max(0.);
        let offset = &mut self.clock.offsets[unit as usize];
        let old = *offset;
        *offset = (old + delta).clamp(0., max);
        old != *offset
    }
    pub(super) fn reset_clock(&mut self) {
        self.clock = ClockState {
            active: self.kind == AppPickerKind::Time,
            ..Default::default()
        };
        for unit in self.time_units() {
            if let Some(raw) = self.selected_row(unit)
                && let Some(index) = self.time_rows(unit).iter().position(|&v| v == raw)
            {
                self.reveal(unit, index);
            }
        }
    }
    pub fn focus_clock(&mut self, unit: AppTimeUnit) -> bool {
        let Some(index) = self.time_units().iter().position(|&u| u == unit) else {
            return false;
        };
        self.clock.active = true;
        self.clock.selected_column = index;
        true
    }
    pub fn clock_page(&mut self, delta: i32) -> AppPickerEvent {
        let units = self.time_units();
        let Some(&unit) = units.get(self.clock.selected_column) else {
            return AppPickerEvent::default();
        };
        let last = self.time_rows(unit).len() - 1;
        let next = self.clock.focus[unit as usize]
            .saturating_add_signed((delta.signum() * 5) as isize)
            .min(last);
        self.reveal(unit, next);
        AppPickerEvent {
            focus_changed: true,
            ..Default::default()
        }
    }
    pub(super) fn clock_key(&mut self, key: KeyInput) -> AppPickerEvent {
        let units = self.time_units();
        if units.is_empty() {
            return AppPickerEvent::default();
        }
        let col = self.clock.selected_column.min(units.len() - 1);
        let unit = units[col];
        let rows = self.time_rows(unit);
        let index = self.clock.focus[unit as usize].min(rows.len() - 1);
        match key {
            KeyInput::Left | KeyInput::Right | KeyInput::Tab => {
                let forward = key == KeyInput::Tab || (key == KeyInput::Right) != self.rtl;
                if forward && col + 1 == units.len() && key == KeyInput::Tab {
                    return self.request_open(false);
                }
                if !forward && col == 0 && self.kind == AppPickerKind::DateTime {
                    self.clock.active = false;
                } else {
                    self.clock.selected_column = if forward {
                        (col + 1).min(units.len() - 1)
                    } else {
                        col.saturating_sub(1)
                    };
                }
            }
            KeyInput::Up => self.reveal(unit, index.saturating_sub(1)),
            KeyInput::Down => self.reveal(unit, (index + 1).min(rows.len() - 1)),
            KeyInput::Home => self.reveal(unit, 0),
            KeyInput::End => self.reveal(unit, rows.len() - 1),
            KeyInput::Enter | KeyInput::Space => return self.select_time(unit, rows[index]),
            _ => return AppPickerEvent::default(),
        }
        AppPickerEvent {
            focus_changed: true,
            ..Default::default()
        }
    }
    pub(super) fn clock_view(&self, key: &str, font: &mut CpuRenderer) -> View {
        use AppTimeUnit::*;
        let units = self.time_units();
        let side = self.side();
        let (w, h) = (1.75 * side, 7. * side);
        let style = Type::body(self.size);
        let total = (w + 4.) * units.len() as f32 - 4.;
        let [primary, on_primary, ..] = self.color.roles();
        let mut columns = Vec::with_capacity(units.len());
        for (column, unit) in units.into_iter().enumerate() {
            let name = match unit {
                Hour => self.labels.hour,
                Minute => self.labels.minute,
                Second => self.labels.second,
                Meridiem => self.labels.meridiem,
            };
            let id = format!("{key}.clock.{column}");
            let selected = self.selected_row(unit);
            let mut items = Vec::new();
            for (index, raw) in self.time_rows(unit).into_iter().enumerate() {
                let top = index as f32 * (side + 2.) - self.clock.offsets[unit as usize];
                if top >= h {
                    break;
                }
                if top + side <= 0. {
                    continue;
                }
                let s = match unit {
                    Hour if self.is_12h() => raw.to_string(),
                    Meridiem => if raw == 0 {
                        self.locale.am
                    } else {
                        self.locale.pm
                    }
                    .to_owned(),
                    _ => format!("{raw:02}"),
                };
                let candidate =
                    dates::time_candidate(self.time_base(), unit, raw, self.is_12h()).unwrap();
                let disabled = self.time_blocked(candidate, unit);
                let chosen = Some(raw) == selected;
                let ink = if chosen && !disabled {
                    on_primary
                } else {
                    ColorRole::OnSurface
                };
                let row = format!("{id}.{raw}");
                let mut layers = Vec::new();
                if chosen && !disabled {
                    let fill = View::new(
                        format!("{row}.fill"),
                        Widget::Surface {
                            color: primary,
                            radius: side / 2.,
                        },
                    )
                    .with_input_excluded()
                    .with_semantics_excluded();
                    layers.push(place(fill, 0., 0., w, side));
                }
                let tw = style.width(font, &s, self.text_scale, self.rtl).min(w);
                let th = (style.line * self.text_scale).round();
                let t = style
                    .text(format!("{row}.text"), &s, ink, Some(self.rtl))
                    .disabled(disabled);
                layers.push(place(t, (w - tw) / 2., (side - th) / 2., tw, th));
                let cell = View::new(
                    row,
                    Widget::HitTarget {
                        label: format!("{s} {name}"),
                    },
                )
                .with_hit_target_style(
                    HitTargetStyle::new(ink, side / 2., 0.08, 0.1, 0.1).with_keyboard_focus_only(),
                )
                .with_semantic_selected(chosen)
                .disabled(disabled)
                .with_children(layers);
                items.push(place(cell, 0., top, w, side));
            }
            let x = (w + 4.) * column as f32;
            let list = View::group(id, items)
                .with_semantic_role(Role::ScrollView)
                .with_semantic_value(name)
                .with_hard_clip_rect();
            columns.push(place(
                list,
                if self.rtl { total - w - x } else { x },
                0.,
                w,
                h,
            ));
        }
        View::group(format!("{key}.clock"), columns)
            .with_semantic_value(self.display_value())
            .with_layout(Layout {
                width: Some(total),
                height: Some(h),
                ..Default::default()
            })
    }
}
