//! Material Plus UI 1.14.0 date locale names, patterns and formatting.
//!
//! Adapted from the Flutter package's `internal/date.dart` and
//! `internal/date_locales.dart`:
//! https://github.com/jooy2/material-plus-ui/tree/f902907a7ad84e6ec865da54fdeb30e5701bc1ea/packages/flutter/lib/src/internal/date.dart
//! https://github.com/jooy2/material-plus-ui/tree/f902907a7ad84e6ec865da54fdeb30e5701bc1ea/packages/flutter/lib/src/internal/date_locales.dart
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

mod data;

use ::time::{Date, PrimitiveDateTime, Weekday};

#[derive(Clone, Copy, Debug)]
struct DatePatterns {
    full_date: &'static str,
    medium_date: &'static str,
    year_month: &'static str,
    year: &'static str,
    time12: &'static str,
    time12_seconds: &'static str,
    time24: &'static str,
    time24_seconds: &'static str,
    short_time12: &'static str,
    short_time24: &'static str,
    date_time: &'static str,
}

/// Localized date and time names and patterns from Material Plus UI 1.14.0.
///
/// Weekday arrays use Sunday as index 0. Date formatting uses the Gregorian
/// calendar and Western digits, matching the upstream locale tables.
#[derive(Clone, Copy, Debug)]
pub struct DateLocale {
    pub months: [&'static str; 12],
    pub months_short: [&'static str; 12],
    pub weekdays: [&'static str; 7],
    pub weekdays_narrow: [&'static str; 7],
    pub first_day: Weekday,
    pub month_before_year: bool,
    pub hour12: bool,
    pub am: &'static str,
    pub pm: &'static str,
    weekdays_short: [&'static str; 7],
    format_months: Option<[&'static str; 12]>,
    format_months_short: Option<[&'static str; 12]>,
    patterns: DatePatterns,
}

impl DateLocale {
    /// Resolves a locale tag against the nineteen upstream tables.
    ///
    /// Matching is ASCII case-insensitive and accepts `-` or `_` separators.
    /// For Chinese, script is considered before region. `zh-Hant`, `zh-TW`,
    /// `zh-HK` and `zh-MO` use the traditional table, while `zh`, `zh-Hans`,
    /// `zh-CN`, `zh-MY` and `zh-SG` use the simplified table. Other supported
    /// language tags ignore script and region, as in Material Plus UI. Unknown
    /// languages fall back to English without modifying the input tag.
    #[must_use]
    pub fn for_tag(tag: &str) -> Self {
        let mut subtags = tag.split(['-', '_']).filter(|part| !part.is_empty());
        let Some(language) = subtags.next() else {
            return data::EN;
        };

        let mut script = None;
        let mut region = None;
        for part in subtags {
            if script.is_none() && part.chars().count() == 4 {
                script = Some(part);
            } else if region.is_none()
                && ((part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_alphabetic()))
                    || (part.len() == 3 && part.bytes().all(|byte| byte.is_ascii_digit())))
            {
                region = Some(part);
            }
        }

        if language.eq_ignore_ascii_case("zh") {
            if script.is_some_and(|value| value.eq_ignore_ascii_case("hant")) {
                return data::ZH_HANT;
            }
            if script.is_some_and(|value| value.eq_ignore_ascii_case("hans")) {
                return data::ZH_HANS;
            }
            if region.is_some_and(|value| {
                ["tw", "hk", "mo"]
                    .iter()
                    .any(|candidate| value.eq_ignore_ascii_case(candidate))
            }) {
                return data::ZH_HANT;
            }
            if region.is_some_and(|value| {
                ["cn", "my", "sg"]
                    .iter()
                    .any(|candidate| value.eq_ignore_ascii_case(candidate))
            }) {
                return data::ZH_HANS;
            }
            return data::ZH_HANS;
        }

        match language.to_ascii_lowercase().as_str() {
            "ar" => data::AR,
            "de" => data::DE,
            "en" => data::EN,
            "es" => data::ES,
            "fr" => data::FR,
            "hi" => data::HI,
            "id" => data::ID,
            "it" => data::IT,
            "ja" => data::JA,
            "ko" => data::KO,
            "nl" => data::NL,
            "pl" => data::PL,
            "pt" => data::PT,
            "ru" => data::RU,
            "th" => data::TH,
            "tr" => data::TR,
            "vi" => data::VI,
            _ => data::EN,
        }
    }

    /// Formats the full date, including the weekday.
    #[must_use]
    pub fn full_date(&self, date: Date) -> String {
        self.format_pattern(date, 0, 0, 0, self.patterns.full_date)
    }

    /// Formats the medium date used by day pickers.
    #[must_use]
    pub fn medium_date(&self, date: Date) -> String {
        self.format_pattern(date, 0, 0, 0, self.patterns.medium_date)
    }

    /// Formats the month and year used by month pickers.
    #[must_use]
    pub fn year_month(&self, date: Date) -> String {
        self.format_pattern(date, 0, 0, 0, self.patterns.year_month)
    }

    /// Formats the year used by year pickers.
    #[must_use]
    pub fn year(&self, date: Date) -> String {
        self.format_pattern(date, 0, 0, 0, self.patterns.year)
    }

    /// Formats the time with the requested clock and optional seconds.
    #[must_use]
    pub fn time(&self, value: PrimitiveDateTime, hour12: bool, seconds: bool) -> String {
        let date = value.date();
        let time = value.time();
        let pattern = match (hour12, seconds) {
            (true, true) => self.patterns.time12_seconds,
            (true, false) => self.patterns.time12,
            (false, true) => self.patterns.time24_seconds,
            (false, false) => self.patterns.time24,
        };
        self.format_pattern(date, time.hour(), time.minute(), time.second(), pattern)
    }

    /// Formats the medium date and time using the locale's join pattern.
    ///
    /// Without seconds this uses the upstream short-time pattern. With seconds
    /// it uses the locale's 12- or 24-hour pattern that includes seconds.
    #[must_use]
    pub fn date_time(
        &self,
        value: PrimitiveDateTime,
        hour12: bool,
        seconds: bool,
    ) -> String {
        let date = value.date();
        let time = value.time();
        let time_pattern = match (hour12, seconds) {
            (true, true) => self.patterns.time12_seconds,
            (true, false) => self.patterns.short_time12,
            (false, true) => self.patterns.time24_seconds,
            (false, false) => self.patterns.short_time24,
        };
        let date_text = self.format_pattern(date, 0, 0, 0, self.patterns.medium_date);
        let time_text = self.format_pattern(
            date,
            time.hour(),
            time.minute(),
            time.second(),
            time_pattern,
        );
        self.patterns
            .date_time
            .replacen("{date}", &date_text, 1)
            .replacen("{time}", &time_text, 1)
    }

    fn format_pattern(
        &self,
        date: Date,
        hour: u8,
        minute: u8,
        second: u8,
        pattern: &str,
    ) -> String {
        let chars: Vec<char> = pattern.chars().collect();
        let mut output = String::new();
        let mut index = 0;
        while index < chars.len() {
            let current = chars[index];
            if current == '\'' {
                if index + 1 < chars.len() && chars[index + 1] == '\'' {
                    output.push('\'');
                    index += 2;
                    continue;
                }
                index += 1;
                while index < chars.len() {
                    if chars[index] == '\'' {
                        if index + 1 < chars.len() && chars[index + 1] == '\'' {
                            output.push('\'');
                            index += 2;
                            continue;
                        }
                        index += 1;
                        break;
                    }
                    output.push(chars[index]);
                    index += 1;
                }
                continue;
            }
            if !current.is_ascii_alphabetic() {
                output.push(current);
                index += 1;
                continue;
            }

            let mut end = index + 1;
            while end < chars.len() && chars[end] == current {
                end += 1;
            }
            let run = end - index;
            index = end;

            let month = usize::from(u8::from(date.month()) - 1);
            let weekday = usize::from((date.weekday().number_days_from_monday() + 1) % 7);
            let hour12 = if hour % 12 == 0 { 12 } else { hour % 12 };
            match current {
                'y' => {
                    if run == 2 {
                        push_two_digits(&mut output, (date.year().rem_euclid(100)) as u8);
                    } else {
                        output.push_str(&date.year().to_string());
                    }
                }
                'M' => match run {
                    1 => push_decimal(&mut output, u8::from(date.month())),
                    2 => push_two_digits(&mut output, u8::from(date.month())),
                    3 => output.push_str(
                        self.format_months_short
                            .unwrap_or(self.months_short)[month],
                    ),
                    _ => output.push_str(self.format_months.unwrap_or(self.months)[month]),
                },
                'L' => match run {
                    1 => push_decimal(&mut output, u8::from(date.month())),
                    2 => push_two_digits(&mut output, u8::from(date.month())),
                    3 => output.push_str(self.months_short[month]),
                    _ => output.push_str(self.months[month]),
                },
                'd' => {
                    if run >= 2 {
                        push_two_digits(&mut output, date.day());
                    } else {
                        push_decimal(&mut output, date.day());
                    }
                }
                'E' => {
                    if run >= 4 {
                        output.push_str(self.weekdays[weekday]);
                    } else {
                        output.push_str(self.weekdays_short[weekday]);
                    }
                }
                'h' => {
                    if run >= 2 {
                        push_two_digits(&mut output, hour12);
                    } else {
                        push_decimal(&mut output, hour12);
                    }
                }
                'K' => {
                    let hour = hour % 12;
                    if run >= 2 {
                        push_two_digits(&mut output, hour);
                    } else {
                        push_decimal(&mut output, hour);
                    }
                }
                'H' => {
                    if run >= 2 {
                        push_two_digits(&mut output, hour);
                    } else {
                        push_decimal(&mut output, hour);
                    }
                }
                'k' => {
                    let hour = if hour == 0 { 24 } else { hour };
                    if run >= 2 {
                        push_two_digits(&mut output, hour);
                    } else {
                        push_decimal(&mut output, hour);
                    }
                }
                'm' => {
                    if run >= 2 {
                        push_two_digits(&mut output, minute);
                    } else {
                        push_decimal(&mut output, minute);
                    }
                }
                's' => {
                    if run >= 2 {
                        push_two_digits(&mut output, second);
                    } else {
                        push_decimal(&mut output, second);
                    }
                }
                'a' => output.push_str(if hour < 12 { self.am } else { self.pm }),
                _ => {
                    for _ in 0..run {
                        output.push(current);
                    }
                }
            }
        }
        output
    }
}

fn push_decimal(output: &mut String, value: u8) {
    if value >= 10 {
        output.push(char::from(b'0' + value / 10));
    }
    output.push(char::from(b'0' + value % 10));
}

fn push_two_digits(output: &mut String, value: u8) {
    output.push(char::from(b'0' + value / 10));
    output.push(char::from(b'0' + value % 10));
}
