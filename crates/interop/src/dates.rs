//! Days in words.

use folio_core::calendar::date::weekday;
use folio_i18n::{tr, tr_static};
use folio_store::queries::civil_from_days;

pub const DAY_MS: i64 = 86_400_000;

/// Month names (lowercase in Spanish, capitalised in English), January first.
pub fn month_names() -> [&'static str; 12] {
    [tr_static!("common-month-1"), tr_static!("common-month-2"), tr_static!("common-month-3"), tr_static!("common-month-4"), tr_static!("common-month-5"), tr_static!("common-month-6"), tr_static!("common-month-7"), tr_static!("common-month-8"), tr_static!("common-month-9"), tr_static!("common-month-10"), tr_static!("common-month-11"), tr_static!("common-month-12")]
}

/// Short month names, January first.
pub fn month_names_short() -> [&'static str; 12] {
    [tr_static!("cal-clock-month-short-1"), tr_static!("cal-clock-month-short-2"), tr_static!("cal-clock-month-short-3"), tr_static!("cal-clock-month-short-4"), tr_static!("cal-clock-month-short-5"), tr_static!("cal-clock-month-short-6"), tr_static!("cal-clock-month-short-7"), tr_static!("cal-clock-month-short-8"), tr_static!("cal-clock-month-short-9"), tr_static!("cal-clock-month-short-10"), tr_static!("cal-clock-month-short-11"), tr_static!("cal-clock-month-short-12")]
}

/// Weekday names as written in the interface language, Monday first.
pub fn weekday_names() -> [&'static str; 7] {
    [tr_static!("common-weekday-1"), tr_static!("common-weekday-2"), tr_static!("common-weekday-3"), tr_static!("common-weekday-4"), tr_static!("common-weekday-5"), tr_static!("common-weekday-6"), tr_static!("common-weekday-7")]
}

/// Short weekday names, Monday first.
pub fn weekday_names_short() -> [&'static str; 7] {
    [tr_static!("common-weekday-short-1"), tr_static!("common-weekday-short-2"), tr_static!("common-weekday-short-3"), tr_static!("common-weekday-short-4"), tr_static!("common-weekday-short-5"), tr_static!("common-weekday-short-6"), tr_static!("common-weekday-short-7")]
}

/// A name with its first letter in capitals.
pub fn cap(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// «14 de enero» / «January 14»: a day and month without the year.
pub fn day_month(day: u32, month: u32) -> String {
    tr!("common-date-day-month", day = day, month = month_names()[month as usize - 1])
}

/// "14 de enero" (with the year when it is not `this_year`).
pub fn short_date(day: i64, this_year: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    if y == this_year {
        day_month(d as u32, m as u32)
    } else {
        tr!("common-date-day-month-year", day = d, month = month_names()[m as usize - 1], year = y)
    }
}

/// "jue 10 dic".
pub fn day_short(day: i64) -> String {
    let (_, m, d) = civil_from_days(day);
    tr!("cal-clock-day-short", weekday = weekday_names_short()[weekday(day) as usize], day = d, month = month_names_short()[m as usize - 1])
}
