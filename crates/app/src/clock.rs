//! Local time and Spanish date text for the Home and Tasks screens. Pure
//! functions on day counts / millisecond stamps (so they are unit-tested);
//! only `Clock::now` asks the OS for the time zone.

use folio_store::queries::{civil_from_days, days_from_civil, iso_date};

pub const DAY_MS: i64 = 86_400_000;

use folio_i18n::{tr, tr_static};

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

/// "Now" in the user's local time zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    /// Unix milliseconds (UTC).
    pub now_ms: i64,
    /// Local offset from UTC, milliseconds.
    pub offset_ms: i64,
}

impl Clock {
    pub fn now() -> Self {
        let now_ms = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        Self { now_ms, offset_ms: local_offset_ms(now_ms) }
    }

    /// Days since 1970-01-01 of the local date.
    pub fn today(&self) -> i64 {
        (self.now_ms + self.offset_ms).div_euclid(DAY_MS)
    }

    /// Local hour of the day, 0..24.
    pub fn hour(&self) -> u32 {
        ((self.now_ms + self.offset_ms).rem_euclid(DAY_MS) / 3_600_000) as u32
    }

    /// `YYYY-MM-DD` of the local date.
    pub fn today_iso(&self) -> String {
        iso_date(self.today())
    }

    /// Unix ms bounds `[start, end)` of local day `day`.
    pub fn day_bounds(&self, day: i64) -> (i64, i64) {
        (day * DAY_MS - self.offset_ms, (day + 1) * DAY_MS - self.offset_ms)
    }
}

#[cfg(windows)]
fn local_offset_ms(now_ms: i64) -> i64 {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        weekday: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        millis: u16,
    }
    unsafe extern "system" {
        fn GetLocalTime(st: *mut SystemTime);
    }
    let mut st = SystemTime::default();
    // SAFETY: GetLocalTime only writes the SYSTEMTIME it is given.
    unsafe { GetLocalTime(&mut st) };
    let local = days_from_civil(st.year as i64, st.month as i64, st.day as i64) * DAY_MS
        + (st.hour as i64 * 3600 + st.minute as i64 * 60 + st.second as i64) * 1000
        + st.millis as i64;
    // Round to whole minutes: the two clock reads differ by a few milliseconds.
    ((local - now_ms) as f64 / 60_000.0).round() as i64 * 60_000
}

#[cfg(not(windows))]
fn local_offset_ms(now_ms: i64) -> i64 {
    unix_offset_ms(now_ms)
}

/// The local zone's UTC offset at the UTC instant `utc_ms` (daylight saving included), from the C library.
#[cfg(unix)]
pub fn unix_offset_ms(utc_ms: i64) -> i64 {
    let t = utc_ms.div_euclid(1000) as libc::time_t;
    // SAFETY: an all-zero `tm` is valid; localtime_r only writes the `tm` it is given.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return 0;
    }
    tm.tm_gmtoff as i64 * 1000
}

#[cfg(target_arch = "wasm32")]
/// The same, asked to the browser.
pub fn unix_offset_ms(utc_ms: i64) -> i64 {
    let d = js_sys::Date::new(&(utc_ms as f64).into());
    -(d.get_timezone_offset() * 60_000.0) as i64
}

/// That long ago, or now if there is no such moment: a page's clock starts with the page.
pub fn ago(d: web_time::Duration) -> web_time::Instant {
    let now = web_time::Instant::now();
    now.checked_sub(d).unwrap_or(now)
}

/// Greeting for a local hour: morning 5-11, afternoon 12-19, night otherwise.
pub fn greeting(hour: u32) -> &'static str {
    match hour {
        5..=11 => tr_static!("cal-clock-greeting-morning"),
        12..=19 => tr_static!("cal-clock-greeting-afternoon"),
        _ => tr_static!("cal-clock-greeting-night"),
    }
}

/// Weekday of a day count, Monday = 0.
pub fn weekday(day: i64) -> usize {
    (day + 3).rem_euclid(7) as usize
}

/// "Martes, 14 de enero".
pub fn long_date(day: i64) -> String {
    let (_, m, d) = civil_from_days(day);
    tr!("cal-clock-long-date", weekday = cap(weekday_names()[weekday(day)]), date = day_month(d as u32, m as u32))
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

/// «Hecha. La próxima, el 14 de enero»: a repeating task was completed and moved on to `day`.
pub fn next_date_text(day: i64) -> String {
    tr!("views-tasks-next-date", date = short_date(day, civil_from_days(Clock::now().today()).0))
}

/// "14 ene" (with the year when it is not `this_year`): short enough for a card title.
pub fn compact_date(day: i64, this_year: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    let month = month_names_short()[m as usize - 1];
    if y == this_year { tr!("cal-clock-compact", day = d, month = month) } else { tr!("cal-clock-compact-year", day = d, month = month, year = y) }
}

/// Days in a month (1-12).
pub fn days_in_month(year: i32, month: u32) -> u32 {
    let first = days_from_civil(year as i64, month as i64, 1);
    let (ny, nm) = if month == 12 { (year as i64 + 1, 1) } else { (year as i64, month as i64 + 1) };
    (days_from_civil(ny, nm, 1) - first) as u32
}

/// The month before/after (year, month).
pub fn step_month(year: i32, month: u32, delta: i32) -> (i32, u32) {
    let idx = year * 12 + month as i32 - 1 + delta;
    (idx.div_euclid(12), idx.rem_euclid(12) as u32 + 1)
}

/// "Ahora mismo", "Hace 5 min", "Hace 2 h", "Ayer", "Hace 3 días", then a date.
pub fn relative(clock: &Clock, then_ms: i64) -> String {
    let diff = clock.now_ms - then_ms;
    let mins = diff / 60_000;
    if diff < 60_000 {
        return tr!("cal-clock-just-now");
    }
    if mins < 60 {
        return tr!("cal-clock-ago-min", n = mins);
    }
    let day_diff = clock.today() - (then_ms + clock.offset_ms).div_euclid(DAY_MS);
    match day_diff {
        0 => tr!("cal-clock-ago-hours", n = mins / 60),
        1 => tr!("common-yesterday"),
        2..=6 => tr!("cal-clock-ago-days", n = day_diff),
        _ => short_date((then_ms + clock.offset_ms).div_euclid(DAY_MS), civil_from_days(clock.today()).0),
    }
}

/// Short label of a due date relative to today: "Hoy", "Mañana", "Ayer", "Hace 3 d", "12 mar".
pub fn due_label(due: &str, today: i64) -> String {
    let Some(day) = parse_iso(due) else { return due.to_string() };
    match day - today {
        0 => tr!("common-today"),
        1 => tr!("common-tomorrow"),
        -1 => tr!("common-yesterday"),
        d if (-6..0).contains(&d) => tr!("cal-clock-ago-d", n = -d),
        d if (2..=6).contains(&d) => tr!("cal-clock-in-d", n = d),
        _ => {
            compact_date(day, civil_from_days(today).0)
        }
    }
}

/// `YYYY-MM-DD` to a day count.
pub fn parse_iso(s: &str) -> Option<i64> {
    let n = |a: usize, l: usize| s.get(a..a + l)?.parse::<i64>().ok();
    Some(days_from_civil(n(0, 4)?, n(5, 2)?, n(8, 2)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(y: i64, m: i64, d: i64, h: i64, offset_h: i64) -> Clock {
        let offset_ms = offset_h * 3_600_000;
        Clock { now_ms: days_from_civil(y, m, d) * DAY_MS + h * 3_600_000 - offset_ms, offset_ms }
    }

    #[test]
    fn greeting_by_hour() {
        assert_eq!(greeting(4), "Buenas noches");
        assert_eq!(greeting(5), "Buenos días");
        assert_eq!(greeting(11), "Buenos días");
        assert_eq!(greeting(12), "Buenas tardes");
        assert_eq!(greeting(19), "Buenas tardes");
        assert_eq!(greeting(20), "Buenas noches");
        assert_eq!(greeting(0), "Buenas noches");
    }

    #[test]
    fn local_day_and_hour_follow_the_offset() {
        let c = clock(2026, 12, 10, 23, 2); // 23:00 local at UTC+2
        assert_eq!((c.hour(), c.today_iso().as_str()), (23, "2026-12-10"));
        let utc_day = (c.now_ms).div_euclid(DAY_MS);
        assert_eq!(utc_day, c.today()); // 21:00 UTC is still the 10th
        let c = clock(2026, 12, 10, 1, 2); // 01:00 local = 23:00 UTC the day before
        assert_eq!(c.today_iso(), "2026-12-10");
        assert_eq!(c.now_ms.div_euclid(DAY_MS), c.today() - 1);
        let (a, b) = c.day_bounds(c.today());
        assert!(a <= c.now_ms && c.now_ms < b && b - a == DAY_MS);
    }

    #[test]
    fn spanish_dates() {
        assert_eq!(long_date(days_from_civil(2025, 1, 14)), "Martes, 14 de enero");
        assert_eq!(long_date(days_from_civil(2026, 12, 10)), "Jueves, 10 de diciembre");
        assert_eq!(long_date(days_from_civil(2026, 12, 13)), "Domingo, 13 de diciembre");
        assert_eq!(short_date(days_from_civil(2026, 3, 5), 2026), "5 de marzo");
        assert_eq!(short_date(days_from_civil(2025, 3, 5), 2026), "5 de marzo de 2025");
    }

    #[test]
    fn month_maths() {
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2026, 12), 31);
        assert_eq!(step_month(2026, 12, 1), (2027, 1));
        assert_eq!(step_month(2026, 1, -1), (2025, 12));
        assert_eq!(step_month(2026, 6, 0), (2026, 6));
    }

    #[test]
    fn relative_times() {
        let c = clock(2026, 12, 10, 15, 0);
        let ago = |ms: i64| relative(&c, c.now_ms - ms);
        assert_eq!(ago(10_000), "Ahora mismo");
        assert_eq!(ago(5 * 60_000), "Hace 5 min");
        assert_eq!(ago(2 * 3_600_000), "Hace 2 h");
        assert_eq!(ago(20 * 3_600_000), "Ayer");
        assert_eq!(ago(3 * DAY_MS), "Hace 3 días");
        assert_eq!(ago(30 * DAY_MS), "10 de noviembre");
    }

    #[test]
    fn due_labels() {
        let today = days_from_civil(2026, 12, 10);
        assert_eq!(due_label("2026-12-10", today), "Hoy");
        assert_eq!(due_label("2026-12-11", today), "Mañana");
        assert_eq!(due_label("2026-12-09", today), "Ayer");
        assert_eq!(due_label("2026-12-05", today), "Hace 5 d");
        assert_eq!(due_label("2026-12-13", today), "En 3 d");
        assert_eq!(due_label("2026-12-24", today), "24 dic");
        assert_eq!(due_label("2027-01-02", today), "2 ene 2027");
    }
}
