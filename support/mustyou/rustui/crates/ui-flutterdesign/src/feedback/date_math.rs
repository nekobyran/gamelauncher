//! Pure Gregorian date arithmetic shared by calendar and date-picker feedback.
//!
//! Adapted from material_plus_ui 1.14.0 `lib/src/internal/date.dart`:
//! https://github.com/jooy2/material-plus-ui/tree/f902907a7ad84e6ec865da54fdeb30e5701bc1ea/packages/flutter/lib/src/internal/date.dart
//! MIT License
//!
//! Copyright (c) 2026 CDGet (https://cdget.com).
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! SOFTWARE

use std::iter::FusedIterator;

use ::time::{Date, Month, PrimitiveDateTime, Time, Weekday};

/// The calendar unit a picker edits and returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DatePrecision {
    Day,
    Month,
    Year,
}

/// The first day of the month containing `date`.
pub fn first_of_month(date: Date) -> Date {
    date.replace_day(1)
        .expect("the first day of an existing month is valid")
}

/// The first day of the day, month or year containing `date`.
pub fn start_of_unit(date: Date, precision: DatePrecision) -> Date {
    match precision {
        DatePrecision::Day => date,
        DatePrecision::Month => first_of_month(date),
        DatePrecision::Year => Date::from_calendar_date(date.year(), Month::January, 1)
            .expect("the first day of an existing year is valid"),
    }
}

/// Moves `date` by `amount` calendar months, clamping its day to the target
/// month's final day.
///
/// Returns `None` only when the normalized target year is outside the range
/// representable by [`Date`]. A zero offset reconstructs the same date.
pub fn add_months(date: Date, amount: i32) -> Option<Date> {
    let source_month = i64::from(u8::from(date.month()));
    let total_months = i64::from(date.year()) * 12 + source_month - 1 + i64::from(amount);
    let year = i32::try_from(total_months.div_euclid(12)).ok()?;
    let month = Month::try_from((total_months.rem_euclid(12) + 1) as u8).ok()?;
    let day = date.day().min(month.length(year));
    Date::from_calendar_date(year, month, day).ok()
}

/// The first cell of the six-week month grid containing `month`.
///
/// A week begins on `week_start`. The returned date can belong to the previous
/// month. Returns `None` only when that leading date precedes [`Date::MIN`].
pub fn grid_start(month: Date, week_start: Weekday) -> Option<Date> {
    let first = first_of_month(month);
    let lead = (first.weekday().number_days_from_monday() + 7
        - week_start.number_days_from_monday())
        % 7;
    let julian_day = first.to_julian_day().checked_sub(i32::from(lead))?;
    Date::from_julian_day(julian_day).ok()
}

/// An exact six-week, forty-two-day iterator for a month grid.
#[derive(Clone, Debug)]
pub struct GridDays {
    next_julian_day: i32,
    remaining: u8,
}

impl Iterator for GridDays {
    type Item = Date;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }

        let date = Date::from_julian_day(self.next_julian_day)
            .expect("calendar grid was checked through its final day");
        self.remaining -= 1;
        if self.remaining != 0 {
            self.next_julian_day += 1;
        }
        Some(date)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = usize::from(self.remaining);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for GridDays {}
impl FusedIterator for GridDays {}

/// Iterates exactly 42 consecutive dates starting at [`grid_start`].
///
/// The grid always contains leading and trailing neighbouring-month dates.
/// Returns `None` if any of the 42 dates cannot be represented by [`Date`].
pub fn grid_days(month: Date, week_start: Weekday) -> Option<GridDays> {
    let start_julian_day = grid_start(month, week_start)?.to_julian_day();
    let final_julian_day = start_julian_day.checked_add(41)?;
    Date::from_julian_day(final_julian_day).ok()?;
    Some(GridDays {
        next_julian_day: start_julian_day,
        remaining: 42,
    })
}

/// Whether two inclusive calendar-day ranges intersect.
///
/// Each endpoint pair is ordered first, so reversed inputs follow the same
/// rule as the upstream ordered range. Ranges touching at one day intersect.
pub fn date_ranges_overlap(
    a_start: Date,
    a_end: Date,
    b_start: Date,
    b_end: Date,
) -> bool {
    let (a_start, a_end) = (a_start.min(a_end), a_start.max(a_end));
    let (b_start, b_end) = (b_start.min(b_end), b_start.max(b_end));
    a_start <= b_end && b_start <= a_end
}

/// Formats `date` as `YYYY`, `YYYY-MM` or `YYYY-MM-DD` for `precision`.
///
/// Years use at least four digits, with an ISO sign for negative years.
pub fn to_iso_unit(date: Date, precision: DatePrecision) -> String {
    let year = if date.year() < 0 {
        format!("-{:04}", date.year().unsigned_abs())
    } else {
        format!("{:04}", date.year())
    };
    match precision {
        DatePrecision::Year => year,
        DatePrecision::Month => format!("{year}-{:02}", u8::from(date.month())),
        DatePrecision::Day => format!(
            "{year}-{:02}-{:02}",
            u8::from(date.month()),
            date.day()
        ),
    }
}

/// Combines the local calendar date with the full time value, including its
/// fractional-second fields, without applying a time zone.
pub fn merge_date_and_time(date: Date, time: Time) -> PrimitiveDateTime {
    PrimitiveDateTime::new(date, time)
}
