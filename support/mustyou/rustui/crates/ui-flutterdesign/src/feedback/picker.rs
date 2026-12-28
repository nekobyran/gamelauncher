//! Date, date range, time and combined date-time controls. The owning host
//! supplies the clock, so opening a picker never consults the machine time.
//! Material Plus UI 1.14.0 (MIT), see main/docs/third-party/material-plus-ui-LICENSE.txt.
use super::picker_dates::{
    self as dates, PickerMessages, PickerTimeSteps, PickerTimeUnit as AppTimeUnit,
};
use super::{
    AppCalendar, AppCalendarEvent, AppDatePrecision, AppPickerColor, Date, DateLocale,
    FeedbackSize, Month, PrimitiveDateTime, Weekday,
    date_math::{add_months, first_of_month, start_of_unit, to_iso_unit},
    footer,
};
use clock::ClockState;
use std::time::Duration;
use ui_core::{
    AbsolutePosition, ColorRole, Command, KeyInput, Layout, Role, TextFormat, View, Widget,
    model::{HitTargetStyle, TextOverflow, VectorIcon},
};
use ui_render::{CpuRenderer, TextDirection, TextStyle};
mod clock;
mod field;
pub(super) use field::Type as ControlType;
mod popup;

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq)]
pub struct AppDateRange {
    pub start: Option<PrimitiveDateTime>,
    pub end: Option<PrimitiveDateTime>,
}
impl AppDateRange {
    pub fn new(start: Date, end: Date) -> Self {
        Self {
            start: Some(start.min(end).midnight()),
            end: Some(start.max(end).midnight()),
        }
    }
    pub fn single(value: Option<PrimitiveDateTime>) -> Self {
        Self {
            start: value,
            end: None,
        }
    }
    pub fn is_empty(self) -> bool {
        self.start.is_none() && self.end.is_none()
    }
}
pub struct AppDateRangePreset {
    pub label: String,
    pub range: AppDateRange,
}
#[derive(Default, Copy, Clone, Debug, PartialEq, Eq)]
pub struct AppPickerEvent {
    /// None means no change. A present, empty range represents Clear.
    pub changed: Option<AppDateRange>,
    pub open: Option<bool>,
    pub calendar: AppCalendarEvent,
    pub focus_trigger: bool,
    pub focus_changed: bool,
}
impl AppPickerEvent {
    pub fn handled(self) -> bool {
        self != Self::default()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppPickerKind {
    Date,
    Range,
    Time,
    DateTime,
}

pub struct AppPicker {
    kind: AppPickerKind,
    now: PrimitiveDateTime,
    mounted: PrimitiveDateTime,
    value: AppDateRange,
    open: bool,
    value_controlled: bool,
    open_controlled: bool,
    anchor: Option<Date>,
    preview: Option<Date>,
    calendar: AppCalendar,
    following: AppCalendar,
    pub default_month: Option<Date>,
    pub min: Option<PrimitiveDateTime>,
    pub max: Option<PrimitiveDateTime>,
    pub reference_date: Option<PrimitiveDateTime>,
    pub should_disable_date: Option<fn(Date) -> bool>,
    pub should_disable_time: Option<fn(PrimitiveDateTime, AppTimeUnit) -> bool>,
    pub precision: AppDatePrecision,
    pub week_starts_on: Option<Weekday>,
    pub locale: DateLocale,
    pub labels: PickerMessages,
    pub format: Option<fn(PrimitiveDateTime) -> String>,
    pub show_seconds: bool,
    pub hour12: Option<bool>,
    pub hour_step: u8,
    pub minute_step: u8,
    pub second_step: u8,
    pub month_count: u8,
    pub presets: Vec<AppDateRangePreset>,
    pub close_on_select: bool,
    pub show_now_button: bool,
    pub clearable: bool,
    pub size: FeedbackSize,
    pub color: AppPickerColor,
    pub rtl: bool,
    pub text_scale: f32,
    pub label: Option<String>,
    pub placeholder: Option<String>,
    pub end_placeholder: Option<String>,
    pub floating_label: bool,
    pub semantic_label: Option<String>,
    pub description: Option<String>,
    pub error_message: Option<String>,
    pub show_start_icon: bool,
    pub start_icon: Option<VectorIcon>,
    pub required: bool,
    pub disabled: bool,
    pub read_only: bool,
    pub full_width: bool,
    pub focused: bool,
    pub hovered: bool,
    clock: ClockState,
    horizontal: f32,
    vertical: f32,
    preset_scroll: f32,
}

macro_rules! picker {
    ($name:ident,$kind:ident) => {
        pub struct $name(AppPicker);
        impl $name {
            pub fn new(now: PrimitiveDateTime) -> Self {
                Self(AppPicker::new(AppPickerKind::$kind, now))
            }
            pub fn view(&self, key: &str, font: &mut CpuRenderer, available: f32) -> View {
                self.0.view(key, font, available)
            }
            pub fn into_picker(self) -> AppPicker {
                self.0
            }
        }
        impl std::ops::Deref for $name {
            type Target = AppPicker;
            fn deref(&self) -> &AppPicker {
                &self.0
            }
        }
        impl std::ops::DerefMut for $name {
            fn deref_mut(&mut self) -> &mut AppPicker {
                &mut self.0
            }
        }
    };
}
picker!(AppDatePicker, Date);
picker!(AppDateRangePicker, Range);
picker!(AppTimePicker, Time);
picker!(AppDateTimePicker, DateTime);

impl AppPicker {
    pub fn new(kind: AppPickerKind, now: PrimitiveDateTime) -> Self {
        Self {
            kind,
            now,
            mounted: now,
            value: AppDateRange::default(),
            open: false,
            value_controlled: false,
            open_controlled: false,
            anchor: None,
            preview: None,
            calendar: AppCalendar::new(now.date()),
            following: AppCalendar::new(now.date()),
            default_month: None,
            min: None,
            max: None,
            reference_date: None,
            should_disable_date: None,
            should_disable_time: None,
            precision: AppDatePrecision::Day,
            week_starts_on: None,
            locale: DateLocale::for_tag("en"),
            labels: PickerMessages::for_tag("en"),
            format: None,
            show_seconds: false,
            hour12: None,
            hour_step: 1,
            minute_step: 1,
            second_step: 1,
            month_count: 2,
            presets: Vec::new(),
            close_on_select: matches!(kind, AppPickerKind::Date | AppPickerKind::Range),
            show_now_button: true,
            clearable: false,
            size: FeedbackSize::Md,
            color: AppPickerColor::Primary,
            rtl: false,
            text_scale: 1.,
            label: None,
            placeholder: None,
            end_placeholder: None,
            floating_label: true,
            semantic_label: None,
            description: None,
            error_message: None,
            show_start_icon: true,
            start_icon: None,
            required: false,
            disabled: false,
            read_only: false,
            full_width: false,
            focused: false,
            hovered: false,
            clock: ClockState::default(),
            horizontal: 0.,
            vertical: 0.,
            preset_scroll: 0.,
        }
    }
    pub fn kind(&self) -> AppPickerKind {
        self.kind
    }
    pub fn value(&self) -> Option<PrimitiveDateTime> {
        self.value.start
    }
    pub fn range(&self) -> AppDateRange {
        self.value
    }
    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn set_locale(&mut self, tag: &str) {
        self.locale = DateLocale::for_tag(tag);
        self.labels = PickerMessages::for_tag(tag);
    }
    pub fn set_now(&mut self, now: PrimitiveDateTime) {
        self.now = now;
    }
    pub fn set_controlled(&mut self, value: bool, open: bool) {
        self.value_controlled = value;
        self.open_controlled = open;
    }
    pub fn set_value(&mut self, value: Option<PrimitiveDateTime>) {
        self.set_range(AppDateRange::single(value));
    }
    pub fn set_range(&mut self, value: AppDateRange) {
        self.value = if self.kind == AppPickerKind::Range {
            value
        } else {
            AppDateRange::single(value.start)
        };
        self.refresh_calendar();
    }
    fn has_calendar(&self) -> bool {
        self.kind != AppPickerKind::Time
    }
    fn has_clock(&self) -> bool {
        matches!(self.kind, AppPickerKind::Time | AppPickerKind::DateTime)
    }
    fn two_months(&self) -> bool {
        self.kind == AppPickerKind::Range && self.month_count == 2
    }
    fn usable(&self) -> bool {
        !self.disabled && !self.read_only
    }
    fn is_12h(&self) -> bool {
        dates::resolve_hour12(self.hour12, self.locale)
    }
    fn format_value(&self, value: PrimitiveDateTime) -> String {
        if let Some(format) = self.format {
            return format(value);
        }
        let date = value.date();
        match self.kind {
            AppPickerKind::Time => self.locale.time(value, self.is_12h(), self.show_seconds),
            // Upstream uses the short time even when the popup has seconds.
            AppPickerKind::DateTime => self.locale.date_time(value, self.is_12h(), false),
            AppPickerKind::Date if self.precision == AppDatePrecision::Month => {
                self.locale.year_month(date)
            }
            AppPickerKind::Date if self.precision == AppDatePrecision::Year => {
                self.locale.year(date)
            }
            _ => self.locale.medium_date(date),
        }
    }
    pub fn display_value(&self) -> String {
        let first = self
            .value
            .start
            .map(|v| self.format_value(v))
            .unwrap_or_default();
        if self.kind != AppPickerKind::Range || self.value.is_empty() {
            return first;
        }
        let end = self
            .value
            .end
            .map(|v| self.format_value(v))
            .unwrap_or_default();
        format!("{first} – {end}")
    }
    pub fn iso_value(&self) -> String {
        let Some(v) = self.value.start else {
            return String::new();
        };
        let full = |d| to_iso_unit(d, AppDatePrecision::Day);
        let time = || {
            let mut s = format!("{:02}:{:02}", v.hour(), v.minute());
            if self.show_seconds {
                s.push_str(&format!(":{:02}", v.second()));
            }
            s
        };
        match self.kind {
            AppPickerKind::Date => to_iso_unit(v.date(), self.precision),
            AppPickerKind::Time => time(),
            AppPickerKind::DateTime => format!("{}T{}", full(v.date()), time()),
            AppPickerKind::Range => self
                .value
                .end
                .map(|d| format!("{}/{}", full(v.date()), full(d.date())))
                .unwrap_or_default(),
        }
    }
    fn opening_month(&self) -> Date {
        dates::opening_month(
            self.value.start.map(|d| d.date()),
            self.default_month,
            self.now.date(),
        )
    }
    pub fn set_open(&mut self, open: bool) {
        if open == self.open {
            return;
        }
        self.open = open;
        self.anchor = None;
        self.preview = None;
        if open {
            self.horizontal = 0.;
            self.vertical = 0.;
            self.preset_scroll = 0.;
            let month = self.opening_month();
            let precision = if self.kind == AppPickerKind::Date {
                self.precision
            } else {
                AppDatePrecision::Day
            };
            self.calendar = AppCalendar::new(self.now.date())
                .with_month(month)
                .with_precision(precision);
            self.following =
                AppCalendar::new(self.now.date()).with_month(add_months(month, 1).unwrap_or(month));
            self.refresh_calendar();
            self.reset_clock();
        }
    }
    pub fn request_open(&mut self, open: bool) -> AppPickerEvent {
        if open == self.open || (open && !self.usable()) {
            return AppPickerEvent::default();
        }
        if !self.open_controlled {
            self.set_open(open);
        }
        AppPickerEvent {
            open: Some(open),
            focus_trigger: !open,
            ..Default::default()
        }
    }
    pub fn refresh_calendar(&mut self) {
        let single = self.value.start;
        let range = if self.kind != AppPickerKind::Range {
            None
        } else if let Some(first) = self.anchor {
            Some((first, self.preview.unwrap_or(first)))
        } else {
            self.value
                .start
                .zip(self.value.end)
                .map(|(a, b)| (a.date(), b.date()))
        };
        let two = self.two_months();
        for (index, model) in [&mut self.calendar, &mut self.following]
            .into_iter()
            .enumerate()
        {
            model.today = self.now.date();
            model.set_controlled(true, true);
            model.min_date = self.min.map(|d| d.date());
            model.max_date = self.max.map(|d| d.date());
            model.should_disable_date = self.should_disable_date;
            model.locale = self.locale;
            model.labels = self.labels;
            model.week_starts_on = self.week_starts_on;
            model.text_scale = self.text_scale;
            model.size = self.size;
            model.color = self.color;
            model.rtl = self.rtl;
            model.previous = !two || index == 0;
            model.next = !two || index == 1;
            model.show_outside_days = !two;
            model.range = range;
            if model.value() != single {
                model.set_value(single);
            }
        }
    }
    fn show_month(&mut self, day: Date, reduced: bool) {
        self.calendar.set_month(day, reduced);
        if let Some(next) = add_months(first_of_month(day), 1) {
            self.following.set_month(next, reduced);
        }
    }
    fn commit(&mut self, value: AppDateRange, close: bool) -> AppPickerEvent {
        if !self.usable() {
            return AppPickerEvent::default();
        }
        if !self.value_controlled {
            self.set_range(value);
        }
        let mut event = if close {
            self.request_open(false)
        } else {
            AppPickerEvent::default()
        };
        event.changed = Some(value);
        event
    }
    pub fn clear(&mut self) -> AppPickerEvent {
        if !self.clearable || !self.usable() {
            return AppPickerEvent::default();
        }
        self.anchor = None;
        self.preview = None;
        self.commit(AppDateRange::default(), false)
    }
    pub fn hover_date(&mut self, date: Option<Date>) -> bool {
        let date = date.or(self.anchor);
        if self.anchor.is_none() || self.preview == date {
            return false;
        }
        self.preview = date;
        self.refresh_calendar();
        true
    }
    fn day_allowed(&self, date: Date) -> bool {
        let mode = if self.kind == AppPickerKind::Date {
            self.precision
        } else {
            AppDatePrecision::Day
        };
        let begin = |v| start_of_unit(v, mode);
        !self.min.is_some_and(|v| begin(date) < begin(v.date()))
            && !self.max.is_some_and(|v| begin(date) > begin(v.date()))
            && !(mode == AppDatePrecision::Day && self.should_disable_date.is_some_and(|f| f(date)))
    }
    pub fn select_date(&mut self, date: Date) -> AppPickerEvent {
        if !self.has_calendar() || !self.usable() || !self.day_allowed(date) {
            return AppPickerEvent::default();
        }
        if self.kind == AppPickerKind::Range {
            let (anchor, value) = dates::select_range_day(self.anchor, date);
            self.anchor = anchor;
            self.preview = anchor;
            self.refresh_calendar();
            let range = AppDateRange {
                start: value.start.map(Date::midnight),
                end: value.end.map(Date::midnight),
            };
            return self.commit(range, anchor.is_none() && self.close_on_select);
        }
        let mode = if self.kind == AppPickerKind::Date {
            self.precision
        } else {
            AppDatePrecision::Day
        };
        let next = dates::select_date_value(date, mode, self.value.start);
        self.show_month(next.date(), true);
        self.commit(AppDateRange::single(Some(next)), self.close_on_select)
    }
    pub fn select_preset(&mut self, index: usize) -> AppPickerEvent {
        if self.kind != AppPickerKind::Range || !self.usable() {
            return AppPickerEvent::default();
        }
        let Some(range) = self.presets.get(index).map(|x| x.range) else {
            return AppPickerEvent::default();
        };
        self.anchor = None;
        self.preview = None;
        if let Some(d) = range.start {
            self.show_month(d.date(), true);
        }
        self.commit(range, self.close_on_select)
    }
    fn calendar_event(
        &mut self,
        event: AppCalendarEvent,
        second: bool,
        reduced: bool,
    ) -> AppPickerEvent {
        let mut out = AppPickerEvent::default();
        if let Some(date) = event.selected {
            out = self.select_date(date.date());
        } else if let Some(month) = event.month {
            let first = if second {
                add_months(month, -1).unwrap_or(month)
            } else {
                month
            };
            self.show_month(first, reduced || event.view.is_some());
        }
        out.calendar = event;
        out
    }
    pub fn advance(&mut self, delta: Duration, reduced: bool) -> bool {
        if !self.open {
            return false;
        }
        let first = self.calendar.advance(delta, reduced);
        let second = self.two_months() && self.following.advance(delta, reduced);
        first || second
    }
}
