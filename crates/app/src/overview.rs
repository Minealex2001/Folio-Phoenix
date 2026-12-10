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

/// Notes shown in "Notas recientes".
pub const RECENT_NOTES: usize = 6;
/// Lines of "Actividad reciente".
pub const ACTIVITY_LINES: usize = 5;
/// Tasks shown in "Tareas de hoy".
pub const TODAY_TASKS: usize = 6;

/// What Home needs to know about the calendar it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HomeRequest {
    pub year: i32,
    pub month: u32,
    /// Local day (days since 1970-01-01) the user picked in the calendar.
    pub selected_day: Option<i64>,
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
    pub activity: Vec<Activity>,
    pub today_tasks: Vec<TaskItem>,
    /// True when `today_tasks` are tasks due today; false when none has a
    /// date for today and these are the open tasks of the latest edited pages.
    pub today_is_dated: bool,
    pub edited_today: i64,
    pub pages: i64,
}

#[derive(Clone, Debug, Default)]
pub struct Overview {
    pub open_tasks: i64,
    pub home: Option<HomeData>,
    pub tasks: Option<Vec<TaskItem>>,
}

/// Run the queries on `db`.
pub fn load(db: &Path, req: &Request) -> Result<Overview> {
    let s = open_reader(db)?;
    load_with(&s, req)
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
        d.pages = s.count_live_pages()?;
        d.activity = s.recent_activity(ACTIVITY_LINES)?;
        d.today_tasks = s.tasks(TaskFilter::DueToday, &today, Some(TODAY_TASKS))?;
        d.today_is_dated = !d.today_tasks.is_empty();
        if d.today_tasks.is_empty() {
            // Nothing is due today: the open tasks of the pages edited most recently.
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
        assert_eq!(only_count.open_tasks, 2);
        assert!(only_count.home.is_none() && only_count.tasks.is_none());

        let (y, m, _) = folio_store::queries::civil_from_days(clock.today());
        let req = Request { clock, home: Some(HomeRequest { year: y as i32, month: m, selected_day: Some(clock.today()) }), tasks: true };
        let all = load(&db, &req).unwrap();
        assert_eq!(all.tasks.as_ref().unwrap().len(), 2);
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
}
