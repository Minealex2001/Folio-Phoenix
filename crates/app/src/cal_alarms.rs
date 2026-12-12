//! Event reminders: a system notification `alarms` minutes before an event of the open notebook
//! starts (`ItemData::alarms`, set in the event sheet).
//!
//! Every 30 s the app reads the events of the next days off the UI thread and notifies the ones whose
//! reminder time fell since the last check. Nothing is read while the notebook is locked (the
//! notification would show its content); a reminder that fell while Folio was closed or the notebook
//! locked is not shown late, except within [`LATE_MS`]. Shown through `tray::notify` (Windows,
//! macOS and Linux behind one interface).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::Result;
use folio_core::calendar::{ItemData, Wall, model::DAY_MIN};
use gpui::{Context, Task};

use crate::app::FolioApp;
use crate::clock::Clock;

const EVERY: Duration = Duration::from_secs(30);
/// A reminder this late is still shown (the check runs every 30 s; a sleeping PC wakes up late).
const LATE_MS: i64 = 5 * 60_000;
/// All-day events have no start time: their reminders count from 09:00 of the day.
const ALL_DAY_AT: u32 = 9 * 60;

/// A reminder that is due.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Due {
    /// Unique per occurrence and reminder (so each fires once).
    pub key: String,
    pub at_ms: i64,
    pub title: String,
    pub body: String,
}

#[derive(Default)]
pub struct Alarms {
    db: Option<PathBuf>,
    /// Reminders due up to this instant were already handled.
    checked_ms: i64,
    fired: HashSet<String>,
    next: Option<Instant>,
    job: Option<Task<()>>,
}

/// The UTC instant of a local wall time.
fn utc_of(w: Wall, offset_at: &dyn Fn(i64) -> i64) -> i64 {
    let local = w.to_ms();
    let guess = local - offset_at(local);
    local - offset_at(guess)
}

fn hhmm(min: u32) -> String {
    format!("{:02}:{:02}", min / 60, min % 60)
}

/// What a reminder says, e.g. «En 10 min · a las 10:30 · Sala 2».
fn body_of(mins: u32, start: Wall, all_day: bool, today: i64, location: &str) -> String {
    let when = if all_day {
        match start.day - today {
            0 => "Hoy, todo el día".to_string(),
            1 => "Mañana, todo el día".to_string(),
            _ => format!("El {}, todo el día", folio_core::calendar::date::iso(start.day)),
        }
    } else {
        let lead = match mins {
            0 => "Ahora".to_string(),
            m if m < 60 => format!("En {m} min"),
            m if m % 60 == 0 && m < DAY_MIN => format!("En {} h", m / 60),
            m if m < DAY_MIN => format!("En {} h {} min", m / 60, m % 60),
            _ if start.day == today + 1 => "Mañana".to_string(),
            _ => format!("El {}", folio_core::calendar::date::iso(start.day)),
        };
        if mins == 0 { format!("{lead} · {}", hhmm(start.min)) } else { format!("{lead} · a las {}", hhmm(start.min)) }
    };
    if location.trim().is_empty() { when } else { format!("{when} · {}", location.trim()) }
}

/// The reminders of `events` that fall in `(after_ms, until_ms]` (UTC). `id` tells occurrences of
/// different events apart; `today` is the local day at `until_ms`.
pub fn due_between(
    events: &[(String, ItemData)],
    after_ms: i64,
    until_ms: i64,
    today: i64,
    offset_at: &dyn Fn(i64) -> i64,
) -> Vec<Due> {
    let mut out = Vec::new();
    for (id, data) in events {
        if data.alarms.is_empty() {
            continue;
        }
        let lead = i64::from(*data.alarms.iter().max().unwrap_or(&0));
        // Occurrences that start between now and the longest reminder from now (plus a day either side).
        let to = today + lead / i64::from(DAY_MIN) + 3;
        for o in folio_core::calendar::expand(data, today - 1, to, offset_at) {
            let base = if o.all_day { Wall::new(o.start.day, ALL_DAY_AT) } else { o.start };
            let start_ms = utc_of(base, offset_at);
            for &m in &data.alarms {
                let at = start_ms - i64::from(m) * 60_000;
                if at > after_ms && at <= until_ms {
                    out.push(Due {
                        key: format!("{id}:{}:{m}", o.start.to_ms()),
                        at_ms: at,
                        title: if data.title.trim().is_empty() { "Evento sin título".into() } else { data.title.trim().to_string() },
                        body: body_of(m, o.start, o.all_day, today, &data.location),
                    });
                }
            }
        }
    }
    out.sort_by_key(|d| d.at_ms);
    out
}

/// Read the notebook's events and external items of the coming days. Blocking.
fn read(db: &Path, today: i64) -> Result<Vec<(String, ItemData)>> {
    let store = crate::opener::open_reader(db)?;
    // Reminders of more than a week are not offered; a custom one longer than that is missed.
    let (from, to) = (today - 1, today + 9);
    let calendars: HashSet<String> = store.cal_calendars()?.into_iter().map(|c| c.id).collect();
    let mut out: Vec<(String, ItemData)> =
        store.cal_events_between(from, to)?.into_iter().filter(|e| calendars.contains(&e.calendar_id)).map(|e| (e.id, e.data)).collect();
    out.extend(store.cal_source_items_between(from, to)?.into_iter().map(|(sid, it)| (format!("{sid}/{}", it.external_id), it.data)));
    Ok(out)
}

impl FolioApp {
    /// Called from the app's tick: every 30 s, notify the reminders that fell since the last check.
    pub(crate) fn alarms_tick(&mut self, cx: &mut Context<Self>) {
        let db = self.db.clone().filter(|_| !self.in_memory && !self.is_locked());
        let now = Instant::now();
        let a = &mut self.sec.alarms;
        if a.db != db {
            // Another notebook, or locked: start over from now (nothing old is shown).
            *a = Alarms { db: db.clone(), checked_ms: Clock::now().now_ms - 60_000, ..Default::default() };
        }
        let Some(db) = db else { return };
        if a.job.is_some() || a.next.is_some_and(|t| now < t) {
            return;
        }
        a.next = Some(now + EVERY);
        let clock = Clock::now();
        let after = a.checked_ms.max(clock.now_ms - LATE_MS);
        a.job = Some(cx.spawn(async move |this, cx| {
            let d = db.clone();
            let res = cx
                .background_executor()
                .spawn(async move {
                    let today = clock.today();
                    read(&d, today).map(|ev| due_between(&ev, after, clock.now_ms, today, &crate::cal_data::offset_at))
                })
                .await;
            let _ = this.update(cx, |this, _| {
                let locked = this.is_locked();
                let a = &mut this.sec.alarms;
                a.job = None;
                if a.db.as_ref() != Some(&db) || locked {
                    return;
                }
                match res {
                    Ok(due) => {
                        a.checked_ms = clock.now_ms;
                        for d in due {
                            if a.fired.insert(d.key.clone()) {
                                crate::tray::notify(&d.title, &d.body);
                            }
                        }
                    }
                    Err(e) => eprintln!("[folio] event reminders: {e:#}"),
                }
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::calendar::When;

    const MIN: i64 = 60_000;

    fn ev(day: i64, min: u32, alarms: Vec<u32>) -> ItemData {
        let mut d = ItemData::new("Revisión", When::Floating(Wall::new(day, min)), Some(When::Floating(Wall::new(day, min + 30))));
        d.alarms = alarms;
        d
    }

    #[test]
    fn fires_once_inside_the_window_and_says_when() {
        let utc = |_: i64| 0;
        let day = 20_000;
        let e = vec![("a".to_string(), ev(day, 10 * 60, vec![10, 0]))];
        let start = Wall::new(day, 600).to_ms();
        // 10 minutes before: only the «10 min» reminder.
        let d = due_between(&e, start - 11 * MIN, start - 10 * MIN, day, &utc);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].body, "En 10 min · a las 10:00");
        // The next window does not repeat it; the one at the start fires.
        let d = due_between(&e, start - 10 * MIN, start, day, &utc);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].body, "Ahora · 10:00");
    }

    #[test]
    fn local_offset_and_series_and_all_day() {
        // UTC+1: an event at 10:00 local starts at 09:00 UTC.
        let plus1 = |_: i64| 60 * MIN;
        let day = 20_000;
        let mut d = ev(day, 600, vec![5]);
        d.rrule = Some("FREQ=DAILY".into());
        d.location = "Sala 2".into();
        let e = vec![("s".to_string(), d)];
        let second = Wall::new(day + 1, 600).to_ms() - 60 * MIN;
        let got = due_between(&e, second - 6 * MIN, second - 5 * MIN, day + 1, &plus1);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].body, "En 5 min · a las 10:00 · Sala 2");
        assert!(got[0].key.starts_with("s:"));

        let mut a = ItemData::new("Cumpleaños", When::Date(day + 1), Some(When::Date(day + 2)));
        a.alarms = vec![DAY_MIN];
        let e = vec![("b".to_string(), a)];
        let at = Wall::new(day, ALL_DAY_AT).to_ms();
        let got = due_between(&e, at - MIN, at, day, &|_| 0);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].body, "Mañana, todo el día");
    }

    #[test]
    fn no_alarms_no_reminders() {
        let e = vec![("a".to_string(), ev(20_000, 600, vec![]))];
        assert!(due_between(&e, 0, i64::MAX / 2, 20_000, &|_| 0).is_empty());
    }
}
