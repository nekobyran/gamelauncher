//! Pure data rules for Material Plus UI 1.14.0 date and time pickers.
//!
//! Adapted from `material_plus_ui` 1.14.0:
//! - `lib/src/components/date_picker/mp_date_picker.dart`
//! - `lib/src/components/date_range_picker/mp_date_range_picker.dart`
//! - `lib/src/components/date_time_picker/mp_date_time_picker.dart`
//! - `lib/src/components/time_picker/mp_time_picker.dart`
//! - `lib/src/internal/date.dart`
//! - `lib/src/internal/calendar.dart`
//! - `lib/src/internal/messages.dart`
//! - `lib/src/internal/i18n.dart`
//! - `lib/src/locales/*.dart` and `lib/locales.dart`
//!
//! https://github.com/jooy2/material-plus-ui/tree/f902907a7ad84e6ec865da54fdeb30e5701bc1ea/packages/flutter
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

use ::time::{Date, PrimitiveDateTime, Time, Weekday};

use super::date_locale::DateLocale;
use super::date_math::{DatePrecision, first_of_month, merge_date_and_time, start_of_unit};

pub const DEFAULT_RANGE_MONTH_COUNT: u8 = 2;
pub const DEFAULT_INITIAL_OPEN: bool = false;
pub const DEFAULT_CLEARABLE: bool = false;
pub const DEFAULT_SHOW_TODAY_BUTTON: bool = true;
pub const DEFAULT_SHOW_NOW_BUTTON: bool = true;
pub const DEFAULT_SHOW_SECONDS: bool = false;
pub const DEFAULT_DATE_CLOSE_ON_SELECT: bool = true;
pub const DEFAULT_TIME_CLOSE_ON_SELECT: bool = false;

/// A column of the time picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PickerTimeUnit {
    Hour,
    Minute,
    Second,
    Meridiem,
}

/// The two selected ends. Either may be absent, including during a half-range.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PickerDateRange {
    pub start: Option<Date>,
    pub end: Option<Date>,
}

impl PickerDateRange {
    pub const EMPTY: Self = Self {
        start: None,
        end: None,
    };

    pub fn is_empty(&self) -> bool {
        self.start.is_none() && self.end.is_none()
    }
}

/// Row spacing for the three numeric clock columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PickerTimeSteps {
    pub hour: i32,
    pub minute: i32,
    pub second: i32,
}

impl Default for PickerTimeSteps {
    fn default() -> Self {
        Self {
            hour: 1,
            minute: 1,
            second: 1,
        }
    }
}

/// The twenty `picker` messages plus the picker shell's `required` fallback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PickerMessages {
    pub previous_month: &'static str,
    pub next_month: &'static str,
    pub previous_year: &'static str,
    pub next_year: &'static str,
    pub previous_years: &'static str,
    pub next_years: &'static str,
    pub choose_month: &'static str,
    pub choose_year: &'static str,
    pub today: &'static str,
    pub this_month: &'static str,
    pub this_year: &'static str,
    pub now: &'static str,
    pub clear: &'static str,
    pub done: &'static str,
    pub hour: &'static str,
    pub minute: &'static str,
    pub second: &'static str,
    pub meridiem: &'static str,
    pub start: &'static str,
    pub end: &'static str,
    pub required: &'static str,
}

impl PickerMessages {
    /// Resolves the nineteen Material Plus locales and falls back to English.
    ///
    /// This follows `mpResolveNamespace`: lowercase subtags, a script candidate,
    /// then a region candidate, then the language. Only Chinese declares
    /// script/region aliases upstream.
    pub fn for_tag(tag: &str) -> Self {
        *resolve_messages(tag)
    }
}

impl Default for PickerMessages {
    fn default() -> Self {
        EN
    }
}

const fn messages(values: [&'static str; 20]) -> PickerMessages {
    PickerMessages {
        previous_month: values[0],
        next_month: values[1],
        previous_year: values[2],
        next_year: values[3],
        previous_years: values[4],
        next_years: values[5],
        choose_month: values[6],
        choose_year: values[7],
        today: values[8],
        this_month: values[9],
        this_year: values[10],
        now: values[11],
        clear: values[12],
        done: values[13],
        hour: values[14],
        minute: values[15],
        second: values[16],
        meridiem: values[17],
        start: values[18],
        end: values[19],
        // Every shipped locale omits `required` from its `common` table, so
        // Material Plus's namespace merge keeps the English fallback.
        required: "Required",
    }
}

static EN: PickerMessages = messages([
    "Previous month",
    "Next month",
    "Previous year",
    "Next year",
    "Previous years",
    "Next years",
    "Choose a month",
    "Choose a year",
    "Today",
    "This month",
    "This year",
    "Now",
    "Clear",
    "Done",
    "Hour",
    "Minute",
    "Second",
    "AM/PM",
    "Start",
    "End",
]);

static AR: PickerMessages = messages([
    "الشهر السابق",
    "الشهر التالي",
    "السنة السابقة",
    "السنة التالية",
    "السنوات السابقة",
    "السنوات التالية",
    "اختيار شهر",
    "اختيار سنة",
    "اليوم",
    "هذا الشهر",
    "هذه السنة",
    "الآن",
    "مسح",
    "تم",
    "الساعة",
    "الدقيقة",
    "الثانية",
    "ص/م",
    "البداية",
    "النهاية",
]);

static DE: PickerMessages = messages([
    "Voriger Monat",
    "Nächster Monat",
    "Voriges Jahr",
    "Nächstes Jahr",
    "Vorige Jahre",
    "Nächste Jahre",
    "Monat auswählen",
    "Jahr auswählen",
    "Heute",
    "Dieser Monat",
    "Dieses Jahr",
    "Jetzt",
    "Löschen",
    "Fertig",
    "Stunde",
    "Minute",
    "Sekunde",
    "AM/PM",
    "Beginn",
    "Ende",
]);

static ES: PickerMessages = messages([
    "Mes anterior",
    "Mes siguiente",
    "Año anterior",
    "Año siguiente",
    "Años anteriores",
    "Años siguientes",
    "Elegir un mes",
    "Elegir un año",
    "Hoy",
    "Este mes",
    "Este año",
    "Ahora",
    "Borrar",
    "Listo",
    "Hora",
    "Minuto",
    "Segundo",
    "a. m./p. m.",
    "Inicio",
    "Fin",
]);

static FR: PickerMessages = messages([
    "Mois précédent",
    "Mois suivant",
    "Année précédente",
    "Année suivante",
    "Années précédentes",
    "Années suivantes",
    "Choisir un mois",
    "Choisir une année",
    "Aujourd'hui",
    "Ce mois-ci",
    "Cette année",
    "Maintenant",
    "Effacer",
    "Terminé",
    "Heure",
    "Minute",
    "Seconde",
    "AM/PM",
    "Début",
    "Fin",
]);

static HI: PickerMessages = messages([
    "पिछला महीना",
    "अगला महीना",
    "पिछला वर्ष",
    "अगला वर्ष",
    "पिछले वर्ष",
    "अगले वर्ष",
    "महीना चुनें",
    "वर्ष चुनें",
    "आज",
    "यह महीना",
    "यह वर्ष",
    "अभी",
    "हटाएँ",
    "हो गया",
    "घंटा",
    "मिनट",
    "सेकंड",
    "AM/PM",
    "प्रारंभ",
    "समाप्ति",
]);

static ID: PickerMessages = messages([
    "Bulan sebelumnya",
    "Bulan berikutnya",
    "Tahun sebelumnya",
    "Tahun berikutnya",
    "Tahun-tahun sebelumnya",
    "Tahun-tahun berikutnya",
    "Pilih bulan",
    "Pilih tahun",
    "Hari ini",
    "Bulan ini",
    "Tahun ini",
    "Sekarang",
    "Hapus",
    "Selesai",
    "Jam",
    "Menit",
    "Detik",
    "AM/PM",
    "Mulai",
    "Akhir",
]);

static IT: PickerMessages = messages([
    "Mese precedente",
    "Mese successivo",
    "Anno precedente",
    "Anno successivo",
    "Anni precedenti",
    "Anni successivi",
    "Scegli un mese",
    "Scegli un anno",
    "Oggi",
    "Questo mese",
    "Quest'anno",
    "Adesso",
    "Cancella",
    "Fatto",
    "Ora",
    "Minuto",
    "Secondo",
    "AM/PM",
    "Inizio",
    "Fine",
]);

static JA: PickerMessages = messages([
    "前の月",
    "次の月",
    "前の年",
    "次の年",
    "前の年の一覧",
    "次の年の一覧",
    "月を選択",
    "年を選択",
    "今日",
    "今月",
    "今年",
    "現在",
    "クリア",
    "完了",
    "時",
    "分",
    "秒",
    "午前/午後",
    "開始",
    "終了",
]);

static KO: PickerMessages = messages([
    "이전 달",
    "다음 달",
    "이전 해",
    "다음 해",
    "이전 연도 목록",
    "다음 연도 목록",
    "월 선택",
    "연도 선택",
    "오늘",
    "이번 달",
    "올해",
    "지금",
    "지우기",
    "완료",
    "시",
    "분",
    "초",
    "오전/오후",
    "시작",
    "종료",
]);

static NL: PickerMessages = messages([
    "Vorige maand",
    "Volgende maand",
    "Vorig jaar",
    "Volgend jaar",
    "Vorige jaren",
    "Volgende jaren",
    "Kies een maand",
    "Kies een jaar",
    "Vandaag",
    "Deze maand",
    "Dit jaar",
    "Nu",
    "Wissen",
    "Klaar",
    "Uur",
    "Minuut",
    "Seconde",
    "AM/PM",
    "Begin",
    "Einde",
]);

static PL: PickerMessages = messages([
    "Poprzedni miesiąc",
    "Następny miesiąc",
    "Poprzedni rok",
    "Następny rok",
    "Poprzednie lata",
    "Następne lata",
    "Wybierz miesiąc",
    "Wybierz rok",
    "Dzisiaj",
    "Bieżący miesiąc",
    "Bieżący rok",
    "Teraz",
    "Wyczyść",
    "Gotowe",
    "Godzina",
    "Minuta",
    "Sekunda",
    "AM/PM",
    "Początek",
    "Koniec",
]);

static PT: PickerMessages = messages([
    "Mês anterior",
    "Próximo mês",
    "Ano anterior",
    "Próximo ano",
    "Anos anteriores",
    "Próximos anos",
    "Escolher um mês",
    "Escolher um ano",
    "Hoje",
    "Este mês",
    "Este ano",
    "Agora",
    "Limpar",
    "Concluído",
    "Hora",
    "Minuto",
    "Segundo",
    "AM/PM",
    "Início",
    "Fim",
]);

static RU: PickerMessages = messages([
    "Предыдущий месяц",
    "Следующий месяц",
    "Предыдущий год",
    "Следующий год",
    "Предыдущие годы",
    "Следующие годы",
    "Выбрать месяц",
    "Выбрать год",
    "Сегодня",
    "Текущий месяц",
    "Текущий год",
    "Сейчас",
    "Очистить",
    "Готово",
    "Часы",
    "Минуты",
    "Секунды",
    "ДП/ПП",
    "Начало",
    "Конец",
]);

static TH: PickerMessages = messages([
    "เดือนก่อนหน้า",
    "เดือนถัดไป",
    "ปีก่อนหน้า",
    "ปีถัดไป",
    "ชุดปีก่อนหน้า",
    "ชุดปีถัดไป",
    "เลือกเดือน",
    "เลือกปี",
    "วันนี้",
    "เดือนนี้",
    "ปีนี้",
    "ตอนนี้",
    "ล้าง",
    "เสร็จสิ้น",
    "ชั่วโมง",
    "นาที",
    "วินาที",
    "AM/PM",
    "เริ่ม",
    "สิ้นสุด",
]);

static TR: PickerMessages = messages([
    "Önceki ay",
    "Sonraki ay",
    "Önceki yıl",
    "Sonraki yıl",
    "Önceki yıllar",
    "Sonraki yıllar",
    "Ay seçin",
    "Yıl seçin",
    "Bugün",
    "Bu ay",
    "Bu yıl",
    "Şimdi",
    "Temizle",
    "Tamam",
    "Saat",
    "Dakika",
    "Saniye",
    "ÖÖ/ÖS",
    "Başlangıç",
    "Bitiş",
]);

static VI: PickerMessages = messages([
    "Tháng trước",
    "Tháng sau",
    "Năm trước",
    "Năm sau",
    "Các năm trước",
    "Các năm sau",
    "Chọn tháng",
    "Chọn năm",
    "Hôm nay",
    "Tháng này",
    "Năm nay",
    "Bây giờ",
    "Xóa",
    "Xong",
    "Giờ",
    "Phút",
    "Giây",
    "SA/CH",
    "Bắt đầu",
    "Kết thúc",
]);

static ZH_HANS: PickerMessages = messages([
    "上个月",
    "下个月",
    "上一年",
    "下一年",
    "上一页年份",
    "下一页年份",
    "选择月份",
    "选择年份",
    "今天",
    "本月",
    "今年",
    "此刻",
    "清除",
    "完成",
    "小时",
    "分钟",
    "秒",
    "上午/下午",
    "开始",
    "结束",
]);

static ZH_HANT: PickerMessages = messages([
    "上個月",
    "下個月",
    "上一年",
    "下一年",
    "上一頁年份",
    "下一頁年份",
    "選擇月份",
    "選擇年份",
    "今天",
    "本月",
    "今年",
    "此刻",
    "清除",
    "完成",
    "小時",
    "分鐘",
    "秒",
    "上午/下午",
    "開始",
    "結束",
]);

fn resolve_messages(tag: &str) -> &'static PickerMessages {
    let mut parts = tag
        .trim()
        .split(['-', '_'])
        .filter(|part| !part.is_empty());
    let Some(language) = parts.next() else {
        return &EN;
    };

    let mut script = None;
    let mut region = None;
    for part in parts {
        if script.is_none()
            && part.len() == 4
            && part.bytes().all(|byte| byte.is_ascii_alphabetic())
        {
            script = Some(part);
        } else if region.is_none()
            && ((part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_alphabetic()))
                || (part.len() == 3 && part.bytes().all(|byte| byte.is_ascii_digit())))
        {
            region = Some(part);
        }
    }

    if language.eq_ignore_ascii_case("zh") {
        if script.is_some_and(|value| value.eq_ignore_ascii_case("hans")) {
            return &ZH_HANS;
        }
        if script.is_some_and(|value| value.eq_ignore_ascii_case("hant")) {
            return &ZH_HANT;
        }
        if region.is_some_and(|value| {
            ["tw", "hk", "mo"]
                .iter()
                .any(|candidate| value.eq_ignore_ascii_case(candidate))
        }) {
            return &ZH_HANT;
        }
        return &ZH_HANS;
    }

    if language.eq_ignore_ascii_case("ar") {
        &AR
    } else if language.eq_ignore_ascii_case("de") {
        &DE
    } else if language.eq_ignore_ascii_case("es") {
        &ES
    } else if language.eq_ignore_ascii_case("fr") {
        &FR
    } else if language.eq_ignore_ascii_case("hi") {
        &HI
    } else if language.eq_ignore_ascii_case("id") {
        &ID
    } else if language.eq_ignore_ascii_case("it") {
        &IT
    } else if language.eq_ignore_ascii_case("ja") {
        &JA
    } else if language.eq_ignore_ascii_case("ko") {
        &KO
    } else if language.eq_ignore_ascii_case("nl") {
        &NL
    } else if language.eq_ignore_ascii_case("pl") {
        &PL
    } else if language.eq_ignore_ascii_case("pt") {
        &PT
    } else if language.eq_ignore_ascii_case("ru") {
        &RU
    } else if language.eq_ignore_ascii_case("th") {
        &TH
    } else if language.eq_ignore_ascii_case("tr") {
        &TR
    } else if language.eq_ignore_ascii_case("vi") {
        &VI
    } else {
        &EN
    }
}

/// The month shown by a date or date-time picker with no selected value.
pub fn opening_month(value: Option<Date>, default_month: Option<Date>, today: Date) -> Date {
    first_of_month(value.or(default_month).unwrap_or(today))
}

/// The left-hand month shown by a date-range picker.
pub fn opening_range_month(
    range: Option<PickerDateRange>,
    default_month: Option<Date>,
    today: Date,
) -> Date {
    first_of_month(
        range
            .and_then(|range| range.start)
            .or(default_month)
            .unwrap_or(today),
    )
}

/// The clock's base value for a standalone time picker.
///
/// `mounted_now` is the reference captured when the popup opens. The selected
/// value wins, then an explicit reference, then that captured reference.
pub fn time_picker_base(
    value: Option<PrimitiveDateTime>,
    reference_date: Option<PrimitiveDateTime>,
    mounted_now: PrimitiveDateTime,
) -> PrimitiveDateTime {
    value
        .or(reference_date)
        .unwrap_or(mounted_now)
}

/// The clock's base value inside a date-time picker.
pub fn date_time_picker_base(
    value: Option<PrimitiveDateTime>,
    today: Date,
) -> PrimitiveDateTime {
    value.unwrap_or_else(|| PrimitiveDateTime::new(today, Time::MIDNIGHT))
}

/// The Now value offered by a standalone time picker.
pub fn time_picker_now(
    now: PrimitiveDateTime,
    reference_day: Date,
    show_seconds: bool,
) -> PrimitiveDateTime {
    let second = if show_seconds { now.second() } else { 0 };
    let time = Time::from_hms(now.hour(), now.minute(), second)
        .expect("clock fields come from a valid time");
    PrimitiveDateTime::new(reference_day, time)
}

/// The Now value offered by a date-time picker.
pub fn date_time_picker_now(now: PrimitiveDateTime, show_seconds: bool) -> PrimitiveDateTime {
    let second = if show_seconds { now.second() } else { 0 };
    let time = Time::from_hms(now.hour(), now.minute(), second)
        .expect("clock fields come from a valid time");
    PrimitiveDateTime::new(now.date(), time)
}

/// Applies a date-picker selection at `precision`, preserving the prior clock.
pub fn select_date_value(
    date: Date,
    precision: DatePrecision,
    previous: Option<PrimitiveDateTime>,
) -> PrimitiveDateTime {
    let unit = start_of_unit(date, precision);
    merge_date_and_time(
        unit,
        previous.map_or(Time::MIDNIGHT, |value| value.time()),
    )
}

/// Orders two optional range ends without inventing a missing endpoint.
pub fn ordered_range(a: Option<Date>, b: Option<Date>) -> Option<(Date, Date)> {
    Some(match (a?, b?) {
        (a, b) if a <= b => (a, b),
        (a, b) => (b, a),
    })
}

/// Applies one date-range press and returns the next anchor and range.
///
/// The first press creates a half-range. The second press closes an ordered
/// inclusive range and clears the anchor. Pressing after a completed range
/// starts a new half-range.
pub fn select_range_day(
    anchor: Option<Date>,
    date: Date,
) -> (Option<Date>, PickerDateRange) {
    match anchor {
        None => (
            Some(date),
            PickerDateRange {
                start: Some(date),
                end: None,
            },
        ),
        Some(anchor) => (
            None,
            PickerDateRange {
                start: Some(anchor.min(date)),
                end: Some(anchor.max(date)),
            },
        ),
    }
}

/// The footer hint for the next range press.
pub fn range_hint(
    anchor: Option<Date>,
    range: PickerDateRange,
    messages: &PickerMessages,
) -> Option<&'static str> {
    if anchor.is_some() {
        Some(messages.end)
    } else if range.start.is_none() {
        Some(messages.start)
    } else {
        None
    }
}

/// Resolves a week start with the upstream explicit > config > locale order.
pub fn resolve_week_start(
    explicit: Option<Weekday>,
    config: Option<Weekday>,
    locale: DateLocale,
) -> Weekday {
    explicit.or(config).unwrap_or(locale.first_day)
}

/// Resolves the clock shape with the upstream explicit > locale order.
pub fn resolve_hour12(explicit: Option<bool>, locale: DateLocale) -> bool {
    explicit.unwrap_or(locale.hour12)
}

/// Clamps a time-column step to one through the column's own span.
pub fn column_step(step: i32, span: u8) -> u8 {
    let span = i32::from(span.max(1));
    step.clamp(1, span) as u8
}

fn numeric_rows(step: i32, span: u8) -> Vec<u8> {
    let by = usize::from(column_step(step, span));
    (0..usize::from(span))
        .step_by(by)
        .map(|value| value as u8)
        .collect()
}

/// Clock columns in their upstream display order.
pub fn time_units(hour12: bool, show_seconds: bool) -> Vec<PickerTimeUnit> {
    let mut units = vec![PickerTimeUnit::Hour, PickerTimeUnit::Minute];
    if show_seconds {
        units.push(PickerTimeUnit::Second);
    }
    if hour12 {
        units.push(PickerTimeUnit::Meridiem);
    }
    units
}

/// Raw row values for one clock column, or `None` when that column is hidden.
///
/// Hour rows use the display order `12, 1, ... 11` on a 12-hour clock and
/// `00, 01, ... 23` on a 24-hour clock. Minute and second rows are zero-padded
/// two-digit values. Meridiem rows are `0` for AM and `1` for PM.
pub fn time_column(
    unit: PickerTimeUnit,
    hour12: bool,
    show_seconds: bool,
    steps: PickerTimeSteps,
) -> Option<Vec<u8>> {
    match unit {
        PickerTimeUnit::Hour => {
            let span = if hour12 { 12 } else { 24 };
            let mut rows = numeric_rows(steps.hour, span);
            if hour12 {
                for row in &mut rows {
                    if *row == 0 {
                        *row = 12;
                    }
                }
            }
            Some(rows)
        }
        PickerTimeUnit::Minute => Some(numeric_rows(steps.minute, 60)),
        PickerTimeUnit::Second if show_seconds => Some(numeric_rows(steps.second, 60)),
        PickerTimeUnit::Second => None,
        PickerTimeUnit::Meridiem if hour12 => Some(vec![0, 1]),
        PickerTimeUnit::Meridiem => None,
    }
}

/// The raw row value selected by `value` in the given column.
pub fn time_selected_raw(
    value: PrimitiveDateTime,
    unit: PickerTimeUnit,
    hour12: bool,
) -> u8 {
    match unit {
        PickerTimeUnit::Hour => {
            if hour12 {
                let hour = value.hour() % 12;
                if hour == 0 { 12 } else { hour }
            } else {
                value.hour()
            }
        }
        PickerTimeUnit::Minute => value.minute(),
        PickerTimeUnit::Second => value.second(),
        PickerTimeUnit::Meridiem => u8::from(value.hour() >= 12),
    }
}

/// Seconds since local midnight, ignoring fractional seconds.
pub fn seconds_of_day(value: PrimitiveDateTime) -> u32 {
    u32::from(value.hour()) * 3600
        + u32::from(value.minute()) * 60
        + u32::from(value.second())
}

/// The inclusive second span represented by one row of a clock column.
pub fn time_unit_span(
    unit: PickerTimeUnit,
    value: PrimitiveDateTime,
) -> (u32, u32) {
    let seconds = seconds_of_day(value);
    match unit {
        PickerTimeUnit::Hour => {
            let start = seconds / 3600 * 3600;
            (start, start + 3599)
        }
        PickerTimeUnit::Minute => {
            let start = seconds / 60 * 60;
            (start, start + 59)
        }
        PickerTimeUnit::Second => (seconds, seconds),
        PickerTimeUnit::Meridiem => {
            let start = if value.hour() < 12 { 0 } else { 12 * 3600 };
            (start, start + 12 * 3600 - 1)
        }
    }
}

/// Builds the instant produced by choosing a raw row in a clock column.
///
/// Returns `None` for a raw value outside that column's domain.
pub fn time_candidate(
    base: PrimitiveDateTime,
    unit: PickerTimeUnit,
    raw: u8,
    hour12: bool,
) -> Option<PrimitiveDateTime> {
    let (hour, minute, second) = match unit {
        PickerTimeUnit::Hour => {
            let hour = if hour12 {
                if !(1..=12).contains(&raw) {
                    return None;
                }
                raw % 12 + if base.hour() >= 12 { 12 } else { 0 }
            } else {
                if raw >= 24 {
                    return None;
                }
                raw
            };
            (hour, base.minute(), base.second())
        }
        PickerTimeUnit::Minute => {
            if raw >= 60 {
                return None;
            }
            (base.hour(), raw, base.second())
        }
        PickerTimeUnit::Second => {
            if raw >= 60 {
                return None;
            }
            (base.hour(), base.minute(), raw)
        }
        PickerTimeUnit::Meridiem => {
            if raw > 1 {
                return None;
            }
            (base.hour() % 12 + raw * 12, base.minute(), base.second())
        }
    };
    let time = Time::from_hms(hour, minute, second).ok()?;
    Some(PrimitiveDateTime::new(base.date(), time))
}

pub fn is_day_outside(
    date: Date,
    min_date: Option<Date>,
    max_date: Option<Date>,
) -> bool {
    min_date.is_some_and(|min| date < min) || max_date.is_some_and(|max| date > max)
}

pub fn is_month_outside(
    date: Date,
    min_date: Option<Date>,
    max_date: Option<Date>,
) -> bool {
    let first = first_of_month(date);
    let last = Date::from_calendar_date(
        date.year(),
        date.month(),
        date.month().length(date.year()),
    )
    .expect("the last day of an existing month is valid");
    min_date.is_some_and(|min| last < min) || max_date.is_some_and(|max| first > max)
}

pub fn is_year_outside(
    date: Date,
    min_date: Option<Date>,
    max_date: Option<Date>,
) -> bool {
    min_date.is_some_and(|min| date.year() < min.year())
        || max_date.is_some_and(|max| date.year() > max.year())
}

pub fn is_unit_outside(
    date: Date,
    precision: DatePrecision,
    min_date: Option<Date>,
    max_date: Option<Date>,
) -> bool {
    match precision {
        DatePrecision::Day => is_day_outside(date, min_date, max_date),
        DatePrecision::Month => is_month_outside(date, min_date, max_date),
        DatePrecision::Year => is_year_outside(date, min_date, max_date),
    }
}

/// Whether a day, month or year option is disabled.
///
/// The custom day predicate is consulted only at day precision, matching both
/// the calendar grid and the picker's Today/This month/This year button.
pub fn date_option_disabled(
    date: Date,
    precision: DatePrecision,
    min_date: Option<Date>,
    max_date: Option<Date>,
    should_disable_date: Option<&dyn Fn(Date) -> bool>,
) -> bool {
    is_unit_outside(date, precision, min_date, max_date)
        || (precision == DatePrecision::Day
            && should_disable_date.is_some_and(|predicate| predicate(date)))
}

fn seconds_of_time(value: Time) -> u32 {
    u32::from(value.hour()) * 3600 + u32::from(value.minute()) * 60 + u32::from(value.second())
}

/// Whether a row is blocked by a standalone time picker's time-of-day bounds
/// or its custom callback.
pub fn time_option_disabled(
    candidate: PrimitiveDateTime,
    unit: PickerTimeUnit,
    min_time: Option<Time>,
    max_time: Option<Time>,
    should_disable_time: Option<&dyn Fn(PrimitiveDateTime, PickerTimeUnit) -> bool>,
) -> bool {
    let (start, end) = time_unit_span(unit, candidate);
    if min_time.is_some_and(|min| end < seconds_of_time(min)) {
        return true;
    }
    if max_time.is_some_and(|max| start > seconds_of_time(max)) {
        return true;
    }
    should_disable_time.is_some_and(|predicate| predicate(candidate, unit))
}

/// The Now action is tested as an exact second row in the standalone picker.
pub fn time_picker_now_disabled(
    now_value: PrimitiveDateTime,
    min_time: Option<Time>,
    max_time: Option<Time>,
    should_disable_time: Option<&dyn Fn(PrimitiveDateTime, PickerTimeUnit) -> bool>,
) -> bool {
    time_option_disabled(
        now_value,
        PickerTimeUnit::Second,
        min_time,
        max_time,
        should_disable_time,
    )
}

/// Whether a day cell in a date-time picker is disabled.
///
/// Date-time picker bounds keep their clock for the clock columns, while the
/// day grid still compares only the local calendar dates.
pub fn date_time_day_disabled(
    date: Date,
    min_date: Option<PrimitiveDateTime>,
    max_date: Option<PrimitiveDateTime>,
    should_disable_date: Option<&dyn Fn(Date) -> bool>,
) -> bool {
    is_day_outside(
        date,
        min_date.map(PrimitiveDateTime::date),
        max_date.map(PrimitiveDateTime::date),
    ) || should_disable_date.is_some_and(|predicate| predicate(date))
}

fn datetime_at(date: Date, seconds: u32) -> PrimitiveDateTime {
    let hour = (seconds / 3600) as u8;
    let minute = ((seconds / 60) % 60) as u8;
    let second = (seconds % 60) as u8;
    PrimitiveDateTime::new(
        date,
        Time::from_hms(hour, minute, second).expect("a day span is a valid clock time"),
    )
}

/// Whether a clock row is blocked by full-precision date-time bounds or its
/// custom callback.
pub fn date_time_time_option_disabled(
    candidate: PrimitiveDateTime,
    unit: PickerTimeUnit,
    min_date: Option<PrimitiveDateTime>,
    max_date: Option<PrimitiveDateTime>,
    should_disable_time: Option<&dyn Fn(PrimitiveDateTime, PickerTimeUnit) -> bool>,
) -> bool {
    let (start, end) = time_unit_span(unit, candidate);
    if min_date.is_some_and(|min| datetime_at(candidate.date(), end) < min) {
        return true;
    }
    if max_date.is_some_and(|max| datetime_at(candidate.date(), start) > max) {
        return true;
    }
    should_disable_time.is_some_and(|predicate| predicate(candidate, unit))
}

/// Whether the date-time picker's Now action is disabled.
pub fn date_time_picker_now_disabled(
    now_value: PrimitiveDateTime,
    min_date: Option<PrimitiveDateTime>,
    max_date: Option<PrimitiveDateTime>,
    should_disable_date: Option<&dyn Fn(Date) -> bool>,
    should_disable_time: Option<&dyn Fn(PrimitiveDateTime, PickerTimeUnit) -> bool>,
) -> bool {
    date_time_day_disabled(now_value.date(), min_date, max_date, should_disable_date)
        || date_time_time_option_disabled(
            now_value,
            PickerTimeUnit::Second,
            min_date,
            max_date,
            should_disable_time,
        )
}
