//! What the Home and Tasks screens read from the notebook, gathered in one
//! background job (a fresh read connection, no UI types). The app asks for
//! exactly what is on screen: the sidebar counter is always refreshed, Home
//! data only while Home is shown, the full task list only while Tasks is shown.

use std::path::Path;

use anyhow::Result;
use folio_store::queries::days_from_civil;
use folio_store::{Activity, RecentPage, Store, TaskFilter, TaskItem};

use crate::clock::Clock;
use crate::opener::open_reader;

/// Key of the notebook's kv area holding the Tasks screen's board settings.
pub const TASKS_BOARD_KEY: &str = "ui.tasks_board";

/// Notes shown in "Notas recientes".
pub const RECENT_NOTES: usize = 6;
/// Lines of "Actividad reciente".
pub const ACTIVITY_LINES: usize = 5;
/// Tasks shown in "Tareas de hoy".
pub const TODAY_TASKS: usize = 6;
/// Days ahead that "Tareas de hoy" looks at (the old app's window).
pub const TODAY_WINDOW_DAYS: i64 = 14;

/// Open tasks that are overdue or due within the next `TODAY_WINDOW_DAYS` days, ordered by due
/// date (ties keep notebook order), at most `limit`. `today` is `YYYY-MM-DD`.
pub fn due_window(open: Vec<TaskItem>, today: &str, limit: usize) -> Vec<TaskItem> {
    let end = folio_store::queries::shift_date(today, TODAY_WINDOW_DAYS);
    let mut v: Vec<TaskItem> = open
        .into_iter()
        .filter(|t| TaskFilter::Overdue.matches(t, today) || t.due.as_deref().is_some_and(|d| d >= today && d <= end.as_str()))
        .collect();
    v.sort_by(|a, b| a.due.cmp(&b.due));
    v.truncate(limit);
    v
}

/// What Home needs to know about the calendar it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HomeRequest {
    pub year: i32,
    pub month: u32,
    /// Local day (days since 1970-01-01) the user picked in the calendar.
    pub selected_day: Option<i64>,
    /// The lists of blocks its parts show.
    pub lists: crate::home::more::Wanted,
}

#[derive(Clone, Debug)]
pub struct Request {
    pub clock: Clock,
    pub home: Option<HomeRequest>,
    pub tasks: bool,
}

#[derive(Clone, Debug, Default)]
pub struct HomeData {
    pub recent: Vec<RecentPage>,
    /// Pages edited on the selected calendar day.
    pub day_pages: Vec<RecentPage>,
    /// Days of the shown month (1-31) with edits.
    pub edit_days: Vec<u32>,
    /// Days of the shown month (1-31) with calendar events.
    pub event_days: Vec<u32>,
    /// «Próximos eventos»: today and tomorrow (or the next days with something).
    pub agenda: Vec<crate::cal_home::AgendaRow>,
    pub activity: Vec<Activity>,
    pub lists: crate::home::more::Lists,
    pub today_tasks: Vec<TaskItem>,
    /// True when `today_tasks` are overdue or due in the next 14 days; false when none has
    /// such a date and these are the open tasks of the latest edited pages.
    pub today_is_dated: bool,
    pub edited_today: i64,
    pub pages: i64,
    pub folders: i64,
    pub done_tasks: i64,
    /// Bytes of the notebook's file.
    pub size: u64,
    /// Meetings of the notebook (the "Reuniones" tile).
    pub meetings: i64,
}

#[derive(Clone, Debug, Default)]
pub struct Overview {
    pub open_tasks: i64,
    pub home: Option<HomeData>,
    pub tasks: Option<Vec<TaskItem>>,
    /// The Tasks screen's board settings (`kanban` config JSON), when it was asked for.
    pub tasks_board: Option<String>,
}

/// Run the queries on `db`.
pub fn load(db: &Path, req: &Request) -> Result<Overview> {
    let s = open_reader(db)?;
    let mut out = load_with(&s, req)?;
    if let Some(h) = &mut out.home {
        h.size = folio_store::fs::metadata(db).map(|m| m.len()).unwrap_or(0);
    }
    Ok(out)
}

pub fn load_with(s: &Store, req: &Request) -> Result<Overview> {
    let today = req.clock.today_iso();
    let mut out = Overview { open_tasks: s.count_tasks(TaskFilter::Open, &today)?, ..Default::default() };
    if let Some(h) = req.home {
        let mut d = HomeData { recent: s.recent_pages(RECENT_NOTES)?, ..Default::default() };
        let first = days_from_civil(h.year as i64, h.month as i64, 1);
        let n = crate::clock::days_in_month(h.year, h.month);
        d.edit_days = s
            .pages_edited_per_day(first, n, req.clock.offset_ms)?
            .into_iter()
            .map(|(day, _)| (day - first) as u32 + 1)
            .collect();
        if let Some(day) = h.selected_day {
            let (a, b) = req.clock.day_bounds(day);
            d.day_pages = s.pages_edited_between(a, b, 50)?;
        }
        let (a, b) = req.clock.day_bounds(req.clock.today());
        d.edited_today = s.count_pages_edited_between(a, b)?;
        d.folders = s.count_live_folders()?;
        d.pages = s.count_live_pages()? - d.folders;
        d.done_tasks = s.count_tasks(TaskFilter::Done, &today)?;
        d.meetings = s.count_meetings()?;
        // A calendar that cannot be read must not take the rest of Home down: the card just stays empty.
        if let Ok(c) = crate::cal_home::load(s, &req.clock, h.year, h.month) {
            d.agenda = c.agenda;
            d.event_days = c.event_days;
        }
        d.activity = s.recent_activity(ACTIVITY_LINES)?;
        d.lists = crate::home::more::load(s, h.lists, &today)?;
        d.today_tasks = due_window(s.tasks(TaskFilter::Open, &today, None)?, &today, TODAY_TASKS);
        d.today_is_dated = !d.today_tasks.is_empty();
        if d.today_tasks.is_empty() {
            // Nothing is due in the window: the open tasks of the pages edited most recently.
            for p in s.recent_pages(30)? {
                for t in s.tasks_in_page(&p.page_id, TaskFilter::Open, &today)? {
                    if d.today_tasks.len() < TODAY_TASKS {
                        d.today_tasks.push(t);
                    }
                }
                if d.today_tasks.len() >= TODAY_TASKS {
                    break;
                }
            }
        }
        out.home = Some(d);
    }
    if req.tasks {
        out.tasks = Some(s.tasks(TaskFilter::All, &today, None)?);
        out.tasks_board = s.kv_get(TASKS_BOARD_KEY)?.and_then(|b| String::from_utf8(b).ok());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::Block;
    use folio_store::{StoreOptions, Synchronous};
    use serde_json::{Map, json};

    fn todo(id: &str, text: &str, due: Option<&str>) -> Block {
        let mut extra = Map::new();
        if let Some(d) = due {
            extra.insert("dueDate".into(), json!(d));
        }
        Block { id: id.into(), kind: "todo".into(), text: text.into(), depth: 0, checked: Some(false), extra }
    }

    #[test]
    fn today_window_is_14_days_plus_overdue_by_due_date() {
        let item = |id: &str, due: Option<&str>| folio_store::TaskItem {
            block_id: id.into(),
            page_id: "p".into(),
            page_title: "P".into(),
            kind: folio_store::TaskKind::Task,
            text: id.into(),
            done: false,
            due: due.map(String::from),
            priority: None,
            raw: None,
            tags: vec![],
            assignee: None,
        };
        let v = due_window(
            vec![item("far", Some("2026-02-01")), item("soon", Some("2026-01-14")), item("late", Some("2025-12-30")), item("none", None), item("edge", Some("2026-01-15"))],
            "2026-01-01",
            6,
        );
        let ids: Vec<_> = v.iter().map(|x| x.block_id.as_str()).collect();
        assert_eq!(ids, ["late", "soon", "edge"]);
    }

    #[test]
    fn loads_what_is_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("n.db");
        let mut s = Store::create(&db, StoreOptions { synchronous: Synchronous::Off, ..Default::default() }).unwrap();
        let p = s.create_page(None, "Proyecto").unwrap();
        s.insert_block(&p.id, None, None, &todo("a", "sin fecha", None)).unwrap();
        s.insert_block(&p.id, None, None, &todo("b", "con fecha", Some("2026-12-10"))).unwrap();
        drop(s);
        let clock = Clock::now();
        let today = clock.today_iso();

        let only_count = load(&db, &Request { clock, home: None, tasks: false }).unwrap();
        // «sin fecha» is a plain checklist item: not a task.
        assert_eq!(only_count.open_tasks, 1);
        assert!(only_count.home.is_none() && only_count.tasks.is_none());

        let (y, m, _) = folio_store::queries::civil_from_days(clock.today());
        let req = Request { clock, home: Some(HomeRequest { year: y as i32, month: m, selected_day: Some(clock.today()), lists: Default::default() }), tasks: true };
        let all = load(&db, &req).unwrap();
        assert_eq!(all.tasks.as_ref().unwrap().len(), 1);
        let home = all.home.unwrap();
        assert_eq!(home.pages, 1);
        assert_eq!(home.recent.len(), 1);
        assert_eq!(home.edited_today, 1);
        assert_eq!(home.day_pages.len(), 1);
        let dom = (clock.today() - days_from_civil(y, m as i64, 1)) as u32 + 1;
        assert_eq!(home.edit_days, vec![dom]);
        // nothing is due today (the due date above is fixed): fall back to open tasks of recent pages
        assert!(!home.today_is_dated || today == "2026-12-10");
        assert!(!home.today_tasks.is_empty());
        assert!(!home.activity.is_empty());
    }

    #[test]
    fn home_carries_the_agenda_and_the_event_days() {
        use folio_core::calendar::{Calendar, ItemData, OwnEvent, Wall, When};
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("n.db");
        let mut s = Store::create(&db, StoreOptions { synchronous: Synchronous::Off, ..Default::default() }).unwrap();
        let clock = Clock::now();
        let today = clock.today();
        s.cal_put_calendar(&Calendar { id: "cal".into(), name: "Personal".into(), color: "info".into(), visible: true, sort: 0 }).unwrap();
        // A late event today (so it is still ahead whatever time the test runs) and another in 40 days.
        let data = ItemData::new("Cena", When::Floating(Wall::new(today, 23 * 60 + 30)), Some(When::Floating(Wall::new(today, 23 * 60 + 59))));
        s.cal_put_event(&OwnEvent { id: "e1".into(), calendar_id: "cal".into(), data }).unwrap();
        let far = ItemData::new("Lejano", When::Date(today + 40), Some(When::Date(today + 41)));
        s.cal_put_event(&OwnEvent { id: "e2".into(), calendar_id: "cal".into(), data: far }).unwrap();
        drop(s);
        let (y, m, _) = folio_store::queries::civil_from_days(today);
        let req = Request { clock, home: Some(HomeRequest { year: y as i32, month: m, selected_day: None, lists: Default::default() }), tasks: false };
        let home = load(&db, &req).unwrap().home.unwrap();
        assert_eq!(home.agenda.len(), 1);
        assert_eq!(home.agenda[0].title, "Cena");
        assert_eq!(home.agenda[0].start_min, Some(23 * 60 + 30));
        let dom = (today - days_from_civil(y, m as i64, 1)) as u32 + 1;
        assert!(home.event_days.contains(&dom));
    }
}
