//! What the reminder of an event says, on the desktop and on the phone.

use folio_i18n::tr;

use super::date::iso;
use super::model::{DAY_MIN, Wall};

/// All-day events have no start time: their reminders count from 09:00 of the day.
pub const ALL_DAY_AT: u32 = 9 * 60;

/// The UTC instant of a local wall time.
pub fn utc_of(w: Wall, offset_at: &dyn Fn(i64) -> i64) -> i64 {
    let local = w.to_ms();
    let guess = local - offset_at(local);
    local - offset_at(guess)
}

pub fn hhmm(min: u32) -> String {
    format!("{:02}:{:02}", min / 60, min % 60)
}

/// What a reminder says, e.g. «En 10 min · a las 10:30 · Sala 2».
pub fn body_of(mins: u32, start: Wall, all_day: bool, today: i64, location: &str) -> String {
    let when = if all_day {
        match start.day - today {
            0 => tr!("cal-alarms-allday-today"),
            1 => tr!("cal-alarms-allday-tomorrow"),
            _ => tr!("cal-alarms-allday-date", date = iso(start.day)),
        }
    } else {
        let lead = match mins {
            0 => tr!("cal-alarms-now"),
            m if m < 60 => tr!("cal-alarms-in-min", n = m),
            m if m % 60 == 0 && m < DAY_MIN => tr!("cal-alarms-in-hours", n = m / 60),
            m if m < DAY_MIN => tr!("cal-alarms-in-hours-min", h = m / 60, m = m % 60),
            _ if start.day == today + 1 => tr!("common-tomorrow"),
            _ => tr!("cal-alarms-on-date", date = iso(start.day)),
        };
        if mins == 0 { format!("{lead} · {}", hhmm(start.min)) } else { tr!("cal-alarms-lead-at", lead = lead.as_str(), time = hhmm(start.min)) }
    };
    if location.trim().is_empty() { when } else { format!("{when} · {}", location.trim()) }
}

/// What a reminder says when the notebook is locked: only that an event is due, never which.
pub fn locked_text(mins: u32, start: Wall, all_day: bool, today: i64) -> (String, String) {
    if all_day {
        let day = match start.day - today {
            0 => tr!("cal-alarms-day-today"),
            1 => tr!("cal-alarms-day-tomorrow"),
            _ => tr!("cal-alarms-day-date", date = iso(start.day)),
        };
        return (tr!("cal-alarms-locked-allday-title"), tr!("cal-alarms-locked-allday-body", day = day.as_str()));
    }
    let title = tr!("cal-alarms-locked-event-at", time = hhmm(start.min));
    let body = match mins {
        0 => tr!("cal-alarms-locked-now"),
        m if m < 60 => tr!("cal-alarms-locked-in-min", n = m),
        m if m % 60 == 0 && m < DAY_MIN => tr!("cal-alarms-locked-in-hours", n = m / 60),
        m if m < DAY_MIN => tr!("cal-alarms-locked-in-hours-min", h = m / 60, m = m % 60),
        _ if start.day == today + 1 => tr!("cal-alarms-locked-tomorrow"),
        _ => tr!("cal-alarms-locked-date", date = iso(start.day)),
    };
    (title, body)
}
