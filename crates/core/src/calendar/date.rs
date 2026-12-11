//! Civil-date arithmetic on plain day counts (days since 1970-01-01), no time zones.

/// Days since 1970-01-01 of a civil date.
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Civil date (year, month 1-12, day 1-31) of a day count.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Weekday of a day count, Monday = 0.
pub fn weekday(day: i64) -> u32 {
    (day + 3).rem_euclid(7) as u32
}

/// Days in a month (month 1-12).
pub fn days_in_month(y: i64, m: u32) -> u32 {
    let first = days_from_civil(y, m as i64, 1);
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m as i64 + 1) };
    (days_from_civil(ny, nm, 1) - first) as u32
}

/// Whether the civil date exists (month 1-12, day within the month).
pub fn valid_civil(y: i64, m: i64, d: i64) -> bool {
    (1..=12).contains(&m) && d >= 1 && d <= i64::from(days_in_month(y, m as u32))
}

/// `YYYY-MM-DD`.
pub fn iso(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{y:04}-{m:02}-{d:02}")
}

/// `YYYY-MM-DD` (or longer, e.g. with a time) to a day count.
pub fn parse_iso(s: &str) -> Option<i64> {
    let s = s.trim();
    let n = |a: usize, l: usize| s.get(a..a + l).filter(|t| t.bytes().all(|c| c.is_ascii_digit())).and_then(|t| t.parse::<i64>().ok());
    if s.as_bytes().get(4) != Some(&b'-') || s.as_bytes().get(7) != Some(&b'-') {
        return None;
    }
    let (y, m, d) = (n(0, 4)?, n(5, 2)?, n(8, 2)?);
    valid_civil(y, m, d).then(|| days_from_civil(y, m, d))
}

/// The `n`-th (1-based) given weekday (Monday = 0) of a month, or the `-n`-th from the end when
/// `n` is negative. `None` if the month has no such day.
pub fn nth_weekday(y: i64, m: u32, wd: u32, n: i32) -> Option<i64> {
    let first = days_from_civil(y, m as i64, 1);
    let dim = i64::from(days_in_month(y, m));
    if n > 0 {
        let off = (i64::from(wd) - i64::from(weekday(first))).rem_euclid(7);
        let d = off + 7 * i64::from(n - 1);
        (d < dim).then_some(first + d)
    } else if n < 0 {
        let last = first + dim - 1;
        let off = (i64::from(weekday(last)) - i64::from(wd)).rem_euclid(7);
        let d = (dim - 1) - off - 7 * i64::from(-n - 1);
        (d >= 0).then_some(first + d)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_weekday() {
        let d = days_from_civil(2026, 12, 10);
        assert_eq!(civil_from_days(d), (2026, 12, 10));
        assert_eq!(weekday(d), 3); // Thursday
        assert_eq!(weekday(days_from_civil(2026, 12, 7)), 0);
        assert_eq!(iso(d), "2026-12-10");
        assert_eq!(parse_iso("2026-12-10T09:00"), Some(d));
        assert_eq!(parse_iso("2026-13-10"), None);
        assert_eq!(parse_iso("2026-02-30"), None);
        assert_eq!(parse_iso("garbage"), None);
    }

    #[test]
    fn leap_years() {
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2100, 2), 28);
        assert!(valid_civil(2024, 2, 29) && !valid_civil(2025, 2, 29));
    }

    #[test]
    fn nth_weekdays() {
        // March 2026: Sundays are 1, 8, 15, 22, 29
        assert_eq!(civil_from_days(nth_weekday(2026, 3, 6, 1).unwrap()), (2026, 3, 1));
        assert_eq!(civil_from_days(nth_weekday(2026, 3, 6, -1).unwrap()), (2026, 3, 29));
        assert_eq!(civil_from_days(nth_weekday(2026, 3, 6, -2).unwrap()), (2026, 3, 22));
        assert_eq!(nth_weekday(2026, 3, 6, 6), None);
        // October 2026 last Sunday = 25
        assert_eq!(civil_from_days(nth_weekday(2026, 10, 6, -1).unwrap()), (2026, 10, 25));
    }
}

/// The first day of the week that holds `day`, for a week that starts on weekday `first`
/// (Monday = 0 … Sunday = 6).
pub fn week_start_of(day: i64, first: u32) -> i64 {
    day - i64::from((weekday(day) + 7 - first % 7) % 7)
}

/// Which occurrence of its weekday `day` is within its month: 1..=4, or `-1` when it falls in the
/// last seven days of the month (so a fifth Thursday, or a fourth one that is also the last, is `-1`).
pub fn weekday_ordinal(day: i64) -> i32 {
    let (y, m, d) = civil_from_days(day);
    if d + 7 > days_in_month(y, m) { -1 } else { ((d - 1) / 7 + 1) as i32 }
}

/// Spanish weekday names, Monday = 0.
pub const WEEKDAYS_ES: [&str; 7] = ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"];

/// Spanish month names, January = index 0.
pub const MONTHS_ES: [&str; 12] =
    ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];
