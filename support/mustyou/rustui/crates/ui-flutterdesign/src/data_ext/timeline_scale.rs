//! UTC calendar time scale and tick labels for timeline charts.
//!
//! Rust adaptation of `timeScale` and `formatTimeTick` in Material Plus UI
//! 1.14.0 `lib/src/internal/chart.dart`:
//! https://github.com/jooy2/material-plus-ui/blob/f902907a7ad84e6ec865da54fdeb30e5701bc1ea/packages/flutter/lib/src/internal/chart.dart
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
//! SOFTWARE.

use ::time::{Date, Month, Time};

use crate::feedback::DateLocale;

const SECOND_MS: i64 = 1_000;
const MINUTE_MS: i64 = 60 * SECOND_MS;
const HOUR_MS: i64 = 60 * MINUTE_MS;
const DAY_MS: i64 = 24 * HOUR_MS;
const YEAR_MS: i64 = 365 * DAY_MS;
const UNIX_EPOCH_JULIAN_DAY: i32 = 2_440_588;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TimeUnit {
    Second,
    Minute,
    Hour,
    Day,
    Week,
    Month,
    Year,
}

#[derive(Clone, Copy)]
struct TimeStep {
    unit: TimeUnit,
    count: i64,
    nominal_ms: i64,
}

const TIME_STEPS: [TimeStep; 18] = [
    TimeStep {
        unit: TimeUnit::Second,
        count: 1,
        nominal_ms: SECOND_MS,
    },
    TimeStep {
        unit: TimeUnit::Second,
        count: 5,
        nominal_ms: 5 * SECOND_MS,
    },
    TimeStep {
        unit: TimeUnit::Second,
        count: 15,
        nominal_ms: 15 * SECOND_MS,
    },
    TimeStep {
        unit: TimeUnit::Second,
        count: 30,
        nominal_ms: 30 * SECOND_MS,
    },
    TimeStep {
        unit: TimeUnit::Minute,
        count: 1,
        nominal_ms: MINUTE_MS,
    },
    TimeStep {
        unit: TimeUnit::Minute,
        count: 5,
        nominal_ms: 5 * MINUTE_MS,
    },
    TimeStep {
        unit: TimeUnit::Minute,
        count: 15,
        nominal_ms: 15 * MINUTE_MS,
    },
    TimeStep {
        unit: TimeUnit::Minute,
        count: 30,
        nominal_ms: 30 * MINUTE_MS,
    },
    TimeStep {
        unit: TimeUnit::Hour,
        count: 1,
        nominal_ms: HOUR_MS,
    },
    TimeStep {
        unit: TimeUnit::Hour,
        count: 3,
        nominal_ms: 3 * HOUR_MS,
    },
    TimeStep {
        unit: TimeUnit::Hour,
        count: 6,
        nominal_ms: 6 * HOUR_MS,
    },
    TimeStep {
        unit: TimeUnit::Hour,
        count: 12,
        nominal_ms: 12 * HOUR_MS,
    },
    TimeStep {
        unit: TimeUnit::Day,
        count: 1,
        nominal_ms: DAY_MS,
    },
    TimeStep {
        unit: TimeUnit::Day,
        count: 2,
        nominal_ms: 2 * DAY_MS,
    },
    TimeStep {
        unit: TimeUnit::Week,
        count: 1,
        nominal_ms: 7 * DAY_MS,
    },
    TimeStep {
        unit: TimeUnit::Month,
        count: 1,
        nominal_ms: 30 * DAY_MS,
    },
    TimeStep {
        unit: TimeUnit::Month,
        count: 3,
        nominal_ms: 91 * DAY_MS,
    },
    TimeStep {
        unit: TimeUnit::Year,
        count: 1,
        nominal_ms: YEAR_MS,
    },
];

/// A UTC time scale with calendar-aligned ticks.
///
/// `min` and `max` are the generated scale ends, and `ticks` contains their
/// inclusive UTC epoch milliseconds. `min` overrides `extent.0`, `max`
/// overrides `extent.1`, and `tick_count` defaults to six; zero is treated as
/// one. When the lower end is not pinned, it is aligned outward to the chosen
/// calendar unit; when the upper end is not pinned, the range is extended by
/// at least one step until it covers the requested high end. Explicitly pinned
/// ends remain exact.
///
/// Values are rounded to integer milliseconds and interpreted in UTC without
/// host timezone or daylight-saving rules. The supported instant range is the
/// one exposed by the workspace's `time` crate:
/// `-377_705_116_800_000..=253_402_300_799_999` milliseconds
/// (`-9999-01-01T00:00:00.000Z` through `9999-12-31T23:59:59.999Z`) with the
/// current `time` feature set. Finite inputs outside that range are clamped to
/// it. Reversed ends are sorted, non-finite values are treated as missing for
/// their slot, and outward steps that would leave the range are clamped.
/// Calendar stepping keeps the upstream field handling. As upstream stops
/// after a push makes its list longer than 500, `ticks` can contain at most
/// 501 entries.
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineScale {
    pub min: f64,
    pub max: f64,
    pub ticks: Vec<f64>,
    unit: TimeUnit,
}

impl TimelineScale {
    /// Builds a time scale from an optional extent, endpoint overrides, and
    /// desired tick count.
    ///
    /// If neither `min` nor a finite `extent.0` is available, the lower end is
    /// the current UTC instant. If neither `max` nor a finite `extent.1` is
    /// available, the upper end defaults to one day after the resolved lower
    /// end. A zero-width range selects its step from a two-hour nominal span.
    #[must_use]
    pub fn new(
        extent: Option<(f64, f64)>,
        min: Option<f64>,
        max: Option<f64>,
        tick_count: Option<usize>,
    ) -> Self {
        let (domain_low, domain_high) = millis_bounds();
        let (low_raw, low_fixed) = match min.filter(|value| value.is_finite()) {
            Some(value) => (Some(value), true),
            None => (
                extent
                    .map(|pair| pair.0)
                    .filter(|value| value.is_finite()),
                false,
            ),
        };
        let (high_raw, high_fixed) = match max.filter(|value| value.is_finite()) {
            Some(value) => (Some(value), true),
            None => (
                extent
                    .map(|pair| pair.1)
                    .filter(|value| value.is_finite()),
                false,
            ),
        };

        let low = low_raw.map_or_else(
            || current_millis(domain_low, domain_high),
            |value| clamp_rounded_millis(value, domain_low, domain_high),
        );
        let high = high_raw.map_or_else(
            || low.saturating_add(DAY_MS).min(domain_high),
            |value| clamp_rounded_millis(value, domain_low, domain_high),
        );
        let (low, high, low_fixed, high_fixed) = if low <= high {
            (low, high, low_fixed, high_fixed)
        } else {
            (high, low, high_fixed, low_fixed)
        };

        let range = if high == low {
            2 * HOUR_MS
        } else {
            high - low
        };
        let ticks_wanted = tick_count.unwrap_or(6).max(1);
        let ideal = range as f64 / ticks_wanted as f64;
        let mut step = TIME_STEPS[0];
        for candidate in TIME_STEPS {
            let candidate_error = (candidate.nominal_ms as f64 / ideal).ln().abs();
            let current_error = (step.nominal_ms as f64 / ideal).ln().abs();
            if candidate_error < current_error {
                step = candidate;
            }
        }

        let count = if step.unit == TimeUnit::Year {
            let rough = (range as f64 / YEAR_MS as f64 / ticks_wanted as f64).max(1.0);
            nice_step(rough).round().max(1.0) as i64
        } else {
            step.count
        };

        let start = if low_fixed {
            low
        } else {
            align_time(low, step.unit, count).unwrap_or(domain_low)
        };
        let end = if high_fixed {
            high
        } else {
            extend_end(start, high, step.unit, count, domain_high)
        };

        let mut ticks = Vec::new();
        let mut tick = start;
        if tick <= end {
            loop {
                ticks.push(tick as f64);
                if ticks.len() > 500 {
                    break;
                }
                let Some(next) = add_time(tick, step.unit, count) else {
                    break;
                };
                if next > end {
                    break;
                }
                tick = next;
            }
        }

        Self {
            min: start as f64,
            max: end as f64,
            ticks,
            unit: step.unit,
        }
    }

    /// Writes a tick at the precision selected by this scale's calendar unit.
    ///
    /// Seconds use `MM:SS`; minutes and hours use `HH:MM`; days and weeks use
    /// the locale's short month plus day; months use the short month plus year;
    /// years use the signed year. Values outside the supported UTC range or
    /// non-finite values produce an empty string.
    #[must_use]
    pub fn label(&self, value: f64, names: &DateLocale) -> String {
        let Some(millis) = rounded_millis_in_range(value) else {
            return String::new();
        };
        let Some((date, time)) = split_millis(millis) else {
            return String::new();
        };
        let (year, month, day) = date.to_calendar_date();
        let month_index = usize::from(u8::from(month) - 1);

        match self.unit {
            TimeUnit::Second => format!("{:02}:{:02}", time.minute(), time.second()),
            TimeUnit::Minute | TimeUnit::Hour => {
                format!("{:02}:{:02}", time.hour(), time.minute())
            }
            TimeUnit::Day | TimeUnit::Week => {
                format!("{} {day}", names.months_short[month_index])
            }
            TimeUnit::Month => {
                format!("{} {year}", names.months_short[month_index])
            }
            TimeUnit::Year => year.to_string(),
        }
    }
}

fn millis_bounds() -> (i64, i64) {
    let epoch = i64::from(UNIX_EPOCH_JULIAN_DAY);
    let min_day = i64::from(Date::MIN.to_julian_day()) - epoch;
    let max_day = i64::from(Date::MAX.to_julian_day()) - epoch;
    (
        min_day * DAY_MS,
        max_day * DAY_MS + DAY_MS - 1,
    )
}

fn clamp_rounded_millis(value: f64, low: i64, high: i64) -> i64 {
    value.round().clamp(low as f64, high as f64) as i64
}

fn rounded_millis_in_range(value: f64) -> Option<i64> {
    if !value.is_finite() {
        return None;
    }
    let (low, high) = millis_bounds();
    let rounded = value.round();
    (rounded >= low as f64 && rounded <= high as f64).then_some(rounded as i64)
}

#[cfg(not(target_arch = "wasm32"))]
fn current_millis(domain_low: i64, domain_high: i64) -> i64 {
    let millis = ::time::OffsetDateTime::now_utc()
        .unix_timestamp_nanos()
        .div_euclid(1_000_000);
    millis.clamp(i128::from(domain_low), i128::from(domain_high)) as i64
}

#[cfg(target_arch = "wasm32")]
fn current_millis(domain_low: i64, domain_high: i64) -> i64 {
    let millis = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i128::try_from(elapsed.as_millis()).unwrap_or(i128::MAX)
        });
    millis.clamp(i128::from(domain_low), i128::from(domain_high)) as i64
}

fn epoch_millis(date: Date, time: Time) -> i64 {
    let days = i64::from(date.to_julian_day()) - i64::from(UNIX_EPOCH_JULIAN_DAY);
    days * DAY_MS
        + i64::from(time.hour()) * HOUR_MS
        + i64::from(time.minute()) * MINUTE_MS
        + i64::from(time.second()) * SECOND_MS
        + i64::from(time.millisecond())
}

fn split_millis(millis: i64) -> Option<(Date, Time)> {
    let days = millis.div_euclid(DAY_MS);
    let day_ms = millis.rem_euclid(DAY_MS);
    let julian_day = i64::from(UNIX_EPOCH_JULIAN_DAY).checked_add(days)?;
    let date = Date::from_julian_day(i32::try_from(julian_day).ok()?).ok()?;
    let hour = u8::try_from(day_ms / HOUR_MS).ok()?;
    let minute = u8::try_from(day_ms % HOUR_MS / MINUTE_MS).ok()?;
    let second = u8::try_from(day_ms % MINUTE_MS / SECOND_MS).ok()?;
    let millisecond = u16::try_from(day_ms % SECOND_MS).ok()?;
    let time = Time::from_hms_milli(hour, minute, second, millisecond).ok()?;
    Some((date, time))
}

fn shifted_date(date: Date, days: i64) -> Option<Date> {
    let julian_day = i64::from(date.to_julian_day()).checked_add(days)?;
    Date::from_julian_day(i32::try_from(julian_day).ok()?).ok()
}

fn floor_to(millis: i64, step_ms: i64) -> i64 {
    millis.div_euclid(step_ms) * step_ms
}

fn nice_step(rough: f64) -> f64 {
    let magnitude = 10_f64.powf(rough.log10().floor());
    let normalised = rough / magnitude;
    if normalised <= 1.0 {
        magnitude
    } else if normalised <= 2.0 {
        2.0 * magnitude
    } else if normalised <= 5.0 {
        5.0 * magnitude
    } else {
        10.0 * magnitude
    }
}

fn align_time(millis: i64, unit: TimeUnit, count: i64) -> Option<i64> {
    match unit {
        TimeUnit::Second => {
            let floored = floor_to(millis, SECOND_MS);
            if count <= 1 {
                return Some(floored);
            }
            let (date, time) = split_millis(floored)?;
            let second = i64::from(time.second()) / count * count;
            let time = Time::from_hms(
                time.hour(),
                time.minute(),
                u8::try_from(second).ok()?,
            )
            .ok()?;
            Some(epoch_millis(date, time))
        }
        TimeUnit::Minute => {
            let floored = floor_to(millis, MINUTE_MS);
            if count <= 1 {
                return Some(floored);
            }
            let (date, time) = split_millis(floored)?;
            let minute = i64::from(time.minute()) / count * count;
            let time = Time::from_hms(
                time.hour(),
                u8::try_from(minute).ok()?,
                0,
            )
            .ok()?;
            Some(epoch_millis(date, time))
        }
        TimeUnit::Hour => {
            let floored = floor_to(millis, HOUR_MS);
            if count <= 1 {
                return Some(floored);
            }
            let (date, time) = split_millis(floored)?;
            let hour = i64::from(time.hour()) / count * count;
            let time = Time::from_hms(u8::try_from(hour).ok()?, 0, 0).ok()?;
            Some(epoch_millis(date, time))
        }
        TimeUnit::Day => Some(floor_to(millis, DAY_MS)),
        TimeUnit::Week => {
            let floored = floor_to(millis, DAY_MS);
            let (date, _) = split_millis(floored)?;
            let monday = i64::from(date.to_julian_day())
                .checked_sub(i64::from(date.weekday().number_days_from_monday()))?;
            let monday = Date::from_julian_day(i32::try_from(monday).ok()?).ok()?;
            Some(epoch_millis(monday, Time::MIDNIGHT))
        }
        TimeUnit::Month => {
            let (date, _) = split_millis(millis)?;
            let (year, month, _) = date.to_calendar_date();
            let index = i64::from(u8::from(month)) - 1;
            let aligned = if count <= 1 {
                index
            } else {
                index / count * count
            };
            let month = Month::try_from(u8::try_from(aligned + 1).ok()?).ok()?;
            let first = Date::from_calendar_date(year, month, 1).ok()?;
            Some(epoch_millis(first, Time::MIDNIGHT))
        }
        TimeUnit::Year => {
            let (date, _) = split_millis(millis)?;
            let year = i64::from(date.year());
            let aligned = if count <= 1 {
                year
            } else {
                year.div_euclid(count) * count
            };
            let first =
                Date::from_calendar_date(i32::try_from(aligned).ok()?, Month::January, 1)
                    .ok()?;
            Some(epoch_millis(first, Time::MIDNIGHT))
        }
    }
}

fn add_time(millis: i64, unit: TimeUnit, count: i64) -> Option<i64> {
    match unit {
        TimeUnit::Second | TimeUnit::Minute => {
            let base = if unit == TimeUnit::Second {
                SECOND_MS
            } else {
                MINUTE_MS
            };
            let next = millis.checked_add(count.checked_mul(base)?)?;
            split_millis(next)?;
            Some(next)
        }
        TimeUnit::Hour => {
            let (date, time) = split_millis(millis)?;
            let total_hours = i64::from(time.hour()).checked_add(count)?;
            let date = shifted_date(date, total_hours.div_euclid(24))?;
            let hour = u8::try_from(total_hours.rem_euclid(24)).ok()?;
            let time = Time::from_hms(hour, time.minute(), time.second()).ok()?;
            Some(epoch_millis(date, time))
        }
        TimeUnit::Day => {
            let (date, time) = split_millis(millis)?;
            let date = shifted_date(date, count)?;
            let time = Time::from_hms(time.hour(), time.minute(), 0).ok()?;
            Some(epoch_millis(date, time))
        }
        TimeUnit::Week => {
            let (date, time) = split_millis(millis)?;
            let date = shifted_date(date, count.checked_mul(7)?)?;
            let time = Time::from_hms(time.hour(), time.minute(), 0).ok()?;
            Some(epoch_millis(date, time))
        }
        TimeUnit::Month => {
            let (date, time) = split_millis(millis)?;
            let (year, month, day) = date.to_calendar_date();
            let total_months = i64::from(year)
                .checked_mul(12)?
                .checked_add(i64::from(u8::from(month)) - 1)?
                .checked_add(count)?;
            let target_year = i32::try_from(total_months.div_euclid(12)).ok()?;
            let target_month =
                Month::try_from(u8::try_from(total_months.rem_euclid(12) + 1).ok()?).ok()?;
            let first = Date::from_calendar_date(target_year, target_month, 1).ok()?;
            let date = shifted_date(first, i64::from(day) - 1)?;
            let time = Time::from_hms(time.hour(), 0, 0).ok()?;
            Some(epoch_millis(date, time))
        }
        TimeUnit::Year => {
            let (date, time) = split_millis(millis)?;
            let (_, month, day) = date.to_calendar_date();
            let target_year = date.year().checked_add(i32::try_from(count).ok()?)?;
            let first = Date::from_calendar_date(target_year, month, 1).ok()?;
            let date = shifted_date(first, i64::from(day) - 1)?;
            let time = Time::from_hms(time.hour(), 0, 0).ok()?;
            Some(epoch_millis(date, time))
        }
    }
}

fn extend_end(
    start: i64,
    high: i64,
    unit: TimeUnit,
    count: i64,
    domain_high: i64,
) -> i64 {
    match unit {
        TimeUnit::Second | TimeUnit::Minute | TimeUnit::Hour | TimeUnit::Day | TimeUnit::Week => {
            let (cursor, step_ms) = match unit {
                TimeUnit::Second => (start, SECOND_MS),
                TimeUnit::Minute => (start, MINUTE_MS),
                TimeUnit::Hour | TimeUnit::Day | TimeUnit::Week => {
                    let Some(first) = add_time(start, unit, count) else {
                        return domain_high;
                    };
                    if first >= high {
                        return first;
                    }
                    let base = match unit {
                        TimeUnit::Hour => HOUR_MS,
                        TimeUnit::Day => DAY_MS,
                        TimeUnit::Week => 7 * DAY_MS,
                        _ => unreachable!(),
                    };
                    (first, base)
                }
                _ => unreachable!(),
            };
            let Some(step_ms) = step_ms.checked_mul(count) else {
                return domain_high;
            };
            let step = i128::from(step_ms);
            let distance = i128::from(high) - i128::from(cursor);
            let steps = if distance > 0 {
                ((distance + step - 1) / step).max(1)
            } else {
                1
            };
            let target = i128::from(cursor) + steps * step;
            if target > i128::from(domain_high) {
                domain_high
            } else {
                target as i64
            }
        }
        TimeUnit::Month | TimeUnit::Year => {
            let mut end = start;
            loop {
                let Some(next) = add_time(end, unit, count) else {
                    return domain_high;
                };
                end = next;
                if end >= high {
                    return end;
                }
            }
        }
    }
}
