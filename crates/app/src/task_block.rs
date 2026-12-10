//! The rich `task` block: its stored JSON (`FolioTaskData`, schema v4 of the old app) read into
//! plain data for drawing, and the edits the page makes to it.
//!
//! Every edit works on the stored JSON object itself (keys keep their order, fields this app does
//! not know are left alone), so a block that was not touched is never rewritten and one that was
//! keeps everything the old app, the Tasks screen and the v1 export read. Pure logic, no GPUI.

use folio_store::TaskPriority;
use folio_store::queries::{days_from_civil, iso_date, normalize_due};
use serde_json::{Map, Value};

use crate::clock::{days_in_month, parse_iso, weekday};

/// `status` of a task (the three values the old app accepts).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Todo,
    InProgress,
    Done,
}

impl Status {
    pub fn parse(s: &str) -> Self {
        match s {
            "in_progress" => Status::InProgress,
            "done" => Status::Done,
            _ => Status::Todo,
        }
    }

    pub fn stored(self) -> &'static str {
        match self {
            Status::Todo => "todo",
            Status::InProgress => "in_progress",
            Status::Done => "done",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Status::Todo => "Por hacer",
            Status::InProgress => "En curso",
            Status::Done => "Hecha",
        }
    }
}

/// One entry of the `subtasks` array.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subtask {
    pub title: String,
    pub done: bool,
}

/// What a task block holds, as far as drawing it goes.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskData {
    pub title: String,
    pub status: Status,
    pub priority: Option<TaskPriority>,
    /// `dueDate` as stored (`YYYY-MM-DD`, or with a `T` time part).
    pub due: Option<String>,
    pub tags: Vec<String>,
    pub assignee: Option<String>,
    /// `recurrence` (`daily`, `weekly`, `monthly`, `yearly`) or a `recurringRule` was stored.
    pub recurrence: Option<String>,
    pub reminder: bool,
    pub blocked: bool,
    pub subtasks: Vec<Subtask>,
    /// `columnId`: the Kanban column the card sits in (see `kanban.rs`).
    pub column: Option<String>,
}

impl TaskData {
    pub fn done(&self) -> bool {
        self.status == Status::Done
    }

    /// The date part of `due` (`YYYY-MM-DD`), when it is a valid one.
    pub fn due_date(&self) -> Option<String> {
        self.due.as_deref().and_then(normalize_due)
    }

    /// Anything for the meta row besides the title?
    pub fn has_meta(&self) -> bool {
        self.due_date().is_some()
            || self.priority.is_some()
            || self.status != Status::Todo
            || !self.tags.is_empty()
            || self.assignee.is_some()
            || self.recurrence.is_some()
            || self.reminder
            || self.blocked
            || !self.subtasks.is_empty()
    }
}

fn parse_object(raw: &str) -> Option<Map<String, Value>> {
    if raw.trim().is_empty() {
        return Some(Map::new());
    }
    match serde_json::from_str::<Value>(raw).ok()? {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

fn str_of<'a>(m: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    m.get(k).and_then(Value::as_str)
}

/// Read a task block's `text`. An empty text is a new task (like the old app's `defaults`);
/// text that is not a JSON object is `None` (the block then shows a notice and keeps the text).
pub fn parse(raw: &str) -> Option<TaskData> {
    let m = parse_object(raw)?;
    let subtasks = m
        .get("subtasks")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_object)
                .filter_map(|s| {
                    let title = str_of(s, "title").unwrap_or("").trim().to_string();
                    let id = str_of(s, "id").unwrap_or("").trim();
                    if id.is_empty() && title.is_empty() {
                        return None;
                    }
                    // `done` is the v1 spelling of status.
                    let done = match str_of(s, "status") {
                        Some(st) => st == "done",
                        None => s.get("done").and_then(Value::as_bool) == Some(true),
                    };
                    Some(Subtask { title, done })
                })
                .collect()
        })
        .unwrap_or_default();
    let tags = m
        .get("tags")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect())
        .unwrap_or_default();
    let recurrence = str_of(&m, "recurrence")
        .map(str::trim)
        .filter(|r| matches!(*r, "daily" | "weekly" | "monthly" | "yearly"))
        .map(str::to_string)
        .or_else(|| str_of(&m, "recurringRule").map(str::trim).filter(|r| !r.is_empty()).map(|_| "rule".to_string()));
    Some(TaskData {
        title: str_of(&m, "title").unwrap_or("").to_string(),
        status: Status::parse(str_of(&m, "status").unwrap_or("todo")),
        priority: str_of(&m, "priority").and_then(TaskPriority::parse),
        due: str_of(&m, "dueDate").map(str::trim).filter(|d| !d.is_empty()).map(str::to_string),
        tags,
        assignee: str_of(&m, "assignee").map(str::trim).filter(|a| !a.is_empty()).map(str::to_string),
        recurrence,
        reminder: m.get("reminderEnabled").and_then(Value::as_bool) == Some(true),
        blocked: m.get("blocked").and_then(Value::as_bool) == Some(true),
        subtasks,
        column: str_of(&m, "columnId").map(str::trim).filter(|c| !c.is_empty()).map(str::to_string),
    })
}

/// A change to a task.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Title(String),
    Status(Status),
    /// `None` removes the priority.
    Priority(Option<&'static str>),
    /// `None` removes the due date; the value is a `YYYY-MM-DD` date (a stored time is kept).
    Due(Option<String>),
    /// Flip subtask `n`.
    Subtask(usize),
    /// Put the task in Kanban column `id` (`columnId`); `status` is written too when given
    /// (the three default columns carry their status, custom ones leave it alone).
    Column { id: String, status: Option<Status> },
    /// `None` removes the assignee.
    Assignee(Option<String>),
    TagAdd(String),
    TagRemove(String),
    Blocked(bool),
    Reminder(bool),
    /// `daily`, `weekly`, `monthly`, `yearly`; `None` removes it (a stored `recurringRule` is kept).
    Recurrence(Option<&'static str>),
}

/// The default Kanban columns, in either spelling (`todo` as the old app writes them, `col_todo`
/// as its other code paths and the stress vault do): `(status, plain id, prefixed id)`.
const DEFAULT_COLUMNS: [(Status, &str, &str); 3] =
    [(Status::Todo, "todo", "col_todo"), (Status::InProgress, "in_progress", "col_doing"), (Status::Done, "done", "col_done")];

/// The status a default column id stands for (`None` for a custom column).
pub fn column_status(id: &str) -> Option<Status> {
    DEFAULT_COLUMNS.iter().find(|(_, a, b)| *a == id || *b == id).map(|(s, _, _)| *s)
}

/// A default Kanban column follows the status; custom columns are left alone. The spelling of
/// the stored id is kept.
fn column_for(current: &str, status: Status) -> Option<&'static str> {
    column_status(current)?;
    let prefixed = DEFAULT_COLUMNS.iter().any(|(_, _, b)| *b == current);
    DEFAULT_COLUMNS.iter().find(|(s, _, _)| *s == status).map(|(_, a, b)| if prefixed { *b } else { *a })
}

/// The task text with `edit` applied, or `None` when the text is not a task object.
/// A new task (empty text) gets the old app's minimal shape (`v`, `title`, `status`).
pub fn apply(raw: &str, edit: &Edit) -> Option<String> {
    let mut m = parse_object(raw)?;
    if raw.trim().is_empty() {
        m.insert("v".into(), Value::from(4));
        m.insert("title".into(), Value::from(""));
        m.insert("status".into(), Value::from("todo"));
    }
    match edit {
        Edit::Title(t) => {
            m.insert("title".into(), Value::from(t.as_str()));
        }
        Edit::Status(s) => {
            m.insert("status".into(), Value::from(s.stored()));
            if let Some(col) = str_of(&m, "columnId").and_then(|c| column_for(c, *s)) {
                m.insert("columnId".into(), Value::from(col));
            }
        }
        Edit::Priority(p) => match p {
            Some(p) => {
                m.insert("priority".into(), Value::from(*p));
            }
            None => {
                m.shift_remove("priority");
            }
        },
        Edit::Due(d) => match d {
            Some(d) => {
                // Keep the time of day the task had, as the old picker lets one be set.
                let time = str_of(&m, "dueDate").and_then(|old| old.get(10..)).filter(|t| t.starts_with('T')).unwrap_or("");
                m.insert("dueDate".into(), Value::from(format!("{d}{time}")));
            }
            None => {
                m.shift_remove("dueDate");
            }
        },
        Edit::Subtask(n) => {
            let subs = m.get_mut("subtasks")?.as_array_mut()?;
            let s = subs.get_mut(*n)?.as_object_mut()?;
            let done = match str_of(s, "status") {
                Some(st) => st == "done",
                None => s.get("done").and_then(Value::as_bool) == Some(true),
            };
            s.insert("status".into(), Value::from(if done { "todo" } else { "done" }));
        }
        Edit::Column { id, status } => {
            m.insert("columnId".into(), Value::from(id.as_str()));
            if let Some(s) = status {
                m.insert("status".into(), Value::from(s.stored()));
            }
        }
        Edit::Assignee(a) => match a {
            Some(a) => {
                m.insert("assignee".into(), Value::from(a.as_str()));
            }
            None => {
                m.shift_remove("assignee");
            }
        },
        Edit::TagAdd(tag) => {
            let tags = m.entry("tags").or_insert_with(|| Value::Array(Vec::new()));
            let arr = tags.as_array_mut()?;
            if !arr.iter().any(|t| t.as_str().map(str::trim) == Some(tag.as_str())) {
                arr.push(Value::from(tag.as_str()));
            }
        }
        Edit::TagRemove(tag) => {
            if let Some(arr) = m.get_mut("tags").and_then(Value::as_array_mut) {
                arr.retain(|t| t.as_str().map(str::trim) != Some(tag.as_str()));
            }
        }
        Edit::Blocked(on) => {
            if *on {
                m.insert("blocked".into(), Value::Bool(true));
            } else {
                m.shift_remove("blocked");
            }
        }
        Edit::Reminder(on) => {
            if *on {
                m.insert("reminderEnabled".into(), Value::Bool(true));
            } else {
                m.shift_remove("reminderEnabled");
            }
        }
        Edit::Recurrence(r) => match r {
            Some(r) => {
                m.insert("recurrence".into(), Value::from(*r));
            }
            None => {
                m.shift_remove("recurrence");
            }
        },
    }
    serde_json::to_string(&Value::Object(m)).ok()
}

/// Toggle done: `todo` <-> `done` (a task in progress becomes done).
pub fn toggled(raw: &str) -> Option<String> {
    let done = parse(raw)?.done();
    apply(raw, &Edit::Status(if done { Status::Todo } else { Status::Done }))
}

// ------------------------------------------------------------------ dates

/// Spanish label of a priority.
pub fn priority_label(p: TaskPriority) -> &'static str {
    match p {
        TaskPriority::Highest => "Máxima",
        TaskPriority::High => "Alta",
        TaskPriority::Medium => "Media",
        TaskPriority::Low => "Baja",
        TaskPriority::Lowest => "Mínima",
    }
}

/// The three values the old block menu offers.
pub const PRIORITY_CHOICES: [(&str, &str); 3] = [("low", "Baja"), ("medium", "Media"), ("high", "Alta")];

/// `today` (a day count) plus `n` days as `YYYY-MM-DD`.
pub fn iso_in(today: i64, n: i64) -> String {
    iso_date(today + n)
}

/// The Monday after `today` ("próxima semana").
pub fn next_week(today: i64) -> String {
    iso_date(today + 7 - weekday(today) as i64)
}

/// A date typed by the user: `YYYY-MM-DD`, `d/m`, `d/m/yyyy`, `d-m-yyyy`, `hoy`, `mañana`,
/// `pasado mañana`, `+n` (days). `None` when it is not a real date.
pub fn parse_date_input(input: &str, today: i64) -> Option<String> {
    let s = crate::slash::fold(input.trim());
    match s.as_str() {
        "hoy" => return Some(iso_in(today, 0)),
        "manana" => return Some(iso_in(today, 1)),
        "pasado manana" => return Some(iso_in(today, 2)),
        _ => {}
    }
    if let Some(n) = s.strip_prefix('+').and_then(|n| n.trim().parse::<i64>().ok()) {
        return (0..=3650).contains(&n).then(|| iso_in(today, n));
    }
    let parts: Vec<&str> = s.split(['/', '-', '.']).collect();
    let num = |p: &str| p.trim().parse::<i64>().ok();
    let (y, m, d) = match parts.as_slice() {
        [a, b, c] if a.len() == 4 => (num(a)?, num(b)?, num(c)?),
        [a, b, c] => {
            let y = num(c)?;
            (if c.len() <= 2 { 2000 + y } else { y }, num(b)?, num(a)?)
        }
        [a, b] => {
            let year = folio_store::queries::civil_from_days(today).0;
            (year, num(b)?, num(a)?)
        }
        _ => return None,
    };
    if !(1900..=2200).contains(&y) || !(1..=12).contains(&m) || d < 1 || d > days_in_month(y as i32, m as u32) as i64 {
        return None;
    }
    let day = days_from_civil(y, m, d);
    parse_iso(&iso_date(day)).map(|_| iso_date(day))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAW: &str = r#"{"v":4,"title":"Hacer **algo**","status":"in_progress","columnId":"col_doing","priority":"high","dueDate":"2026-03-05T10:30","tags":["a","b"],"assignee":" ana ","recurrence":"weekly","reminderEnabled":true,"subtasks":[{"id":"s1","title":"uno","status":"done"},{"id":"s2","title":"dos"},{"title":"tres","done":true}],"futureField":{"x":[1,2]}}"#;

    #[test]
    fn reads_the_stored_shape() {
        let t = parse(RAW).unwrap();
        assert_eq!(t.title, "Hacer **algo**");
        assert_eq!(t.status, Status::InProgress);
        assert_eq!(t.priority, Some(TaskPriority::High));
        assert_eq!(t.due.as_deref(), Some("2026-03-05T10:30"));
        assert_eq!(t.due_date().as_deref(), Some("2026-03-05"));
        assert_eq!(t.tags, ["a", "b"]);
        assert_eq!(t.assignee.as_deref(), Some("ana"));
        assert_eq!(t.recurrence.as_deref(), Some("weekly"));
        assert!(t.reminder && !t.blocked);
        let subs: Vec<_> = t.subtasks.iter().map(|s| (s.title.as_str(), s.done)).collect();
        assert_eq!(subs, [("uno", true), ("dos", false), ("tres", true)]);
        assert!(t.has_meta());
    }

    #[test]
    fn odd_data_is_tolerated() {
        assert!(parse("not json").is_none());
        assert!(parse("[1]").is_none());
        let t = parse("").unwrap();
        assert_eq!((t.title.as_str(), t.status, t.has_meta()), ("", Status::Todo, false));
        let t = parse(r#"{"title":"x","status":"weird","priority":"zzz","dueDate":"someday","recurringRule":"FREQ=DAILY"}"#).unwrap();
        assert_eq!((t.status, t.priority, t.due_date()), (Status::Todo, None, None));
        assert_eq!(t.recurrence.as_deref(), Some("rule"));
    }

    #[test]
    fn edits_keep_every_other_field_and_their_order() {
        let out = apply(RAW, &Edit::Priority(Some("low"))).unwrap();
        let (a, b): (Value, Value) = (serde_json::from_str(RAW).unwrap(), serde_json::from_str(&out).unwrap());
        assert_eq!(b["priority"], "low");
        assert_eq!(b["futureField"], a["futureField"]);
        let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(keys(&a), keys(&b));
        // Removing and re-adding a field only moves that field.
        let gone = apply(RAW, &Edit::Priority(None)).unwrap();
        assert!(!gone.contains("priority"));
        assert!(gone.contains(r#""futureField":{"x":[1,2]}"#));
    }

    #[test]
    fn done_follows_default_columns_only() {
        let out = apply(RAW, &Edit::Status(Status::Done)).unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!((v["status"].as_str(), v["columnId"].as_str()), (Some("done"), Some("col_done")));
        // The old app's own spelling of the default columns is kept too.
        let plain = apply(r#"{"title":"x","status":"todo","columnId":"todo"}"#, &Edit::Status(Status::InProgress)).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&plain).unwrap()["columnId"], "in_progress");
        let custom = apply(r#"{"title":"x","status":"todo","columnId":"mine"}"#, &Edit::Status(Status::Done)).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&custom).unwrap()["columnId"], "mine");
        // Same result as the Tasks screen's own rewrite for the two plain states.
        for done in [true, false] {
            let a = crate::screens::task_json_with_status(RAW, done).unwrap();
            let b = apply(RAW, &Edit::Status(if done { Status::Done } else { Status::Todo })).unwrap();
            assert_eq!(a, b);
        }
        assert_eq!(toggled(RAW).map(|t| parse(&t).unwrap().status), Some(Status::Done));
        assert_eq!(toggled(&toggled(RAW).unwrap()).map(|t| parse(&t).unwrap().status), Some(Status::Todo));
    }

    #[test]
    fn due_keeps_the_time_and_can_be_removed() {
        let out = apply(RAW, &Edit::Due(Some("2026-04-01".into()))).unwrap();
        assert_eq!(parse(&out).unwrap().due.as_deref(), Some("2026-04-01T10:30"));
        let plain = apply(r#"{"title":"x","status":"todo"}"#, &Edit::Due(Some("2026-04-01".into()))).unwrap();
        assert_eq!(parse(&plain).unwrap().due.as_deref(), Some("2026-04-01"));
        assert!(!apply(RAW, &Edit::Due(None)).unwrap().contains("dueDate"));
    }

    #[test]
    fn subtasks_toggle_with_both_spellings() {
        let out = apply(RAW, &Edit::Subtask(1)).unwrap();
        assert_eq!(parse(&out).unwrap().subtasks.iter().map(|s| s.done).collect::<Vec<_>>(), [true, true, true]);
        let out = apply(&out, &Edit::Subtask(2)).unwrap(); // v1 `done: true` becomes status todo
        assert_eq!(parse(&out).unwrap().subtasks[2].done, false);
        assert!(apply(RAW, &Edit::Subtask(9)).is_none());
    }

    #[test]
    fn a_new_task_gets_the_minimal_old_shape() {
        let out = apply("", &Edit::Title("Comprar pan".into())).unwrap();
        assert_eq!(out, r#"{"v":4,"title":"Comprar pan","status":"todo"}"#);
        assert!(apply("not json", &Edit::Title("x".into())).is_none());
    }

    #[test]
    fn typed_dates() {
        let today = days_from_civil(2026, 12, 10); // a Thursday
        let p = |s: &str| parse_date_input(s, today);
        assert_eq!(p("hoy").as_deref(), Some("2026-12-10"));
        assert_eq!(p("Mañana").as_deref(), Some("2026-12-11"));
        assert_eq!(p("pasado mañana").as_deref(), Some("2026-12-12"));
        assert_eq!(p("+3").as_deref(), Some("2026-12-13"));
        assert_eq!(p("2027-01-05").as_deref(), Some("2027-01-05"));
        assert_eq!(p("24/12").as_deref(), Some("2026-12-24"));
        assert_eq!(p("5-3-2027").as_deref(), Some("2027-03-05"));
        assert_eq!(p("5/3/27").as_deref(), Some("2027-03-05"));
        assert_eq!(p("31/2"), None);
        assert_eq!(p("2026-13-01"), None);
        assert_eq!(p("la semana que viene"), None);
        assert_eq!(p(""), None);
        assert_eq!(next_week(today), "2026-12-14");
        assert_eq!(next_week(today + 4), "2026-12-21"); // Monday -> the Monday after
        assert_eq!(next_week(today + 3), "2026-12-14");
    }
}
