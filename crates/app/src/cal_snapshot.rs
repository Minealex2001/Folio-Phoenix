//! The in-memory snapshot of a locked notebook's calendar: which slots are busy and when reminders are
//! due, with no titles, places, notes or any other content. Taken right before the notebook closes
//! (`lock_now`), kept only in memory (never written anywhere), and dropped when the notebook is
//! unlocked, switched or the app quits. It feeds the «libre/ocupado» calendar on the lock screen
//! (`cal_locked.rs`) and the system reminders while locked (`cal_alarms.rs`).
//!
//! What it keeps of an event: its start and end (a series keeps its rule and removed dates, so it
//! expands as it did), its reminders and an opaque id so a reminder is never repeated after
//! unlocking. Of a task: its due date and time, and whether it asked for a reminder.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::Result;
use folio_core::calendar::ItemData;

use crate::cal_alarms::{TaskAlarm, read};
use crate::cal_model::{CalItem, Origin};

/// Days before today and after today the snapshot covers.
pub const BACK_DAYS: i64 = 7;
pub const AHEAD_DAYS: i64 = 60;

pub struct BusySnapshot {
    pub db: PathBuf,
    pub notebook_id: String,
    /// Days `[from, to)` the snapshot covers (the locked calendar shows nothing outside).
    pub from: i64,
    pub to: i64,
    pub taken_ms: i64,
    /// Events and external items stripped of everything but their timing and reminders.
    pub events: Vec<(String, ItemData)>,
    /// Ids of the ones on a calendar that was hidden: no busy slot, but reminders still fire.
    pub hidden: HashSet<String>,
    pub tasks: Vec<TaskAlarm>,
}

impl std::fmt::Debug for BusySnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Counts only: even a log line must not carry what is in it.
        write!(f, "BusySnapshot({} events, {} tasks)", self.events.len(), self.tasks.len())
    }
}

/// An item with only its timing and reminders.
pub fn strip(d: &ItemData) -> ItemData {
    let mut s = ItemData::new("", d.start, d.end);
    s.rrule = d.rrule.clone();
    s.exdates = d.exdates.clone();
    s.alarms = d.alarms.clone();
    s
}

impl BusySnapshot {
    /// Read the notebook now (blocking; the key must still be known). `today` is the local day.
    pub fn capture(db: &Path, notebook_id: &str, today: i64, now_ms: i64) -> Result<Self> {
        let (from, to) = (today - BACK_DAYS, today + AHEAD_DAYS);
        let r = read(db, from, to)?;
        Ok(Self::from_read(db, notebook_id, from, to, now_ms, r.events, r.tasks))
    }

    pub fn from_read(
        db: &Path,
        notebook_id: &str,
        from: i64,
        to: i64,
        taken_ms: i64,
        events: Vec<(String, ItemData, bool)>,
        tasks: Vec<TaskAlarm>,
    ) -> Self {
        let hidden = events.iter().filter(|(_, _, v)| !v).map(|(id, _, _)| id.clone()).collect();
        let events = events.into_iter().map(|(id, d, _)| (id, strip(&d))).collect();
        // A task keeps its due time and reminder flag; its text and page are gone.
        let tasks = tasks.into_iter().map(|t| TaskAlarm { title: String::new(), page: String::new(), ..t }).collect();
        Self { db: db.to_path_buf(), notebook_id: notebook_id.to_string(), from, to, taken_ms, events, hidden, tasks }
    }

    /// The busy slots touching days `[from, to)` (clamped to what the snapshot covers), as items the
    /// calendar screen draws. Nothing identifies the event they came from.
    pub fn busy_items(&self, from: i64, to: i64, offset_at: &dyn Fn(i64) -> i64) -> Vec<CalItem> {
        let (from, to) = (from.max(self.from), to.min(self.to));
        if from >= to {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (id, data) in &self.events {
            if self.hidden.contains(id) {
                continue;
            }
            out.extend(
                crate::cal_model::occurrence_items(
                    Origin::Event,
                    "",
                    "",
                    "neutral",
                    data,
                    folio_core::calendar::ItemKind::Event,
                    false,
                    &folio_core::calendar::SyncStatus::Synced,
                    from,
                    to,
                    offset_at,
                )
                .into_iter(),
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::calendar::{Wall, When};

    #[test]
    fn the_snapshot_keeps_no_content() {
        let day = 20_000;
        let mut d = ItemData::new("Reunión secreta", When::Floating(Wall::new(day, 600)), Some(When::Floating(Wall::new(day, 660))));
        d.notes = "notas privadas".into();
        d.location = "Sala 7".into();
        d.url = Some("https://example.com/privado".into());
        d.raw = Some("BEGIN:VEVENT SUMMARY:privado".into());
        d.alarms = vec![10];
        let task = TaskAlarm { id: "t".into(), title: "Pagar a Ana".into(), page: "Mi página".into(), day, min: Some(900), reminder: true };
        let s = BusySnapshot::from_read(Path::new("/x"), "nb", day - 7, day + 60, 0, vec![("e1".into(), d, true)], vec![task]);
        let shown = format!("{:?}{:?}{:?}", s.events, s.tasks, s);
        for secret in ["secreta", "privadas", "Sala 7", "privado", "VEVENT", "Ana", "Mi página"] {
            assert!(!shown.contains(secret), "{secret} leaked");
        }
        assert_eq!(s.events[0].1.alarms, vec![10]);
        let items = s.busy_items(day, day + 1, &|_| 0);
        assert_eq!(items.len(), 1);
        let it = &items[0];
        assert!(it.title == "Ocupado" || it.title.is_empty());
        assert!(it.id.is_empty() && it.location.is_empty() && it.notes.is_empty() && it.task.is_none());
        assert_eq!((it.start, it.end), (Wall::new(day, 600), Wall::new(day, 660)));
    }

    #[test]
    fn series_expand_and_hidden_calendars_and_window() {
        let day = 20_000;
        let mut daily = ItemData::new("x", When::Floating(Wall::new(day, 540)), Some(When::Floating(Wall::new(day, 600))));
        daily.rrule = Some("FREQ=DAILY".into());
        let one = ItemData::new("y", When::Date(day + 100), Some(When::Date(day + 101)));
        let hid = ItemData::new("z", When::Floating(Wall::new(day, 700)), Some(When::Floating(Wall::new(day, 760))));
        let s = BusySnapshot::from_read(
            Path::new("/x"),
            "nb",
            day - 7,
            day + 60,
            0,
            vec![("a".into(), daily, true), ("b".into(), one, true), ("c".into(), hid, false)],
            vec![],
        );
        // The series gives one slot per day; the hidden calendar gives none.
        assert_eq!(s.busy_items(day, day + 3, &|_| 0).len(), 3);
        // Outside the window nothing is claimed, not even for a series.
        assert!(s.busy_items(day + 61, day + 70, &|_| 0).is_empty());
        assert!(s.busy_items(day + 99, day + 102, &|_| 0).is_empty());
    }
}
