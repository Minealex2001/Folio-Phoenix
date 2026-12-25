//! The calendar as Home and the search palette see it: the «Próximos eventos» agenda, the days of
//! the month that have events, and the search of events by title or place. Everything is derived
//! from the same items the calendar screen draws (`cal_data::load_store`), so own events,
//! subscriptions and accounts, recurring series and dated tasks all behave as they do there.
//! No GPUI here: pure functions, unit-tested; the store is only read.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use folio_core::calendar::{self as fc, Wall};
use folio_store::Store;

use crate::cal_data::{self, CalData};
use crate::cal_model::{self as m, CalItem, Origin};
use crate::clock::Clock;

/// Rows of the Home card.
pub const AGENDA_ROWS: usize = 8;
/// Days of the window Home looks into when today and tomorrow are empty.
pub const LOOKAHEAD_DAYS: i64 = 14;
/// Distinct days shown when falling back to the next days with something.
pub const FALLBACK_DAYS: usize = 3;

/// One line of «Próximos eventos».
#[derive(Clone, Debug, PartialEq)]
pub struct AgendaRow {
    /// Key of the calendar item: the calendar opens its detail card with it.
    pub key: String,
    /// The day the row is listed under (a multi-day event is listed under its first day in the window).
    pub day: i64,
    /// Start and end minute of day; `None` for all-day items and tasks without a time.
    pub start_min: Option<u32>,
    pub end_min: Option<u32>,
    pub title: String,
    pub place: String,
    /// Palette key of its calendar.
    pub color: String,
    pub join: Option<fc::JoinLink>,
    /// A dated task of the notebook (not an event).
    pub task: bool,
    /// Already over (today only): drawn dimmed.
    pub past: bool,
}

/// What Home needs from the calendar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HomeCal {
    pub agenda: Vec<AgendaRow>,
    /// Days (1-31) of the shown month with events.
    pub event_days: Vec<u32>,
}

/// Ids of the calendars and subscriptions the user hid.
pub fn hidden_groups(d: &CalData) -> HashSet<String> {
    d.calendars.iter().filter(|c| !c.visible).map(|c| c.id.clone()).chain(d.sources.iter().filter(|s| !s.visible).map(|s| s.id.clone())).collect()
}

fn shown(i: &CalItem, hidden: &HashSet<String>) -> bool {
    !hidden.contains(&i.group)
}

/// The agenda: today and tomorrow; when both are empty, the first days with something in the next
/// [`LOOKAHEAD_DAYS`]. Events of visible calendars plus open tasks that have a time of day.
pub fn pick_agenda(items: &[CalItem], hidden: &HashSet<String>, today: i64, now_min: u32) -> Vec<AgendaRow> {
    let now = Wall::new(today, now_min);
    let mut rows: Vec<AgendaRow> = items
        .iter()
        .filter(|i| shown(i, hidden))
        // A task counts when it has an hour (the Tasks card already lists the rest) and is still open.
        .filter(|i| if i.is_task() { !i.all_day && !i.done && !i.overdue } else { true })
        .filter_map(|i| {
            let (a, b) = i.days();
            if b < today || a >= today + LOOKAHEAD_DAYS {
                return None;
            }
            let day = a.max(today);
            let timed = !i.all_day && !(i.is_task() && i.end.minutes_since(i.start) == 0);
            Some(AgendaRow {
                key: i.key.clone(),
                day,
                start_min: timed.then_some(if i.start.day < day { 0 } else { i.start.min }),
                end_min: (timed && i.end.day == day).then_some(i.end.min),
                title: i.title.clone(),
                place: i.location.clone(),
                color: i.color.clone(),
                join: i.join.clone(),
                task: i.is_task(),
                past: timed && day == today && i.end <= now,
            })
        })
        .collect();
    rows.sort_by(|a, b| {
        // Whole-day items first within a day, then by start time, then title.
        (a.day, a.start_min.is_some(), a.start_min, a.title.to_lowercase()).cmp(&(b.day, b.start_min.is_some(), b.start_min, b.title.to_lowercase()))
    });
    let near: Vec<AgendaRow> = rows.iter().filter(|r| r.day <= today + 1).cloned().collect();
    let mut out = if near.is_empty() {
        let mut days: Vec<i64> = rows.iter().map(|r| r.day).collect();
        days.dedup();
        days.truncate(FALLBACK_DAYS);
        rows.into_iter().filter(|r| days.contains(&r.day)).collect()
    } else {
        near
    };
    out.truncate(AGENDA_ROWS);
    out
}

/// Days of `year`-`month` (1-31) on which an event of a visible calendar falls (tasks are not events).
pub fn month_event_days(items: &[CalItem], hidden: &HashSet<String>, year: i32, month: u32) -> Vec<u32> {
    let first = fc::date::days_from_civil(i64::from(year), i64::from(month), 1);
    let n = i64::from(crate::clock::days_in_month(year, month));
    let mut days: Vec<u32> = Vec::new();
    for i in items.iter().filter(|i| !i.is_task() && shown(i, hidden)) {
        let (a, b) = i.days();
        for d in a.max(first)..=b.min(first + n - 1) {
            days.push((d - first) as u32 + 1);
        }
    }
    days.sort_unstable();
    days.dedup();
    days
}

/// Read what Home shows from the calendar. `year`/`month` is the month of Home's minicalendar.
pub fn load(store: &Store, clock: &Clock, year: i32, month: u32) -> Result<HomeCal> {
    let today = clock.today();
    let first = fc::date::days_from_civil(i64::from(year), i64::from(month), 1);
    let n = i64::from(crate::clock::days_in_month(year, month));
    let from = first.min(today);
    let to = (first + n).max(today + LOOKAHEAD_DAYS + 1);
    let data = cal_data::load_store(store, from, to, clock, &cal_data::offset_at)?;
    let mut hidden = hidden_groups(&data);
    // What others show is in the calendar: Home is this person's.
    hidden.extend(data.sources.iter().filter(|s| s.provider == folio_store::CAL_JOINT).map(|s| s.id.clone()));
    let now_min = ((clock.now_ms + clock.offset_ms).rem_euclid(86_400_000) / 60_000) as u32;
    Ok(HomeCal {
        agenda: pick_agenda(&data.items, &hidden, today, now_min),
        event_days: month_event_days(&data.items, &hidden, year, month),
    })
}

// ------------------------------------------------------------------------------------------ search

/// Events shown by the search palette.
pub const MAX_EVENT_HITS: usize = 6;

/// An event that matched the search, at the occurrence worth opening.
#[derive(Clone, Debug, PartialEq)]
pub struct EventHit {
    pub key: String,
    /// Day the calendar opens on.
    pub day: i64,
    pub title: String,
    pub place: String,
    pub color: String,
    pub start: Wall,
    pub all_day: bool,
}

/// Whether every word of `query` (folded) is in one of the `texts` (title, place, notes).
pub fn matches(query: &str, texts: &[&str]) -> bool {
    let q = crate::graph_model::fold(query.trim());
    if q.is_empty() {
        return false;
    }
    let hay = crate::graph_model::fold(&texts.join(" "));
    q.split_whitespace().all(|w| hay.contains(w))
}

/// Events of visible calendars (own, subscriptions, accounts) whose title, place or notes match `query`:
/// the next occurrence of each (the last one when a series is over), upcoming first, at most
/// `limit`. Reads the whole cache; run it off the UI thread.
pub fn search_events(store: &Store, query: &str, clock: &Clock, offset: &dyn Fn(i64) -> i64, limit: usize) -> Result<Vec<EventHit>> {
    if query.trim().is_empty() {
        return Ok(Vec::new());
    }
    let today = clock.today();
    let calendars = store.cal_calendars()?;
    let sources = store.cal_sources()?;
    let cal: HashMap<&str, &fc::Calendar> = calendars.iter().filter(|c| c.visible).map(|c| (c.id.as_str(), c)).collect();
    let src: HashMap<&str, &fc::Source> = sources.iter().filter(|s| s.visible).map(|s| (s.id.as_str(), s)).collect();
    let (from, to) = (today - 366, today + 731);
    let mut found: Vec<CalItem> = Vec::new();
    let mut pick = |items: Vec<CalItem>| {
        // The next occurrence that has not started its day yet, else the latest one.
        if let Some(it) = items.iter().find(|i| i.days().1 >= today).or(items.last()) {
            found.push(it.clone());
        }
    };
    for e in store.cal_all_events()? {
        let Some(c) = cal.get(e.calendar_id.as_str()) else { continue };
        if !matches(query, &[&e.data.title, &e.data.location, &e.data.notes]) {
            continue;
        }
        pick(m::occurrence_items(Origin::Event, &e.id, &e.calendar_id, &c.color, &e.data, fc::ItemKind::Event, true, &fc::SyncStatus::Synced, from, to, offset));
    }
    for (sid, it) in store.cal_source_items_all()? {
        let Some(s) = src.get(sid.as_str()) else { continue };
        if !matches(query, &[&it.data.title, &it.data.location, &it.data.notes]) {
            continue;
        }
        pick(m::occurrence_items(Origin::External, &it.external_id, &sid, &s.color, &it.data, it.kind, crate::cal_sync::may_edit(&it), &it.sync, from, to, offset));
    }
    found.sort_by(|a, b| {
        let (ua, ub) = (a.days().1 >= today, b.days().1 >= today);
        // Upcoming ones by date ascending; past ones, the most recent first.
        ub.cmp(&ua).then_with(|| if ua { a.start.cmp(&b.start) } else { b.start.cmp(&a.start) }).then_with(|| a.title.cmp(&b.title))
    });
    found.truncate(limit);
    Ok(found
        .into_iter()
        .map(|i| EventHit { key: i.key, day: i.start.day, title: i.title, place: i.location, color: i.color, start: i.start, all_day: i.all_day })
        .collect())
}

/// «lun 14 dic · 10:00» (or «lun 14 dic» for an all-day event; the year when it is not this one).
pub fn hit_when(h: &EventHit, this_year: i64) -> String {
    let (y, mo, d) = fc::date::civil_from_days(h.day);
    let wd = crate::clock::weekday_names_short()[crate::clock::weekday(h.day)];
    let mut s = folio_i18n::tr!("cal-clock-day-short", weekday = wd, day = d, month = crate::clock::month_names_short()[mo as usize - 1]);
    if y != this_year {
        s.push_str(&format!(" {y}"));
    }
    if !h.all_day {
        s.push_str(&format!(" · {}", m::hm(h.start.min)));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::calendar::{Calendar, ItemData, ItemKind, OwnEvent, SyncStatus, When};
    use folio_store::{StoreOptions, Synchronous};

    const TODAY: i64 = 20_800;

    fn ev(id: &str, group: &str, title: &str, start: Wall, mins: i64) -> CalItem {
        let data = ItemData::new(title, When::Floating(start), Some(When::Floating(start.plus_minutes(mins))));
        m::occurrence_items(Origin::Event, id, group, "info", &data, ItemKind::Event, true, &SyncStatus::Synced, start.day, start.day + 1, &|_| 0).remove(0)
    }

    fn all_day(id: &str, title: &str, day: i64, days: i64) -> CalItem {
        let data = ItemData::new(title, When::Date(day), Some(When::Date(day + days)));
        m::occurrence_items(Origin::Event, id, "cal", "info", &data, ItemKind::Event, true, &SyncStatus::Synced, day, day + days, &|_| 0).remove(0)
    }

    fn none() -> HashSet<String> {
        HashSet::new()
    }

    #[test]
    fn today_and_tomorrow_in_order_and_far_ones_left_out() {
        let items = vec![
            ev("c", "cal", "Tarde", Wall::new(TODAY, 900), 60),
            ev("a", "cal", "Mañana temprano", Wall::new(TODAY + 1, 480), 30),
            ev("b", "cal", "Mediodía", Wall::new(TODAY, 720), 60),
            ev("d", "cal", "Lejano", Wall::new(TODAY + 5, 600), 60),
            all_day("e", "Cumple", TODAY, 1),
        ];
        let rows = pick_agenda(&items, &none(), TODAY, 600);
        let t: Vec<&str> = rows.iter().map(|r| r.title.as_str()).collect();
        // whole-day first, then by time, then tomorrow; the event 5 days away is not shown
        assert_eq!(t, ["Cumple", "Mediodía", "Tarde", "Mañana temprano"]);
        assert_eq!(rows[1].start_min, Some(720));
        assert_eq!(rows[0].start_min, None);
    }

    #[test]
    fn empty_today_and_tomorrow_fall_back_to_the_next_days_with_events() {
        let items = vec![
            ev("a", "cal", "Uno", Wall::new(TODAY + 3, 600), 60),
            ev("b", "cal", "Dos", Wall::new(TODAY + 3, 700), 60),
            ev("c", "cal", "Tres", Wall::new(TODAY + 6, 600), 60),
            ev("d", "cal", "Cuatro", Wall::new(TODAY + 8, 600), 60),
            ev("e", "cal", "Cinco", Wall::new(TODAY + 9, 600), 60),
            ev("f", "cal", "Fuera", Wall::new(TODAY + 30, 600), 60),
        ];
        let rows = pick_agenda(&items, &none(), TODAY, 600);
        let t: Vec<&str> = rows.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(t, ["Uno", "Dos", "Tres", "Cuatro"]);
        assert!(pick_agenda(&items[5..], &none(), TODAY, 600).is_empty());
    }

    #[test]
    fn hidden_calendars_and_past_events_are_handled() {
        let items = vec![ev("a", "oculto", "No", Wall::new(TODAY, 600), 60), ev("b", "cal", "Pasado", Wall::new(TODAY, 480), 60)];
        let hidden: HashSet<String> = ["oculto".to_string()].into();
        let rows = pick_agenda(&items, &hidden, TODAY, 12 * 60);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].past);
        assert!(!pick_agenda(&items, &hidden, TODAY, 8 * 60 + 30)[0].past);
    }

    #[test]
    fn a_multi_day_event_in_progress_is_listed_once_under_today() {
        let items = vec![all_day("a", "Congreso", TODAY - 1, 4)];
        let rows = pick_agenda(&items, &none(), TODAY, 600);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].day, TODAY);
    }

    #[test]
    fn only_open_tasks_with_a_time_are_listed() {
        let mk = |due: &str, done: bool| folio_store::TaskItem {
            block_id: format!("b{due}{done}"),
            page_id: "p".into(),
            page_title: "Página".into(),
            kind: folio_store::TaskKind::Task,
            text: "Llamar".into(),
            done,
            due: Some(due.into()),
            priority: None,
            raw: Some(format!(r#"{{"dueDate":"{due}"}}"#)),
            tags: vec![],
            assignee: None,
        };
        let day = fc::date::iso(TODAY);
        let timed = m::task_item(&mk(&format!("{day}T10:00"), false), TODAY).unwrap();
        let untimed = m::task_item(&mk(&day, false), TODAY).unwrap();
        let done = m::task_item(&mk(&format!("{day}T11:00"), true), TODAY).unwrap();
        let rows = pick_agenda(&[timed, untimed, done], &none(), TODAY, 600);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].task);
        assert_eq!(rows[0].start_min, Some(600));
    }

    #[test]
    fn month_days_count_events_not_tasks_and_skip_hidden() {
        let first = fc::date::days_from_civil(2026, 12, 1);
        let items = vec![
            ev("a", "cal", "A", Wall::new(first + 4, 600), 60),
            ev("b", "cal", "B", Wall::new(first + 4, 900), 60),
            ev("c", "oculto", "C", Wall::new(first + 9, 600), 60),
            all_day("d", "Viaje", first + 29, 4),
            ev("e", "cal", "Otro mes", Wall::new(first + 40, 600), 60),
        ];
        let hidden: HashSet<String> = ["oculto".to_string()].into();
        // the trip spans 30 Dec to 2 Jan: only 30 and 31 are in December
        assert_eq!(month_event_days(&items, &hidden, 2026, 12), vec![5, 30, 31]);
    }

    #[test]
    fn search_matches_every_word_ignoring_case_and_accents() {
        assert!(matches("reunion", &["Reunión de equipo", ""]));
        assert!(matches("EQUIPO reunión", &["Reunión de equipo", ""]));
        assert!(matches("sala 3", &["Revisión", "Sala 3, planta 2"]));
        assert!(!matches("equipo cena", &["Reunión de equipo", ""]));
        assert!(!matches("  ", &["Reunión", ""]));
    }

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::create(dir.path().join("t.db"), StoreOptions { synchronous: Synchronous::Off, ..Default::default() }).unwrap();
        (dir, s)
    }

    #[test]
    fn search_events_reads_own_events_and_sources_and_respects_visibility() {
        let (_dir, mut s) = store();
        s.cal_put_calendar(&Calendar { id: "cal".into(), name: "Personal".into(), color: "info".into(), visible: true, sort: 0 }).unwrap();
        s.cal_put_calendar(&Calendar { id: "off".into(), name: "Oculto".into(), color: "warning".into(), visible: false, sort: 1 }).unwrap();
        let put = |s: &mut Store, id: &str, cal: &str, title: &str, day: i64| {
            let data = ItemData::new(title, When::Floating(Wall::new(day, 600)), Some(When::Floating(Wall::new(day, 660))));
            s.cal_put_event(&OwnEvent { id: id.into(), calendar_id: cal.into(), data }).unwrap();
        };
        put(&mut s, "e1", "cal", "Cena de Navidad", TODAY + 10);
        put(&mut s, "e2", "cal", "Cena pasada", TODAY - 20);
        put(&mut s, "e3", "cal", "Cena otra", TODAY + 2);
        put(&mut s, "e4", "off", "Cena escondida", TODAY + 1);
        put(&mut s, "e5", "cal", "Dentista", TODAY + 1);
        let clock = Clock { now_ms: TODAY * 86_400_000 + 3_600_000, offset_ms: 0 };
        let hits = search_events(&s, "cena", &clock, &|_| 0, 10).unwrap();
        let t: Vec<&str> = hits.iter().map(|h| h.title.as_str()).collect();
        // upcoming first by date, then the past one; the hidden calendar and other titles are out
        assert_eq!(t, ["Cena otra", "Cena de Navidad", "Cena pasada"]);
        assert_eq!(hits[0].day, TODAY + 2);
        assert!(hits[0].key.starts_with("ev:cal:e3:"));
        assert_eq!(search_events(&s, "cena", &clock, &|_| 0, 2).unwrap().len(), 2);
        assert!(search_events(&s, "zzz", &clock, &|_| 0, 10).unwrap().is_empty());
        assert!(search_events(&s, " ", &clock, &|_| 0, 10).unwrap().is_empty());
        let w = hit_when(&hits[0], 2026);
        assert!(w.ends_with("· 10:00"), "{w}");
    }
}
