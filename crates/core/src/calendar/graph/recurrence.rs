//! RRULE to Microsoft Graph `patternedRecurrence`
//! (<https://learn.microsoft.com/graph/api/resources/patternedrecurrence>, `recurrencepattern`,
//! `recurrencerange`).
//!
//! Only what Graph can say exactly is converted; anything else is a [`FetchErrorKind::Config`] error
//! with a message for the user. Graph's six pattern types: `daily`, `weekly` (needs `daysOfWeek` and
//! `firstDayOfWeek`), `absoluteMonthly` (`dayOfMonth`), `relativeMonthly` (`daysOfWeek` + `index`),
//! `absoluteYearly` (`dayOfMonth` + `month`), `relativeYearly` (`daysOfWeek` + `index` + `month`).
//! Only the properties a type needs are sent ("any property that you include that does not have a
//! supported value would result in an error", recurrencepattern doc).

use serde_json::{Value, json};

use crate::calendar::date::{civil_from_days, iso, weekday};
use crate::calendar::provider::{FetchError, FetchErrorKind};
use crate::calendar::recur::{Freq, Rule, parse_rrule};

const DAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];

fn unsupported() -> FetchError {
    FetchError::new(FetchErrorKind::Config, "Outlook no admite esta forma de repetir el evento")
}

/// The first day of the week named by `WKST` (Monday when absent or unknown).
fn wkst(rrule: &str) -> &'static str {
    let s = rrule.trim();
    let s = s.strip_prefix("RRULE:").unwrap_or(s);
    for part in s.split(';') {
        if let Some((k, v)) = part.split_once('=')
            && k.trim().eq_ignore_ascii_case("WKST")
        {
            return match v.trim().to_ascii_uppercase().as_str() {
                "TU" => "tuesday",
                "WE" => "wednesday",
                "TH" => "thursday",
                "FR" => "friday",
                "SA" => "saturday",
                "SU" => "sunday",
                _ => "monday",
            };
        }
    }
    "monday"
}

fn index_name(n: i32) -> Option<&'static str> {
    Some(match n {
        1 => "first",
        2 => "second",
        3 => "third",
        4 => "fourth",
        -1 => "last",
        _ => return None,
    })
}

/// Days of a `BYDAY` list that all carry the same ordinal (`2TU,2TH`): `(index, weekday names)`.
fn relative_days(rule: &Rule) -> Result<(&'static str, Vec<&'static str>), FetchError> {
    let ord = rule.by_day[0].0;
    if rule.by_day.iter().any(|(o, _)| *o != ord) {
        return Err(unsupported());
    }
    let idx = index_name(ord).ok_or_else(unsupported)?;
    let mut days: Vec<&str> = Vec::new();
    for (_, wd) in &rule.by_day {
        let n = DAYS[*wd as usize];
        if !days.contains(&n) {
            days.push(n);
        }
    }
    Ok((idx, days))
}

/// The `recurrence` property for a series starting on `start_day` (UTC day count).
pub(super) fn pattern_from_rrule(rrule: &str, start_day: i64) -> Result<Value, FetchError> {
    let rule = parse_rrule(rrule).map_err(|_| unsupported())?;
    let (_, start_month, start_dom) = civil_from_days(start_day);
    let interval = rule.interval;
    let pattern = match rule.freq {
        Freq::Daily => {
            if !rule.by_day.is_empty() || !rule.by_month_day.is_empty() || !rule.by_month.is_empty() {
                return Err(unsupported());
            }
            json!({ "type": "daily", "interval": interval })
        }
        Freq::Weekly => {
            if !rule.by_month_day.is_empty() || !rule.by_month.is_empty() || rule.by_day.iter().any(|(o, _)| *o != 0) {
                return Err(unsupported());
            }
            let mut days: Vec<&str> = Vec::new();
            for (_, wd) in &rule.by_day {
                if !days.contains(&DAYS[*wd as usize]) {
                    days.push(DAYS[*wd as usize]);
                }
            }
            if days.is_empty() {
                days.push(DAYS[weekday(start_day) as usize]);
            }
            json!({ "type": "weekly", "interval": interval, "daysOfWeek": days, "firstDayOfWeek": wkst(rrule) })
        }
        Freq::Monthly => {
            if !rule.by_month.is_empty() {
                return Err(unsupported());
            }
            match (rule.by_day.is_empty(), rule.by_month_day.len()) {
                (true, 0) => json!({ "type": "absoluteMonthly", "interval": interval, "dayOfMonth": start_dom }),
                (true, 1) if rule.by_month_day[0] > 0 => json!({ "type": "absoluteMonthly", "interval": interval, "dayOfMonth": rule.by_month_day[0] }),
                (false, 0) => {
                    let (idx, days) = relative_days(&rule)?;
                    json!({ "type": "relativeMonthly", "interval": interval, "daysOfWeek": days, "index": idx })
                }
                _ => return Err(unsupported()),
            }
        }
        Freq::Yearly => {
            if rule.by_month.len() > 1 {
                return Err(unsupported());
            }
            let month = rule.by_month.first().copied().unwrap_or(start_month);
            match (rule.by_day.is_empty(), rule.by_month_day.len()) {
                (true, 0) => {
                    // Without BYMONTH/BYMONTHDAY the rule repeats on the start's own date.
                    json!({ "type": "absoluteYearly", "interval": interval, "dayOfMonth": start_dom, "month": month })
                }
                (true, 1) if rule.by_month_day[0] > 0 => json!({ "type": "absoluteYearly", "interval": interval, "dayOfMonth": rule.by_month_day[0], "month": month }),
                (false, 0) => {
                    let (idx, days) = relative_days(&rule)?;
                    json!({ "type": "relativeYearly", "interval": interval, "daysOfWeek": days, "index": idx, "month": month })
                }
                _ => return Err(unsupported()),
            }
        }
    };
    let start_date = iso(start_day);
    let range = match (rule.until, rule.count) {
        (Some(u), _) => json!({ "type": "endDate", "startDate": start_date, "endDate": iso(u) }),
        (None, Some(n)) if n >= 1 => json!({ "type": "numbered", "startDate": start_date, "numberOfOccurrences": n }),
        (None, Some(_)) => return Err(unsupported()),
        (None, None) => json!({ "type": "noEnd", "startDate": start_date }),
    };
    Ok(json!({ "pattern": pattern, "range": range }))
}
