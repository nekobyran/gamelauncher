//! Material Plus 1.14.0 MPCalendar and MPCalendarGrid (MIT).
//! Calendar decisions are independent of locale-specific text and geometry.
pub use super::{
    AppQuoteColor as AppPickerColor, AppQuoteVariant as AppCalendarVariant,
    date_locale::DateLocale, date_math::DatePrecision as AppDatePrecision,
};
use super::{
    FeedbackSize,
    date_math::{
        add_months, first_of_month, grid_days, merge_date_and_time, start_of_unit, to_iso_unit,
    },
    footer,
};
use crate::motion::{AppMotionController, AppMotionCurve, AppMotionSpec};
pub use ::time::{Date, Month, PrimitiveDateTime, Time, Weekday};
use std::time::Duration;
use ui_core::{
    AbsolutePosition, ColorRole, Command, CornerRadii, KeyInput, Layout, Role, TextFormat, View,
    Widget,
    model::{HitTargetStyle, VectorIcon},
};
use ui_render::{CpuRenderer, TextDirection, TextStyle};

mod layout;
use AppDatePrecision::{Day, Month as ByMonth, Year};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppCalendarEvent {
    pub selected: Option<PrimitiveDateTime>,
    pub month: Option<Date>,
    pub view: Option<AppDatePrecision>,
    pub focused: Option<Date>,
}

pub struct AppCalendar {
    pub today: Date,
    value: Option<PrimitiveDateTime>,
    month: Date,
    cursor: Date,
    precision: AppDatePrecision,
    panel: AppDatePrecision,
    controlled: bool,
    month_controlled: bool,
    pub min_date: Option<Date>,
    pub max_date: Option<Date>,
    pub should_disable_date: Option<fn(Date) -> bool>,
    pub locale: DateLocale,
    pub labels: super::picker_dates::PickerMessages,
    pub week_starts_on: Option<Weekday>,
    pub show_outside_days: bool,
    pub previous: bool,
    pub next: bool,
    pub rtl: bool,
    pub variant: AppCalendarVariant,
    pub size: FeedbackSize,
    pub color: AppPickerColor,
    pub text_scale: f32,
    page: AppMotionController,
    page_sign: f32,
    pub range: Option<(Date, Date)>,
}

impl AppCalendar {
    pub fn new(today: Date) -> Self {
        Self {
            today,
            month: first_of_month(today),
            cursor: today,
            precision: Day,
            panel: Day,
            value: None,
            controlled: false,
            month_controlled: false,
            min_date: None,
            max_date: None,
            should_disable_date: None,
            locale: DateLocale::for_tag("en"),
            labels: super::picker_dates::PickerMessages::for_tag("en"),
            week_starts_on: None,
            show_outside_days: true,
            previous: true,
            next: true,
            rtl: false,
            variant: AppCalendarVariant::Text,
            size: FeedbackSize::Md,
            color: AppPickerColor::Primary,
            text_scale: 1.,
            page: AppMotionController::new(
                AppMotionSpec::new(
                    Duration::from_millis(300),
                    AppMotionCurve::Cubic(0.05, 0.7, 0.1, 1.),
                ),
                1.,
                false,
            ),
            page_sign: 1.,
            range: None,
        }
    }
    pub fn set_locale(&mut self, tag: &str) {
        self.locale = DateLocale::for_tag(tag);
        self.labels = super::picker_dates::PickerMessages::for_tag(tag);
    }
    pub fn with_initial_value(mut self, initial: PrimitiveDateTime) -> Self {
        self.value = Some(initial);
        self.cursor = initial.date();
        self.month = first_of_month(self.cursor);
        self
    }
    pub fn with_month(mut self, month: Date) -> Self {
        self.month = first_of_month(month);
        self.reset_cursor();
        self
    }
    pub fn with_precision(mut self, precision: AppDatePrecision) -> Self {
        self.precision = precision;
        self.panel = precision;
        self
    }
    pub fn precision(&self) -> AppDatePrecision {
        self.precision
    }
    pub fn panel(&self) -> AppDatePrecision {
        self.panel
    }
    pub fn month(&self) -> Date {
        self.month
    }
    pub fn value(&self) -> Option<PrimitiveDateTime> {
        self.value
    }
    pub fn cursor(&self) -> Date {
        self.cursor
    }
    pub fn iso_value(&self) -> String {
        self.value
            .map(|v| to_iso_unit(v.date(), self.precision))
            .unwrap_or_default()
    }
    pub fn set_controlled(&mut self, value: bool, month: bool) {
        self.controlled = value;
        self.month_controlled = month;
    }
    pub fn set_value(&mut self, value: Option<PrimitiveDateTime>) {
        self.value = value;
        self.reset_cursor();
    }
    fn reset_cursor(&mut self) {
        self.cursor = self
            .value
            .map(|v| v.date())
            .into_iter()
            .chain([self.today])
            .find(|&d| first_of_month(d) == self.month)
            .unwrap_or(self.month);
    }
    pub fn set_month(&mut self, month: Date, reduced: bool) {
        let next = first_of_month(month);
        if self.month == next {
            return;
        }
        self.page_sign = if next > self.month { 1. } else { -1. };
        self.month = next;
        if first_of_month(self.cursor) != next {
            self.reset_cursor();
        }
        if self.panel == Day {
            self.page.set_reduce_motion(reduced);
            self.page.jump_to(0.);
            self.page.animate_to(1.);
        }
    }
    pub fn advance(&mut self, delta: Duration, reduced: bool) -> bool {
        self.page.set_reduce_motion(reduced);
        self.page.advance_reference_tween(delta);
        self.page.is_animating()
    }
    pub fn enabled(&self, date: Date) -> bool {
        let unit = start_of_unit(date, self.panel);
        if self
            .min_date
            .is_some_and(|min| unit < start_of_unit(min, self.panel))
            || self
                .max_date
                .is_some_and(|max| unit > start_of_unit(max, self.panel))
        {
            return false;
        }
        self.panel != Day || !self.should_disable_date.is_some_and(|f| f(date))
    }
    fn announce_month(&mut self, month: Date, reduced: bool) -> AppCalendarEvent {
        let target = first_of_month(month);
        if !self.month_controlled {
            self.set_month(target, reduced);
        }
        AppCalendarEvent {
            month: Some(target),
            ..Default::default()
        }
    }
    fn change_panel(&mut self, panel: AppDatePrecision) -> AppCalendarEvent {
        self.panel = match self.precision {
            Year => Year,
            ByMonth if panel == Day => ByMonth,
            _ => panel,
        };
        self.page.jump_to(1.);
        AppCalendarEvent {
            view: Some(self.panel),
            ..Default::default()
        }
    }
    pub fn select(&mut self, date: Date, reduced: bool) -> AppCalendarEvent {
        if !self.enabled(date) {
            return AppCalendarEvent::default();
        }
        if self.panel != self.precision {
            let (target, next) = if self.panel == Year {
                (
                    Date::from_calendar_date(date.year(), self.month.month(), 1).unwrap(),
                    ByMonth,
                )
            } else {
                (first_of_month(date), Day)
            };
            let mut event = self.announce_month(target, true);
            event.view = self.change_panel(next).view;
            return event;
        }
        let day = start_of_unit(date, self.precision);
        let value = merge_date_and_time(day, self.value.map_or(Time::MIDNIGHT, |v| v.time()));
        if !self.controlled {
            self.value = Some(value);
        }
        self.cursor = day;
        let mut event = self.announce_month(day, reduced);
        event.selected = Some(value);
        event
    }
    pub fn step(&mut self, direction: i32, reduced: bool) -> AppCalendarEvent {
        let count = match self.panel {
            Day => 1,
            ByMonth => 12,
            Year => 144,
        };
        let Some(date) = add_months(self.month, count * direction.signum()) else {
            return AppCalendarEvent::default();
        };
        self.announce_month(date, reduced)
    }
    pub fn command(&mut self, base: &str, command: &Command, reduced: bool) -> AppCalendarEvent {
        let Command::Click { key } = command else {
            return AppCalendarEvent::default();
        };
        let id = key
            .strip_prefix(base)
            .and_then(|s| s.strip_prefix('.'))
            .unwrap_or("");
        match id {
            "previous" if self.previous => self.step(-1, reduced),
            "next" if self.next => self.step(1, reduced),
            "month" => self.change_panel(if self.panel == ByMonth { Day } else { ByMonth }),
            "year" => self.change_panel(if self.panel == Year { Day } else { Year }),
            _ => id
                .strip_prefix("cell.")
                .and_then(|s| s.parse().ok())
                .and_then(|v| Date::from_julian_day(v).ok())
                .map_or_else(AppCalendarEvent::default, |value| {
                    self.select(value, reduced)
                }),
        }
    }
    fn focus_date(&mut self, next: Date, reduced: bool) -> AppCalendarEvent {
        self.cursor = next;
        let mut event = if first_of_month(next) != self.month {
            self.announce_month(next, reduced)
        } else {
            AppCalendarEvent::default()
        };
        event.focused = Some(next);
        event
    }
    pub fn page_key(&mut self, delta: i32, shift: bool, reduced: bool) -> AppCalendarEvent {
        if self.panel != Day {
            return self.step(delta, reduced);
        }
        let amount = delta.signum() * if shift { 12 } else { 1 };
        add_months(self.cursor, amount).map_or_else(AppCalendarEvent::default, |next| {
            self.focus_date(next, reduced)
        })
    }
    pub fn key(&mut self, key: KeyInput, reduced: bool) -> AppCalendarEvent {
        let origin = if self.panel == Day {
            self.cursor
        } else {
            self.month
        };
        let across = if self.rtl { -1 } else { 1 };
        let columns = match self.panel {
            Day => 7,
            ByMonth => 3,
            Year => 4,
        };
        let start = self.week_starts_on.unwrap_or(self.locale.first_day);
        let offset = (i32::from(origin.weekday().number_days_from_monday())
            - i32::from(start.number_days_from_monday()))
        .rem_euclid(7);
        let step = match key {
            KeyInput::Left => -across,
            KeyInput::Right => across,
            KeyInput::Up => -columns,
            KeyInput::Down => columns,
            KeyInput::Home if self.panel == Day => -offset,
            KeyInput::End if self.panel == Day => 6 - offset,
            KeyInput::Enter | KeyInput::Space => return self.select(origin, reduced),
            _ => return AppCalendarEvent::default(),
        };
        let date = match self.panel {
            Day => origin.checked_add(::time::Duration::days(i64::from(step))),
            ByMonth => add_months(origin, step),
            Year => add_months(origin, step * 12),
        };
        date.map_or_else(AppCalendarEvent::default, |next| {
            self.focus_date(next, reduced)
        })
    }
}
