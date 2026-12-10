//! Recurrence rules (RFC 5545 `RRULE`), the common subset.
//!
//! Supported: `FREQ` = DAILY, WEEKLY, MONTHLY, YEARLY; `INTERVAL`; `COUNT`; `UNTIL`; `BYDAY`
//! (with an ordinal in MONTHLY/YEARLY: `2TU`, `-1FR`); `BYMONTHDAY` (negative counts from the
//! end); `BYMONTH`. Weeks start on Monday whatever `WKST` says.
//!
//! Not supported (the rule is reported as such and the item shows only its first occurrence):
//! `BYSETPOS`, `BYWEEKNO`, `BYYEARDAY`, `BYHOUR`/`BYMINUTE`, `FREQ=HOURLY` and finer, `RDATE`.
//! Occurrences are computed on wall-clock days; the time of day is the start's.

use super::date::{civil_from_days, days_from_civil, days_in_month, nth_weekday, weekday};
use super::model::Wall;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

/// A parsed rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub freq: Freq,
    pub interval: u32,
    pub count: Option<u32>,
    /// Last day (inclusive) an occurrence may start on.
    pub until: Option<i64>,
    /// (ordinal, weekday Monday = 0); ordinal 0 = every such weekday.
    pub by_day: Vec<(i32, u32)>,
    pub by_month_day: Vec<i32>,
    pub by_month: Vec<u32>,
}

/// Why a rule could not be expanded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuleError {
    Malformed,
    Unsupported(String),
}

fn parse_weekday(s: &str) -> Option<u32> {
    Some(match s {
        "MO" => 0,
        "TU" => 1,
        "WE" => 2,
        "TH" => 3,
        "FR" => 4,
        "SA" => 5,
        "SU" => 6,
        _ => return None,
    })
}

fn parse_until(v: &str) -> Option<i64> {
    let d = v.get(..8)?;
    let n = |a: usize, l: usize| d.get(a..a + l)?.parse::<i64>().ok();
    let (y, m, day) = (n(0, 4)?, n(4, 2)?, n(6, 2)?);
    super::date::valid_civil(y, m, day).then(|| days_from_civil(y, m, day))
}

/// Parse `FREQ=...;...` (an optional leading `RRULE:` is accepted).
pub fn parse_rrule(s: &str) -> Result<Rule, RuleError> {
    let s = s.trim();
    let s = s.strip_prefix("RRULE:").or_else(|| s.strip_prefix("rrule:")).unwrap_or(s);
    let mut freq = None;
    let mut r = Rule { freq: Freq::Daily, interval: 1, count: None, until: None, by_day: vec![], by_month_day: vec![], by_month: vec![] };
    for part in s.split(';').filter(|p| !p.trim().is_empty()) {
        let (k, v) = part.split_once('=').ok_or(RuleError::Malformed)?;
        let v = v.trim();
        match k.trim().to_ascii_uppercase().as_str() {
            "FREQ" => {
                freq = Some(match v.to_ascii_uppercase().as_str() {
                    "DAILY" => Freq::Daily,
                    "WEEKLY" => Freq::Weekly,
                    "MONTHLY" => Freq::Monthly,
                    "YEARLY" => Freq::Yearly,
                    other => return Err(RuleError::Unsupported(format!("FREQ={other}"))),
                })
            }
            "INTERVAL" => r.interval = v.parse::<u32>().ok().filter(|n| *n >= 1).ok_or(RuleError::Malformed)?,
            "COUNT" => r.count = Some(v.parse::<u32>().map_err(|_| RuleError::Malformed)?),
            "UNTIL" => r.until = Some(parse_until(v).ok_or(RuleError::Malformed)?),
            "BYDAY" => {
                for d in v.split(',').map(str::trim).filter(|d| !d.is_empty()) {
                    let up = d.to_ascii_uppercase();
                    let (num, wd) = up.split_at(up.len().saturating_sub(2));
                    let wd = parse_weekday(wd).ok_or(RuleError::Malformed)?;
                    let n = if num.is_empty() { 0 } else { num.parse::<i32>().map_err(|_| RuleError::Malformed)? };
                    r.by_day.push((n, wd));
                }
            }
            "BYMONTHDAY" => {
                for d in v.split(',') {
                    let n: i32 = d.trim().parse().map_err(|_| RuleError::Malformed)?;
                    if n == 0 || n.abs() > 31 {
                        return Err(RuleError::Malformed);
                    }
                    r.by_month_day.push(n);
                }
            }
            "BYMONTH" => {
                for d in v.split(',') {
                    let n: u32 = d.trim().parse().map_err(|_| RuleError::Malformed)?;
                    if !(1..=12).contains(&n) {
                        return Err(RuleError::Malformed);
                    }
                    r.by_month.push(n);
                }
            }
            "WKST" | "X-RRULE-IGNORED" => {}
            other @ ("BYSETPOS" | "BYWEEKNO" | "BYYEARDAY" | "BYHOUR" | "BYMINUTE" | "BYSECOND") => {
                return Err(RuleError::Unsupported(other.to_string()));
            }
            _ => {} // unknown extension parts are ignored
        }
    }
    r.freq = freq.ok_or(RuleError::Malformed)?;
    Ok(r)
}

/// The start days of the occurrences in `[from_day, to_day)` of a series that starts at `start`,
/// minus `exdays`. The first occurrence is always the start itself. At most `CAP` are returned.
pub fn occurrences(rule: &Rule, start: Wall, from_day: i64, to_day: i64, exdays: &[i64]) -> Vec<Wall> {
    const CAP: usize = 2000;
    const MAX_PERIODS: i64 = 40_000;
    let mut out = Vec::new();
    let mut n_total: u32 = 0;
    let (sy, sm, sd) = civil_from_days(start.day);
    let step = i64::from(rule.interval);
    // Daily series without COUNT can jump straight to the window.
    let mut k: i64 = 0;
    if rule.freq == Freq::Daily && rule.count.is_none() && from_day > start.day {
        k = ((from_day - start.day) / step - 1).max(0);
    }
    let mut periods = 0;
    loop {
        periods += 1;
        if periods > MAX_PERIODS || out.len() >= CAP {
            break;
        }
        let mut days: Vec<i64> = match rule.freq {
            Freq::Daily => {
                let d = start.day + k * step;
                let ok = day_matches(rule, d);
                if ok { vec![d] } else { vec![] }
            }
            Freq::Weekly => {
                let week0 = start.day - i64::from(weekday(start.day)) + 7 * step * k;
                let mut ws: Vec<u32> = rule.by_day.iter().map(|(_, w)| *w).collect();
                if ws.is_empty() {
                    ws.push(weekday(start.day));
                }
                ws.sort_unstable();
                ws.dedup();
                ws.into_iter().map(|w| week0 + i64::from(w)).filter(|d| month_ok(rule, *d)).collect()
            }
            Freq::Monthly => {
                let idx = sy * 12 + i64::from(sm) - 1 + step * k;
                let (y, m) = (idx.div_euclid(12), (idx.rem_euclid(12) + 1) as u32);
                if !rule.by_month.is_empty() && !rule.by_month.contains(&m) { vec![] } else { month_days(rule, y, m, sd) }
            }
            Freq::Yearly => {
                let y = sy + step * k;
                let months: Vec<u32> = if rule.by_month.is_empty() { vec![sm] } else { rule.by_month.clone() };
                let mut v = Vec::new();
                for m in months {
                    // Without BYDAY/BYMONTHDAY a yearly rule repeats the start's day of month.
                    v.extend(month_days(rule, y, m, sd));
                }
                v.sort_unstable();
                v
            }
        };
        days.retain(|d| *d >= start.day);
        // The start itself is always the first occurrence.
        if k == 0 && !days.contains(&start.day) {
            days.insert(0, start.day);
        }
        let mut past_end = false;
        for d in days {
            if rule.until.is_some_and(|u| d > u) {
                past_end = true;
                break;
            }
            n_total += 1;
            if rule.count.is_some_and(|c| n_total > c) {
                past_end = true;
                break;
            }
            if d >= to_day {
                past_end = true;
                break;
            }
            if d >= from_day && !exdays.contains(&d) {
                out.push(Wall { day: d, min: start.min });
            }
        }
        if past_end {
            break;
        }
        // Next period (stop early once a whole period lies beyond the window).
        k += 1;
        let period_start = match rule.freq {
            Freq::Daily => start.day + k * step,
            Freq::Weekly => start.day + 7 * step * k,
            Freq::Monthly => start.day + 28 * step * k,
            Freq::Yearly => start.day + 365 * step * k,
        };
        if period_start > to_day + 31 {
            break;
        }
    }
    out
}

fn month_ok(rule: &Rule, day: i64) -> bool {
    rule.by_month.is_empty() || rule.by_month.contains(&civil_from_days(day).1)
}

fn day_matches(rule: &Rule, day: i64) -> bool {
    let (_, _, d) = civil_from_days(day);
    let dim = days_in_month(civil_from_days(day).0, civil_from_days(day).1) as i32;
    month_ok(rule, day)
        && (rule.by_day.is_empty() || rule.by_day.iter().any(|(_, w)| *w == weekday(day)))
        && (rule.by_month_day.is_empty() || rule.by_month_day.iter().any(|n| if *n > 0 { *n == d as i32 } else { dim + *n + 1 == d as i32 }))
}

/// Days of one month a monthly/yearly rule selects, sorted.
fn month_days(rule: &Rule, y: i64, m: u32, start_dom: u32) -> Vec<i64> {
    let dim = days_in_month(y, m);
    let first = days_from_civil(y, m as i64, 1);
    let mut v: Vec<i64> = Vec::new();
    if !rule.by_day.is_empty() {
        for (n, wd) in &rule.by_day {
            if *n == 0 {
                for d in 0..dim as i64 {
                    if weekday(first + d) == *wd {
                        v.push(first + d);
                    }
                }
            } else if let Some(d) = nth_weekday(y, m, *wd, *n) {
                v.push(d);
            }
        }
        if !rule.by_month_day.is_empty() {
            v.retain(|d| rule.by_month_day.iter().any(|n| if *n > 0 { *n as i64 == d - first + 1 } else { i64::from(dim as i32 + *n + 1) == d - first + 1 }));
        }
    } else if !rule.by_month_day.is_empty() {
        for n in &rule.by_month_day {
            let d = if *n > 0 { *n } else { dim as i32 + *n + 1 };
            if (1..=dim as i32).contains(&d) {
                v.push(first + i64::from(d) - 1);
            }
        }
    } else if start_dom <= dim {
        v.push(first + i64::from(start_dom) - 1);
    }
    v.sort_unstable();
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i64, m: i64, d: i64) -> i64 {
        days_from_civil(y, m, d)
    }
    fn days_of(v: &[Wall]) -> Vec<(i64, u32, u32)> {
        v.iter().map(|w| civil_from_days(w.day)).map(|(y, m, d)| (y, m, d)).collect()
    }
    fn occ(rule: &str, start: Wall, from: i64, to: i64) -> Vec<(i64, u32, u32)> {
        days_of(&occurrences(&parse_rrule(rule).unwrap(), start, from, to, &[]))
    }

    #[test]
    fn parses_and_rejects() {
        let r = parse_rrule("RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE;COUNT=5").unwrap();
        assert_eq!((r.freq, r.interval, r.count, r.by_day.len()), (Freq::Weekly, 2, Some(5), 2));
        assert_eq!(parse_rrule("FREQ=MONTHLY;BYDAY=-1FR").unwrap().by_day, vec![(-1, 4)]);
        assert_eq!(parse_rrule("INTERVAL=2"), Err(RuleError::Malformed));
        assert_eq!(parse_rrule("FREQ=HOURLY"), Err(RuleError::Unsupported("FREQ=HOURLY".into())));
        assert_eq!(parse_rrule("FREQ=MONTHLY;BYSETPOS=1"), Err(RuleError::Unsupported("BYSETPOS".into())));
        assert_eq!(parse_rrule("FREQ=DAILY;INTERVAL=0"), Err(RuleError::Malformed));
        assert_eq!(parse_rrule("FREQ=DAILY;UNTIL=nope"), Err(RuleError::Malformed));
        assert!(parse_rrule("FREQ=DAILY;X-FOO=1").is_ok());
    }

    #[test]
    fn daily_with_count_and_interval() {
        let s = Wall::new(day(2026, 12, 1), 540);
        let v = occ("FREQ=DAILY;INTERVAL=2;COUNT=4", s, day(2026, 12, 1), day(2027, 1, 1));
        assert_eq!(v, vec![(2026, 12, 1), (2026, 12, 3), (2026, 12, 5), (2026, 12, 7)]);
        let v = occurrences(&parse_rrule("FREQ=DAILY").unwrap(), s, day(2026, 12, 3), day(2026, 12, 5), &[]);
        assert_eq!(days_of(&v), vec![(2026, 12, 3), (2026, 12, 4)]);
        assert_eq!(v[0].min, 540);
    }

    #[test]
    fn daily_jump_far_into_the_future() {
        // 15 years of a daily series: the window far away must be cheap and exact.
        let s = Wall::new(day(2010, 1, 1), 0);
        let v = occ("FREQ=DAILY", s, day(2026, 12, 7), day(2026, 12, 9), );
        assert_eq!(v, vec![(2026, 12, 7), (2026, 12, 8)]);
    }

    #[test]
    fn weekly_by_day_starts_on_monday_weeks() {
        // Start Thursday 10 Dec; every other week on Mon and Thu.
        let s = Wall::new(day(2026, 12, 10), 600);
        let v = occ("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,TH", s, day(2026, 12, 1), day(2027, 1, 15));
        assert_eq!(v, vec![(2026, 12, 10), (2026, 12, 21), (2026, 12, 24), (2027, 1, 4), (2027, 1, 7)]);
    }

    #[test]
    fn weekly_until_is_inclusive() {
        let s = Wall::new(day(2026, 12, 7), 0); // Monday
        let v = occ("FREQ=WEEKLY;UNTIL=20261221T000000Z", s, day(2026, 1, 1), day(2027, 1, 1));
        assert_eq!(v, vec![(2026, 12, 7), (2026, 12, 14), (2026, 12, 21)]);
    }

    #[test]
    fn monthly_by_ordinal_weekday_and_month_end() {
        let s = Wall::new(day(2026, 1, 8), 0);
        let v = occ("FREQ=MONTHLY;BYDAY=2TH", s, day(2026, 1, 1), day(2026, 4, 1));
        assert_eq!(v, vec![(2026, 1, 8), (2026, 2, 12), (2026, 3, 12)]);
        let s = Wall::new(day(2026, 1, 31), 0);
        // Day 31 does not exist in February or April: those months are skipped.
        let v = occ("FREQ=MONTHLY", s, day(2026, 1, 1), day(2026, 6, 1));
        assert_eq!(v, vec![(2026, 1, 31), (2026, 3, 31), (2026, 5, 31)]);
        let v = occ("FREQ=MONTHLY;BYMONTHDAY=-1", Wall::new(day(2026, 1, 31), 0), day(2026, 1, 1), day(2026, 5, 1));
        assert_eq!(v, vec![(2026, 1, 31), (2026, 2, 28), (2026, 3, 31), (2026, 4, 30)]);
    }

    #[test]
    fn yearly_and_leap_day() {
        let s = Wall::new(day(2024, 2, 29), 0);
        let v = occ("FREQ=YEARLY", s, day(2024, 1, 1), day(2029, 1, 1));
        assert_eq!(v, vec![(2024, 2, 29), (2028, 2, 29)]);
        let v = occ("FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU", Wall::new(day(2026, 3, 29), 120), day(2026, 1, 1), day(2028, 1, 1));
        assert_eq!(v, vec![(2026, 3, 29), (2027, 3, 28)]);
    }

    #[test]
    fn excluded_dates_and_window_start() {
        let s = Wall::new(day(2026, 12, 1), 0);
        let r = parse_rrule("FREQ=DAILY;COUNT=5").unwrap();
        let v = occurrences(&r, s, day(2026, 12, 1), day(2027, 1, 1), &[day(2026, 12, 2)]);
        assert_eq!(days_of(&v), vec![(2026, 12, 1), (2026, 12, 3), (2026, 12, 4), (2026, 12, 5)]);
        // COUNT counts excluded occurrences too
        let v = occurrences(&r, s, day(2026, 12, 4), day(2027, 1, 1), &[]);
        assert_eq!(days_of(&v), vec![(2026, 12, 4), (2026, 12, 5)]);
    }

    #[test]
    fn start_not_matching_the_rule_is_still_first() {
        // Start on a Thursday with BYDAY=MO: DTSTART is kept as the first occurrence.
        let s = Wall::new(day(2026, 12, 10), 0);
        let v = occ("FREQ=WEEKLY;BYDAY=MO;COUNT=3", s, day(2026, 12, 1), day(2027, 2, 1));
        assert_eq!(v, vec![(2026, 12, 10), (2026, 12, 14), (2026, 12, 21)]);
    }
}
