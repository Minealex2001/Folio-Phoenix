//! Event reminders: a system notification `alarms` minutes before an event of the open notebook
//! starts (`ItemData::alarms`, set in the event sheet).
//!
//! Every 30 s the app reads the events of the next days off the UI thread and notifies the ones whose
//! reminder time fell since the last check. Tasks with a due time (or with «Recordarme en la fecha
//! límite» on) notify at that time too. While the notebook is locked nothing is read from disk: the
//! reminders come from the in-memory snapshot taken when it locked (`cal_snapshot.rs`) and say only
//! that something is due, never what (the notification would show its content). A reminder that fell
//! while Folio was closed is not shown late, except within [`LATE_MS`]. The same keys are used
//! locked and unlocked, so locking or unlocking never repeats a notification. Shown through
//! `tray::notify` (Windows, macOS and Linux behind one interface).

use folio_i18n::tr;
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
pub(crate) fn utc_of(w: Wall, offset_at: &dyn Fn(i64) -> i64) -> i64 {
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
            0 => tr!("cal-alarms-allday-today"),
            1 => tr!("cal-alarms-allday-tomorrow"),
            _ => tr!("cal-alarms-allday-date", date = folio_core::calendar::date::iso(start.day)),
        }
    } else {
        let lead = match mins {
            0 => tr!("cal-alarms-now"),
            m if m < 60 => tr!("cal-alarms-in-min", n = m),
            m if m % 60 == 0 && m < DAY_MIN => tr!("cal-alarms-in-hours", n = m / 60),
            m if m < DAY_MIN => tr!("cal-alarms-in-hours-min", h = m / 60, m = m % 60),
            _ if start.day == today + 1 => tr!("common-tomorrow"),
            _ => tr!("cal-alarms-on-date", date = folio_core::calendar::date::iso(start.day)),
        };
        if mins == 0 { format!("{lead} · {}", hhmm(start.min)) } else { tr!("cal-alarms-lead-at", lead = lead.as_str(), time = hhmm(start.min)) }
    };
    if location.trim().is_empty() { when } else { format!("{when} · {}", location.trim()) }
}

/// What a reminder says when the notebook is locked: only that an event is due, never which.
fn locked_text(mins: u32, start: Wall, all_day: bool, today: i64) -> (String, String) {
    if all_day {
        let day = match start.day - today {
            0 => tr!("cal-alarms-day-today"),
            1 => tr!("cal-alarms-day-tomorrow"),
            _ => tr!("cal-alarms-day-date", date = folio_core::calendar::date::iso(start.day)),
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
        _ => tr!("cal-alarms-locked-date", date = folio_core::calendar::date::iso(start.day)),
    };
    (title, body)
}

/// A task that may notify: the minimum of what a reminder needs. `title` and `page` are empty in a
/// locked snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskAlarm {
    pub id: String,
    pub title: String,
    pub page: String,
    pub day: i64,
    /// Minutes since midnight of the due time; `None`: a date only.
    pub min: Option<u32>,
    /// «Recordarme en la fecha límite»: a task with a date only notifies at [`ALL_DAY_AT`] if on.
    pub reminder: bool,
}

/// The alarm of an open task: its due date and time, and whether it asked for a reminder.
pub fn task_alarm(t: &folio_store::TaskItem) -> Option<TaskAlarm> {
    if t.done {
        return None;
    }
    let day = folio_core::calendar::date::parse_iso(t.due.as_deref()?)?;
    let raw: Option<serde_json::Value> = t.raw.as_deref().and_then(|r| serde_json::from_str(r).ok());
    let full = raw.as_ref().and_then(|v| v.get("dueDate")).and_then(|d| d.as_str());
    let min = full.and_then(crate::cal_model::due_time);
    let reminder = raw.as_ref().and_then(|v| v.get("reminderEnabled")).and_then(|b| b.as_bool()) == Some(true);
    (min.is_some() || reminder).then(|| TaskAlarm { id: t.block_id.clone(), title: t.text.clone(), page: t.page_title.clone(), day, min, reminder })
}

/// The task reminders that fall in `(after_ms, until_ms]` (UTC): at the due time, or at 09:00 of the
/// day for a task with a date only and a reminder. `redact`: say nothing about the task.
pub fn tasks_due_between(tasks: &[TaskAlarm], after_ms: i64, until_ms: i64, today: i64, offset_at: &dyn Fn(i64) -> i64, redact: bool) -> Vec<Due> {
    let mut out = Vec::new();
    for t in tasks {
        let at = utc_of(Wall::new(t.day, t.min.unwrap_or(ALL_DAY_AT)), offset_at);
        if at <= after_ms || at > until_ms {
            continue;
        }
        let when = match t.day - today {
            0 => tr!("cal-alarms-day-today"),
            1 => tr!("cal-alarms-day-tomorrow"),
            _ => tr!("cal-alarms-day-date", date = folio_core::calendar::date::iso(t.day)),
        };
        let (title, body) = match (redact, t.min) {
            (true, Some(m)) => (tr!("cal-alarms-task-at", time = hhmm(m)), tr!("cal-alarms-task-due-now")),
            (true, None) => (tr!("cal-alarms-task-today"), tr!("cal-alarms-task-due-when", when = when.as_str())),
            (false, m) => {
                let title = if t.title.trim().is_empty() { tr!("cal-alarms-task-untitled") } else { t.title.trim().to_string() };
                let head = match m {
                    Some(m) => tr!("cal-alarms-due-now", time = hhmm(m)),
                    None => tr!("cal-alarms-due-when", when = when.as_str()),
                };
                (title, if t.page.trim().is_empty() { head } else { format!("{head} · {}", t.page.trim()) })
            }
        };
        out.push(Due { key: format!("task:{}:{}:{}", t.id, t.day, t.min.map_or(-1, i64::from)), at_ms: at, title, body });
    }
    out.sort_by_key(|d| d.at_ms);
    out
}

/// The reminders of `events` that fall in `(after_ms, until_ms]` (UTC). `redact`: say nothing about
/// the event (the notebook is locked). `id` tells occurrences of
/// different events apart; `today` is the local day at `until_ms`.
pub fn due_between(
    events: &[(String, ItemData)],
    after_ms: i64,
    until_ms: i64,
    today: i64,
    offset_at: &dyn Fn(i64) -> i64,
    redact: bool,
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
                    let (title, body) = if redact {
                        locked_text(m, o.start, o.all_day, today)
                    } else {
                        let title = if data.title.trim().is_empty() { tr!("cal-alarms-event-untitled") } else { data.title.trim().to_string() };
                        (title, body_of(m, o.start, o.all_day, today, &data.location))
                    };
                    out.push(Due { key: format!("{id}:{}:{m}", o.start.to_ms()), at_ms: at, title, body });
                }
            }
        }
    }
    out.sort_by_key(|d| d.at_ms);
    out
}

/// What the reminders read of a notebook.
pub struct Read {
    /// Events and external items as `(id, data, visible)`: the calendar's visibility only matters for the
    /// locked calendar view, reminders ignore it.
    pub events: Vec<(String, ItemData, bool)>,
    pub tasks: Vec<TaskAlarm>,
}

/// Read the notebook's events, external items and timed tasks of days `[from, to)`. Blocking.
pub fn read(db: &Path, from: i64, to: i64) -> Result<Read> {
    let store = crate::opener::open_reader(db)?;
    let cals: std::collections::HashMap<String, bool> = store.cal_calendars()?.into_iter().map(|c| (c.id, c.visible)).collect();
    let srcs: std::collections::HashMap<String, bool> = store.cal_sources()?.into_iter().map(|s| (s.id, s.visible)).collect();
    let mut events: Vec<(String, ItemData, bool)> =
        store.cal_events_between(from, to)?.into_iter().filter_map(|e| cals.get(&e.calendar_id).map(|v| (e.id, e.data, *v))).collect();
    events.extend(
        store
            .cal_source_items_between(from, to)?
            .into_iter()
            .filter_map(|(sid, it)| srcs.get(&sid).map(|v| (format!("{sid}/{}", it.external_id), it.data, *v))),
    );
    let today_iso = Clock::now().today_iso();
    let tasks = store
        .tasks(folio_store::TaskFilter::Open, &today_iso, None)?
        .iter()
        .filter_map(task_alarm)
        .filter(|t| t.day >= from && t.day < to)
        .collect();
    Ok(Read { events, tasks })
}

/// Notify what is due, once each.
fn fire(a: &mut Alarms, due: Vec<Due>) {
    for d in due {
        let now = Clock::now().now_ms;
        if a.fired.insert(d.key.clone()) {
            if crate::notified::first(&format!("alarm:{}", d.key), now) {
                // Nothing of the event (title, place) is logged: when it was due and how late it came.
                crate::diag::info("calendar: reminder fired", &[("due_utc_ms", d.at_ms.into()), ("late_s", ((now - d.at_ms) / 1000).into())]);
                crate::tray::notify(&d.title, &d.body);
            } else {
                crate::diag::debug("calendar: reminder already fired before the restart, not repeated", &[("due_utc_ms", d.at_ms.into())]);
            }
        }
    }
}

impl FolioApp {
    /// Called from the app's tick: every 30 s, notify the reminders that fell since the last check.
    pub(crate) fn alarms_tick(&mut self, cx: &mut Context<Self>) {
        // Locked: the snapshot taken when the notebook locked (nothing is read from disk).
        let snap = self.sec.snapshot.clone().filter(|_| self.is_locked());
        let db = match &snap {
            Some(s) => Some(s.db.clone()),
            None => self.db.clone().filter(|_| !self.in_memory && !self.is_locked()),
        };
        let now = Instant::now();
        // No notebook for a moment (locking, unlocking, switching): what was fired is kept, so the same
        // notebook coming back repeats nothing.
        let Some(db) = db else { return };
        let a = &mut self.sec.alarms;
        if a.db.as_ref() != Some(&db) {
            // Another notebook: start over from now (nothing old is shown).
            *a = Alarms { db: Some(db.clone()), checked_ms: Clock::now().now_ms - 60_000, ..Default::default() };
        }
        if a.job.is_some() || a.next.is_some_and(|t| now < t) {
            return;
        }
        a.next = Some(now + EVERY);
        let clock = Clock::now();
        let after = a.checked_ms.max(clock.now_ms - LATE_MS);
        if let Some(snap) = snap {
            let today = clock.today();
            let off = &crate::cal_data::offset_at;
            let mut due = due_between(&snap.events, after, clock.now_ms, today, off, true);
            due.extend(tasks_due_between(&snap.tasks, after, clock.now_ms, today, off, true));
            a.checked_ms = clock.now_ms;
            fire(a, due);
            return;
        }
        a.job = Some(cx.spawn(async move |this, cx| {
            let d = db.clone();
            let res = cx
                .background_executor()
                .spawn(async move {
                    let today = clock.today();
                    // Reminders of more than a week are not offered; a custom one longer than that is missed.
                    read(&d, today - 1, today + 9).map(|r| {
                        let events: Vec<(String, ItemData)> = r.events.into_iter().map(|(id, d, _)| (id, d)).collect();
                        let off = &crate::cal_data::offset_at;
                        let mut due = due_between(&events, after, clock.now_ms, today, off, false);
                        due.extend(tasks_due_between(&r.tasks, after, clock.now_ms, today, off, false));
                        due
                    })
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
                        fire(a, due);
                    }
                    Err(e) => crate::diag::warn("calendar: could not read the event reminders", &[("error", crate::diag::err(&e))]),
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
        let d = due_between(&e, start - 11 * MIN, start - 10 * MIN, day, &utc, false);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].body, "En 10 min · a las 10:00");
        // The next window does not repeat it; the one at the start fires.
        let d = due_between(&e, start - 10 * MIN, start, day, &utc, false);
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
        let got = due_between(&e, second - 6 * MIN, second - 5 * MIN, day + 1, &plus1, false);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].body, "En 5 min · a las 10:00 · Sala 2");
        assert!(got[0].key.starts_with("s:"));

        let mut a = ItemData::new("Cumpleaños", When::Date(day + 1), Some(When::Date(day + 2)));
        a.alarms = vec![DAY_MIN];
        let e = vec![("b".to_string(), a)];
        let at = Wall::new(day, ALL_DAY_AT).to_ms();
        let got = due_between(&e, at - MIN, at, day, &|_| 0, false);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].body, "Mañana, todo el día");
    }

    #[test]
    fn no_alarms_no_reminders() {
        let e = vec![("a".to_string(), ev(20_000, 600, vec![]))];
        assert!(due_between(&e, 0, i64::MAX / 2, 20_000, &|_| 0, false).is_empty());
    }

    fn task(id: &str, day: i64, min: Option<u32>, reminder: bool) -> TaskAlarm {
        TaskAlarm { id: id.into(), title: "Pagar el alquiler".into(), page: "Casa".into(), day, min, reminder }
    }

    #[test]
    fn timed_tasks_notify_at_their_time_once() {
        let day = 20_000;
        let t = vec![task("a", day, Some(16 * 60), false)];
        let at = Wall::new(day, 16 * 60).to_ms();
        let d = tasks_due_between(&t, at - MIN, at, day, &|_| 0, false);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].title, "Pagar el alquiler");
        assert_eq!(d[0].body, "Vence ahora · 16:00 · Casa");
        // The next window repeats nothing, and nothing fires before the time.
        assert!(tasks_due_between(&t, at, at + 30 * MIN, day, &|_| 0, false).is_empty());
        assert!(tasks_due_between(&t, at - 30 * MIN, at - MIN, day, &|_| 0, false).is_empty());
    }

    #[test]
    fn date_only_tasks_need_the_reminder_and_notify_at_nine() {
        let day = 20_000;
        let at = Wall::new(day, ALL_DAY_AT).to_ms();
        let with = vec![task("a", day, None, true)];
        let d = tasks_due_between(&with, at - MIN, at, day, &|_| 0, false);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].body, "Vence hoy · Casa");
        // Without the reminder (and no time) a task is not an alarm at all.
        let raw = r#"{"title":"x","dueDate":"2026-12-10"}"#;
        let t = folio_store::TaskItem {
            block_id: "b".into(),
            page_id: "p".into(),
            page_title: "Casa".into(),
            kind: folio_store::TaskKind::Task,
            text: "x".into(),
            done: false,
            due: Some("2026-12-10".into()),
            priority: None,
            raw: Some(raw.into()),
            tags: vec![],
            assignee: None,
        };
        assert!(task_alarm(&t).is_none());
        let timed = folio_store::TaskItem { raw: Some(r#"{"dueDate":"2026-12-10T09:30"}"#.into()), ..t.clone() };
        assert_eq!(task_alarm(&timed).unwrap().min, Some(570));
        let done = folio_store::TaskItem { done: true, ..timed };
        assert!(task_alarm(&done).is_none());
    }

    #[test]
    fn locked_reminders_say_nothing_and_keep_the_same_keys() {
        let utc = |_: i64| 0;
        let day = 20_000;
        let e = vec![("a".to_string(), ev(day, 16 * 60, vec![10]))];
        let start = Wall::new(day, 16 * 60).to_ms();
        let open = due_between(&e, start - 11 * MIN, start - 10 * MIN, day, &utc, false);
        let locked = due_between(&e, start - 11 * MIN, start - 10 * MIN, day, &utc, true);
        assert_eq!(locked.len(), 1);
        assert_eq!(locked[0].title, "Evento a las 16:00");
        assert_eq!(locked[0].body, "Tienes un evento dentro de 10 min");
        assert!(!locked[0].title.contains("Revisión") && !locked[0].body.contains("Revisión"));
        // Locking or unlocking never repeats a notification.
        assert_eq!(open[0].key, locked[0].key);

        let t = vec![TaskAlarm { title: String::new(), page: String::new(), ..task("a", day, Some(16 * 60), false) }];
        let d = tasks_due_between(&t, start - MIN, start, day, &utc, true);
        assert_eq!((d[0].title.as_str(), d[0].body.as_str()), ("Tarea a las 16:00", "Tienes una tarea que vence ahora"));
        let open = tasks_due_between(&[task("a", day, Some(16 * 60), false)], start - MIN, start, day, &utc, false);
        assert_eq!(open[0].key, d[0].key);
    }
}
