//! The rich `task` block: its stored JSON (`FolioTaskData`, schema v4 of the old app) read into
//! plain data for drawing, and the edits the page makes to it.
//!
//! Every edit works on the stored JSON object itself (keys keep their order, fields this app does
//! not know are left alone), so a block that was not touched is never rewritten and one that was
//! keeps everything the old app, the Tasks screen and the v1 export read. Pure logic, no GPUI.

use folio_core::Block;
use crate::composite;
use folio_store::TaskPriority;
use folio_store::queries::{days_from_civil, iso_date, normalize_due};
use serde_json::{Map, Value};

use folio_core::calendar::date::{days_in_month, parse_iso, weekday};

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
            Status::Todo => folio_i18n::tr_static!("views-tasks-status-todo"),
            Status::InProgress => folio_i18n::tr_static!("views-tasks-status-doing"),
            Status::Done => folio_i18n::tr_static!("views-tasks-status-done"),
        }
    }
}

/// One entry of the `subtasks` array.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subtask {
    /// `id` as stored (empty for the v1 spelling that had none).
    pub id: String,
    pub title: String,
    pub done: bool,
    pub priority: Option<TaskPriority>,
    pub description: String,
    /// `startDate` / `dueDate` as stored.
    pub start: Option<String>,
    pub due: Option<String>,
    /// `timeSpentMinutes`.
    pub time_spent: Option<i64>,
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
    /// `description`: free text, may span lines.
    pub description: String,
    /// `descriptionBlocks`: the description as blocks, when it holds more than plain paragraphs (see
    /// [`TaskData::description_doc`]).
    pub description_blocks: Vec<Block>,
    /// `startDate` as stored.
    pub start: Option<String>,
    /// `blockedReason`.
    pub blocked_reason: String,
    /// `timeSpentMinutes`, `estimatedMinutes`, `storyPoints`.
    pub time_spent: Option<i64>,
    pub estimate: Option<i64>,
    pub story_points: Option<f64>,
    /// `recurringRule` (an iCalendar RRULE) when one is stored.
    pub recurring_rule: Option<String>,
}

impl TaskData {
    /// The time part of `due` (`HH:MM`) when the task has one.
    pub fn due_time(&self) -> Option<&str> {
        let d = self.due.as_deref()?;
        d.get(10..)?.strip_prefix('T')?.get(..5).filter(|t| t.as_bytes()[2] == b':')
    }

    /// The description as blocks to edit (never empty). The stored blocks count only while they still say what
    /// `description` says: that text may have been changed by something that does not know them (the old app,
    /// Quill), and then the text wins.
    pub fn description_doc(&self) -> Vec<Block> {
        if !self.description_blocks.is_empty() && blocks_text(&self.description_blocks) == self.description {
            return self.description_blocks.clone();
        }
        text_blocks(&self.description)
    }

    pub fn has_description(&self) -> bool {
        !self.description.trim().is_empty()
    }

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

fn int_of(m: &Map<String, Value>, k: &str) -> Option<i64> {
    let v = m.get(k)?;
    v.as_i64().or_else(|| v.as_f64().map(|f| f as i64))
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
                    let text = |k: &str| str_of(s, k).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
                    Some(Subtask {
                        id: id.to_string(),
                        title,
                        done,
                        priority: str_of(s, "priority").and_then(TaskPriority::parse),
                        description: str_of(s, "description").unwrap_or("").to_string(),
                        start: text("startDate"),
                        due: text("dueDate"),
                        time_spent: int_of(s, "timeSpentMinutes"),
                    })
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
        description: str_of(&m, "description").unwrap_or("").to_string(),
        description_blocks: m.get("descriptionBlocks").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default(),
        start: str_of(&m, "startDate").map(str::trim).filter(|d| !d.is_empty()).map(str::to_string),
        blocked_reason: str_of(&m, "blockedReason").unwrap_or("").to_string(),
        time_spent: int_of(&m, "timeSpentMinutes"),
        estimate: int_of(&m, "estimatedMinutes"),
        story_points: m.get("storyPoints").and_then(Value::as_f64),
        recurring_rule: str_of(&m, "recurringRule").map(str::trim).filter(|r| !r.is_empty()).map(str::to_string),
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
    /// Free text; empty removes `description`, as the old app does.
    Description(String),
    /// The description as blocks: `description` gets them as Markdown lines (what the old app, Quill and search
    /// read) and `descriptionBlocks` the blocks themselves when that text does not give them back exactly.
    DescriptionDoc(Vec<Block>),
    /// `None` removes the start date (`YYYY-MM-DD`, or with a `THH:MM` time part).
    Start(Option<String>),
    /// `HH:MM` for the due date (needs one; `None` drops the time and keeps the day).
    DueTime(Option<String>),
    BlockedReason(String),
    /// Minutes; `None` removes the field.
    TimeSpent(Option<i64>),
    Estimate(Option<i64>),
    StoryPoints(Option<f64>),
    /// An iCalendar RRULE; `None` removes it.
    RecurringRule(Option<String>),
    /// How the task repeats, as one RRULE (`None`: it does not). Stored as `recurrence` when it is one of the
    /// four words the old app knows and as `recurringRule` otherwise, never both.
    Repeat(Option<String>),
    /// A new subtask at the end (the caller makes the unique `id`).
    SubAdd { id: String, title: String },
    SubTitle(usize, String),
    SubDelete(usize),
    /// Move subtask `from` so that it ends at index `to`.
    SubMove { from: usize, to: usize },
    SubPriority(usize, Option<&'static str>),
    SubDescription(usize, String),
    SubStart(usize, Option<String>),
    SubDue(usize, Option<String>),
    SubTime(usize, Option<i64>),
}

/// Set `key` of `m` to `v`, or remove it when `v` is `None`.
fn put(m: &mut Map<String, Value>, key: &str, v: Option<Value>) {
    match v {
        Some(v) => {
            m.insert(key.into(), v);
        }
        None => {
            m.shift_remove(key);
        }
    }
}

fn sub_mut(m: &mut Map<String, Value>, n: usize) -> Option<&mut Map<String, Value>> {
    m.get_mut("subtasks")?.as_array_mut()?.get_mut(n)?.as_object_mut()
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
        Edit::Description(d) => put(&mut m, "description", (!d.trim().is_empty()).then(|| Value::from(d.as_str()))),
        Edit::DescriptionDoc(blocks) => {
            let text = blocks_text(blocks);
            let blank = blocks.iter().all(|b| b.text.trim().is_empty() && b.kind == "paragraph");
            // Plain lines of text come back the same from `description` alone.
            let plain = blank || same_blocks(&text_blocks(&text), blocks);
            put(&mut m, "description", (!blank).then(|| Value::from(text)));
            put(&mut m, "descriptionBlocks", if plain { None } else { serde_json::to_value(blocks).ok() });
        }
        Edit::Start(d) => put(&mut m, "startDate", d.as_deref().map(Value::from)),
        Edit::DueTime(t) => {
            // The time belongs to a day: without a due date there is nothing to change.
            let day = str_of(&m, "dueDate").map(|d| d.get(..10).unwrap_or(d).to_string());
            if let Some(day) = day {
                let v = match t {
                    Some(t) => format!("{day}T{t}"),
                    None => day,
                };
                m.insert("dueDate".into(), Value::from(v));
            }
        }
        Edit::BlockedReason(r) => put(&mut m, "blockedReason", (!r.trim().is_empty()).then(|| Value::from(r.as_str()))),
        Edit::TimeSpent(n) => put(&mut m, "timeSpentMinutes", n.map(Value::from)),
        Edit::Estimate(n) => put(&mut m, "estimatedMinutes", n.map(Value::from)),
        Edit::StoryPoints(n) => put(&mut m, "storyPoints", n.and_then(serde_json::Number::from_f64).map(Value::Number)),
        Edit::RecurringRule(r) => put(&mut m, "recurringRule", r.as_deref().map(str::trim).filter(|r| !r.is_empty()).map(Value::from)),
        Edit::Repeat(rule) => {
            let rule = rule.as_deref().map(str::trim).filter(|r| !r.is_empty());
            let word = rule.and_then(|r| WORDS.iter().find(|(_, full)| *full == r)).map(|(w, _)| *w);
            put(&mut m, "recurrence", word.map(Value::from));
            put(&mut m, "recurringRule", if word.is_some() { None } else { rule.map(Value::from) });
        }
        Edit::SubAdd { id, title } => {
            let subs = m.entry("subtasks").or_insert_with(|| Value::Array(Vec::new())).as_array_mut()?;
            let mut s = Map::new();
            s.insert("id".into(), Value::from(id.as_str()));
            s.insert("title".into(), Value::from(title.as_str()));
            s.insert("status".into(), Value::from("todo"));
            subs.push(Value::Object(s));
        }
        Edit::SubTitle(n, t) => {
            sub_mut(&mut m, *n)?.insert("title".into(), Value::from(t.as_str()));
        }
        Edit::SubDelete(n) => {
            let subs = m.get_mut("subtasks")?.as_array_mut()?;
            if *n >= subs.len() {
                return None;
            }
            subs.remove(*n);
            if subs.is_empty() {
                m.shift_remove("subtasks");
            }
        }
        Edit::SubMove { from, to } => {
            let subs = m.get_mut("subtasks")?.as_array_mut()?;
            if *from >= subs.len() || *to >= subs.len() {
                return None;
            }
            let item = subs.remove(*from);
            subs.insert(*to, item);
        }
        Edit::SubPriority(n, p) => put(sub_mut(&mut m, *n)?, "priority", p.map(Value::from)),
        Edit::SubDescription(n, d) => put(sub_mut(&mut m, *n)?, "description", (!d.trim().is_empty()).then(|| Value::from(d.as_str()))),
        Edit::SubStart(n, d) => put(sub_mut(&mut m, *n)?, "startDate", d.as_deref().map(Value::from)),
        Edit::SubDue(n, d) => put(sub_mut(&mut m, *n)?, "dueDate", d.as_deref().map(Value::from)),
        Edit::SubTime(n, t) => put(sub_mut(&mut m, *n)?, "timeSpentMinutes", t.map(Value::from)),
    }
    serde_json::to_string(&Value::Object(m)).ok()
}

/// The `recurrence` words of the old app and the rule each one is.
const WORDS: [(&str, &str); 4] =
    [("daily", "FREQ=DAILY"), ("weekly", "FREQ=WEEKLY"), ("monthly", "FREQ=MONTHLY"), ("yearly", "FREQ=YEARLY")];

impl TaskData {
    /// How the task repeats, as an RRULE. The word wins over a stored rule, as in the old app.
    pub fn repeat_rule(&self) -> Option<String> {
        let word = self.recurrence.as_deref().and_then(|w| WORDS.iter().find(|(k, _)| *k == w)).map(|(_, r)| r.to_string());
        word.or_else(|| self.recurring_rule.clone())
    }

    /// The day the repetition counts from: the due date, or `today` for a task without one.
    pub fn repeat_day(&self, today: i64) -> i64 {
        self.due_date().as_deref().and_then(parse_iso).unwrap_or(today)
    }
}

/// A repeating task that was just completed, moved on to its next date.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rolled {
    pub text: String,
    /// The new due day (days since 1970-01-01).
    pub day: i64,
}

/// The first day after `base`, not before `today`, on which `rule` happens, and the rule from there on (a `COUNT`
/// loses the ones gone by). `None` when the series is over or the rule cannot be expanded.
fn next_day(rule: &str, base: i64, today: i64) -> Option<(i64, String)> {
    use folio_core::calendar::recur::{occurrences, parse_rrule};
    let parsed = parse_rrule(rule).ok()?;
    let start = folio_core::calendar::Wall { day: base, min: 0 };
    let from = today.max(base + 1);
    // Most rules answer within a year; the wider windows are for «every 10 years» and the 29th of February.
    let next = [400, 4_000, 40_000].into_iter().find_map(|span| occurrences(&parsed, start, from, from + span, &[]).first().map(|w| w.day))?;
    let Some(count) = parsed.count else { return Some((next, rule.to_string())) };
    let gone = occurrences(&parsed, start, base, next, &[]).len() as u32;
    let left = count.saturating_sub(gone).max(1);
    let parts = rule.split(';').map(|p| if p.trim().to_ascii_uppercase().starts_with("COUNT=") { format!("COUNT={left}") } else { p.to_string() });
    Some((next, parts.collect::<Vec<_>>().join(";")))
}

/// When going from `before` to `after` completes a repeating task: the same task open again on its next date, with
/// its start date and its subtasks moved along. `None` for any other change, and for the last one of a series (the
/// task then simply stays done).
pub fn rolled(before: &str, after: &str, today: i64) -> Option<Rolled> {
    let (old, new) = (parse(before)?, parse(after)?);
    if old.done() || !new.done() {
        return None;
    }
    let base = new.repeat_day(today);
    let rule = new.repeat_rule()?;
    let (day, rest) = next_day(&rule, base, today)?;
    let by = day - base;
    let shift = |raw: &str| {
        let (d, time) = split_stamp(Some(raw));
        Some(join_stamp(&iso_date(parse_iso(&d?)? + by), time.as_deref()))
    };
    let mut text = apply(after, &Edit::Status(Status::Todo))?;
    let mut edits = vec![Edit::Due(Some(iso_date(day)))];
    if rest != rule {
        edits.push(Edit::RecurringRule(Some(rest)));
    }
    if let Some(s) = new.start.as_deref().and_then(shift) {
        edits.push(Edit::Start(Some(s)));
    }
    for (i, sub) in new.subtasks.iter().enumerate() {
        if sub.done {
            edits.push(Edit::Subtask(i));
        }
        if let Some(d) = sub.start.as_deref().and_then(shift) {
            edits.push(Edit::SubStart(i, Some(d)));
        }
        if let Some(d) = sub.due.as_deref().and_then(shift) {
            edits.push(Edit::SubDue(i, Some(d)));
        }
    }
    for e in &edits {
        text = apply(&text, e)?;
    }
    Some(Rolled { text, day })
}

/// `after`, or the next date of the task when that change completes a repeating one.
pub fn or_rolled(before: &str, after: String, today: i64) -> String {
    rolled(before, &after, today).map_or(after, |r| r.text)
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
        TaskPriority::Highest => folio_i18n::tr_static!("views-tasks-prio-highest"),
        TaskPriority::High => folio_i18n::tr_static!("views-tasks-prio-high"),
        TaskPriority::Medium => folio_i18n::tr_static!("views-tasks-prio-medium"),
        TaskPriority::Low => folio_i18n::tr_static!("views-tasks-prio-low"),
        TaskPriority::Lowest => folio_i18n::tr_static!("views-tasks-prio-lowest"),
    }
}

/// Every priority a task can have, from least to most.
/// `(stored name, message id of its label)`; translate the id with `folio_i18n::tr_static`.
pub const PRIORITY_CHOICES: [(&str, &str); 5] = [("lowest", "views-tasks-prio-lowest"), ("low", "views-tasks-prio-low"), ("medium", "views-tasks-prio-medium"), ("high", "views-tasks-prio-high"), ("highest", "views-tasks-prio-highest")];

/// The edits that store `stamp` (a day, with or without a time) as the due date.
pub fn due_edits(stamp: Option<&str>) -> Vec<Edit> {
    let (day, time) = split_stamp(stamp);
    if day.is_none() { vec![Edit::Due(None)] } else { vec![Edit::Due(day), Edit::DueTime(time)] }
}

/// Whether two descriptions say the same (block ids do not count: they are new on every read).
pub fn same_blocks(a: &[Block], b: &[Block]) -> bool {
    let body = |b: &Block| (b.kind.clone(), b.text.clone(), b.checked, b.extra.clone());
    a.iter().map(body).eq(b.iter().map(body))
}

/// Blocks of a description as text: one Markdown line per block.
pub fn blocks_text(blocks: &[Block]) -> String {
    composite::inner_lines(blocks).join("\n").trim_end().to_string()
}

/// A stored description as blocks. Plain text: one paragraph per line, exactly as written; text with Markdown
/// (lists, headings, code…) goes through the Markdown importer.
pub fn text_blocks(text: &str) -> Vec<Block> {
    let id = || composite::new_inner_id("desc");
    if text.trim().is_empty() {
        return vec![composite::inner_block(id(), "paragraph", "")];
    }
    let read = crate::markdown_to_blocks(text);
    let markdown = read.iter().any(|b| b.kind != "paragraph") && read.iter().all(|b| composite::column_kind_written(&b.kind));
    if !markdown {
        return text.lines().map(|l| composite::inner_block(id(), "paragraph", l)).collect();
    }
    read.into_iter()
        .map(|mut b| {
            b.id = id();
            b.depth = 0;
            b
        })
        .collect()
}

/// Split a stored date (`YYYY-MM-DD`, with or without a `THH:MM` part) into its day and its time.
pub fn split_stamp(raw: Option<&str>) -> (Option<String>, Option<String>) {
    let Some(raw) = raw else { return (None, None) };
    let time = raw.get(10..).and_then(|r| r.strip_prefix('T')).and_then(|r| r.get(..5)).filter(|t| t.as_bytes()[2] == b':');
    (normalize_due(raw), time.map(str::to_string))
}

/// The stored form of a day and an optional time.
pub fn join_stamp(day: &str, time: Option<&str>) -> String {
    match time {
        Some(t) => format!("{day}T{t}"),
        None => day.to_string(),
    }
}

/// A date, a time or both, typed by the user (`mañana 9:30`, `24/12`, `18:00`): what was given of each.
pub fn parse_when_input(input: &str, today: i64) -> Option<(Option<String>, Option<String>)> {
    let s = input.trim();
    if let Some(d) = parse_date_input(s, today) {
        return Some((Some(d), None));
    }
    let timed = |t: &str| if t.contains(':') || t.to_lowercase().contains('h') { parse_time_input(t) } else { None };
    if let Some(t) = timed(s) {
        return Some((None, Some(t)));
    }
    let (d, t) = s.rsplit_once(char::is_whitespace)?;
    let d = d.trim().trim_end_matches(" a las").trim_end_matches(" at").trim_end_matches(" a les").trim_end_matches(" ás").trim_end_matches(" às").trim();
    Some((Some(parse_date_input(d, today)?), Some(timed(t)?)))
}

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
    let s = folio_core::fold(input.trim());
    match s.as_str() {
        "hoy" | "today" | "avui" | "hoxe" | "hoje" | "gaur" => return Some(iso_in(today, 0)),
        "manana" | "tomorrow" | "dema" | "mana" | "amanha" | "bihar" => return Some(iso_in(today, 1)),
        "pasado manana" | "day after tomorrow" | "dema passat" | "pasado mana" | "depois de amanha" | "etzi" => return Some(iso_in(today, 2)),
        _ => {}
    }
    if let Some(n) = s.strip_prefix('+').and_then(|n| n.trim().parse::<i64>().ok()) {
        return (0..=3650).contains(&n).then(|| iso_in(today, n));
    }
    let parts: Vec<&str> = s.split(['/', '-', '.']).collect();
    let num = |p: &str| p.trim().parse::<i64>().ok();
    // Day first (`24/12`); when that is not a date, month first (`12/24`, as it is written in English).
    let build = |month_first: bool| -> Option<String> {
        let (y, m, d) = match parts.as_slice() {
            [a, b, c] if a.len() == 4 => (num(a)?, num(b)?, num(c)?),
            [a, b, c] => {
                let y = num(c)?;
                let (y, x1, x2) = (if c.len() <= 2 { 2000 + y } else { y }, num(a)?, num(b)?);
                if month_first { (y, x1, x2) } else { (y, x2, x1) }
            }
            [a, b] => {
                let year = folio_store::queries::civil_from_days(today).0;
                let (x1, x2) = (num(a)?, num(b)?);
                if month_first { (year, x1, x2) } else { (year, x2, x1) }
            }
            _ => return None,
        };
        if !(1900..=2200).contains(&y) || !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m as u32) as i64 {
            return None;
        }
        let day = days_from_civil(y, m, d);
        parse_iso(&iso_date(day)).map(|_| iso_date(day))
    };
    build(false).or_else(|| build(true))
}

pub fn recurrence_label(r: &str) -> &'static str {
    match r {
        "daily" => folio_i18n::tr_static!("views-tasks-rec-daily"),
        "weekly" => folio_i18n::tr_static!("views-tasks-rec-weekly"),
        "monthly" => folio_i18n::tr_static!("views-tasks-rec-monthly"),
        "yearly" => folio_i18n::tr_static!("views-tasks-rec-yearly"),
        _ => folio_i18n::tr_static!("views-tasks-rec-repeats"),
    }
}

/// Minutes typed by the user: `90`, `45m`, `1h`, `1h30`, `1h 30m`, `1:30`. `None` when not a duration.
pub fn parse_minutes(input: &str) -> Option<i64> {
    let s = input.trim().to_lowercase().replace(' ', "");
    if s.is_empty() {
        return None;
    }
    let num = |p: &str| (!p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) && p.len() <= 6).then(|| p.parse::<i64>().ok()).flatten();
    if let Some((h, m)) = s.split_once(':') {
        return Some(num(h)? * 60 + num(m)?);
    }
    if let Some((h, rest)) = s.split_once('h') {
        let m = rest.strip_suffix("min").or_else(|| rest.strip_suffix('m')).unwrap_or(rest);
        return Some(num(h)? * 60 + if m.is_empty() { 0 } else { num(m)? });
    }
    num(s.strip_suffix("min").or_else(|| s.strip_suffix('m')).unwrap_or(&s))
}

/// Minutes as the sheet shows them: `45 min`, `2 h`, `1 h 30 min`.
pub fn fmt_minutes(n: i64) -> String {
    match (n / 60, n % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// A time of day typed by the user (`9:15`, `09.15`, `0915`, `9h`, `18`) as `HH:MM`.
pub fn parse_time_input(input: &str) -> Option<String> {
    let s = input.trim().to_lowercase();
    let (h, m) = match s.split_once([':', '.', 'h']) {
        Some((h, m)) => (h.trim().parse::<u32>().ok()?, if m.trim().is_empty() { 0 } else { m.trim().parse::<u32>().ok()? }),
        None if s.len() == 4 && s.chars().all(|c| c.is_ascii_digit()) => (s[..2].parse().ok()?, s[2..].parse().ok()?),
        None => (s.parse::<u32>().ok()?, 0),
    };
    (h < 24 && m < 60).then(|| format!("{h:02}:{m:02}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_description_keeps_its_blocks_and_stays_readable_as_text() {
        let b = |kind: &str, text: &str| composite::inner_block(format!("id-{text}"), kind, text);
        // Plain lines: only `description`, as the old app writes it, and back exactly.
        let plain = apply("", &Edit::DescriptionDoc(vec![b("paragraph", "uno"), b("paragraph", ""), b("paragraph", "dos")])).unwrap();
        let v = val(&plain);
        assert_eq!(v["description"], "uno\n\ndos");
        assert!(v.get("descriptionBlocks").is_none());
        let doc = parse(&plain).unwrap().description_doc();
        assert_eq!(doc.iter().map(|b| b.text.as_str()).collect::<Vec<_>>(), ["uno", "", "dos"]);
        // Lists, headings and boxes: the text alone gives them back.
        let mut done = b("todo", "llamar");
        done.checked = Some(true);
        let mut blocks = vec![b("h2", "Plan"), done, b("bullet", "punto")];
        let rich = apply(&plain, &Edit::DescriptionDoc(blocks.clone())).unwrap();
        assert_eq!(val(&rich)["description"], "## Plan\n- [x] llamar\n- punto");
        assert!(same_blocks(&parse(&rich).unwrap().description_doc(), &blocks));
        // What the text cannot say is kept as blocks.
        blocks[2].extra.insert("color".into(), Value::from("rojo"));
        let rich = apply(&plain, &Edit::DescriptionDoc(blocks.clone())).unwrap();
        assert_eq!(val(&rich)["description"], "## Plan\n- [x] llamar\n- punto");
        assert_eq!(parse(&rich).unwrap().description_doc(), blocks);
        // Changed by something that only knows the text: the text wins.
        let outside = apply(&rich, &Edit::Description("- otra".into())).unwrap();
        let doc = parse(&outside).unwrap().description_doc();
        assert_eq!((doc.len(), doc[0].kind.as_str(), doc[0].text.as_str()), (1, "bullet", "otra"));
        // Emptied: both keys go.
        let none = val(&apply(&rich, &Edit::DescriptionDoc(vec![b("paragraph", "")])).unwrap());
        assert!(none.get("description").is_none() && none.get("descriptionBlocks").is_none());
    }

    #[test]
    fn typed_dates_with_a_time() {
        let today = days_from_civil(2026, 12, 16);
        let w = |s: &str| parse_when_input(s, today);
        let d = |a: &str| Some(a.to_string());
        assert_eq!(w("mañana 9:30"), Some((d("2026-12-17"), d("09:30"))));
        assert_eq!(w("24/12 a las 18h"), Some((d("2026-12-24"), d("18:00"))));
        assert_eq!(w("24/12"), Some((d("2026-12-24"), None)));
        assert_eq!(w("7:05"), Some((None, d("07:05"))));
        assert_eq!(w("pronto"), None);
        assert_eq!(split_stamp(Some("2026-12-17T09:30:00")), (d("2026-12-17"), d("09:30")));
        assert_eq!(split_stamp(Some("2026-12-17")), (d("2026-12-17"), None));
        assert_eq!(join_stamp("2026-12-17", Some("09:30")), "2026-12-17T09:30");
    }

    #[test]
    fn typed_minutes_and_times() {
        let m = parse_minutes;
        assert_eq!((m("90"), m("45m"), m("45 min"), m("1h"), m("1h30"), m("1h 30m"), m("1:30"), m("2,0h")), (Some(90), Some(45), Some(45), Some(60), Some(90), Some(90), Some(90), None));
        assert_eq!((m(""), m("abc"), m("-5"), m("1h x")), (None, None, None, None));
        assert_eq!((fmt_minutes(45), fmt_minutes(120), fmt_minutes(90)), ("45 min".into(), "2 h".into(), "1 h 30 min".into()));
        assert_eq!(parse_minutes(&fmt_minutes(90)), Some(90));
        assert_eq!(parse_minutes(&fmt_minutes(120)), Some(120));
        let t = parse_time_input;
        assert_eq!((t("9:15"), t("09.15"), t("0915"), t("9h"), t("18")), (Some("09:15".into()), Some("09:15".into()), Some("09:15".into()), Some("09:00".into()), Some("18:00".into())));
        assert_eq!((t("24:00"), t("9:75"), t("x"), t("")), (None, None, None, None));
    }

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

    fn val(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn reads_the_extra_fields() {
        let raw = r#"{"title":"x","status":"todo","description":"a\nb","startDate":"2026-01-02","blocked":true,"blockedReason":"espero a Ana","timeSpentMinutes":90,"estimatedMinutes":120,"storyPoints":3.5,"recurringRule":"FREQ=WEEKLY;BYDAY=MO","dueDate":"2026-03-05T10:30","subtasks":[{"id":"s1","title":"uno","status":"done","priority":"high","description":"d","startDate":"2026-01-03","dueDate":"2026-01-09","timeSpentMinutes":15}]}"#;
        let t = parse(raw).unwrap();
        assert_eq!((t.description.as_str(), t.start.as_deref(), t.blocked_reason.as_str()), ("a\nb", Some("2026-01-02"), "espero a Ana"));
        assert_eq!((t.time_spent, t.estimate, t.story_points), (Some(90), Some(120), Some(3.5)));
        assert_eq!(t.recurring_rule.as_deref(), Some("FREQ=WEEKLY;BYDAY=MO"));
        assert_eq!(t.due_time(), Some("10:30"));
        assert!(t.has_description());
        let s = &t.subtasks[0];
        assert_eq!((s.id.as_str(), s.done, s.priority), ("s1", true, Some(TaskPriority::High)));
        assert_eq!((s.description.as_str(), s.start.as_deref(), s.due.as_deref(), s.time_spent), ("d", Some("2026-01-03"), Some("2026-01-09"), Some(15)));
        assert_eq!(parse(r#"{"dueDate":"2026-03-05"}"#).unwrap().due_time(), None);
    }

    #[test]
    fn scalar_edits_write_the_old_keys_and_remove_when_empty() {
        let base = r#"{"v":4,"title":"x","status":"todo","dueDate":"2026-03-05"}"#;
        let out = apply(base, &Edit::Description("uno\ndos".into())).unwrap();
        assert_eq!(val(&out)["description"], "uno\ndos");
        assert!(!apply(&out, &Edit::Description("  \n".into())).unwrap().contains("description"));
        let out = apply(base, &Edit::DueTime(Some("09:15".into()))).unwrap();
        assert_eq!(val(&out)["dueDate"], "2026-03-05T09:15");
        // A day change keeps the time; dropping the time keeps the day.
        let out = apply(&out, &Edit::Due(Some("2026-04-01".into()))).unwrap();
        assert_eq!(val(&out)["dueDate"], "2026-04-01T09:15");
        assert_eq!(val(&apply(&out, &Edit::DueTime(None)).unwrap())["dueDate"], "2026-04-01");
        // No due date: a time has nothing to attach to.
        let none = r#"{"v":4,"title":"x","status":"todo"}"#;
        assert_eq!(apply(none, &Edit::DueTime(Some("09:15".into()))).unwrap(), none);
        let out = apply(base, &Edit::Start(Some("2026-03-01".into()))).unwrap();
        assert_eq!(val(&out)["startDate"], "2026-03-01");
        assert!(!apply(&out, &Edit::Start(None)).unwrap().contains("startDate"));
        let out = apply(base, &Edit::BlockedReason("falta algo".into())).unwrap();
        assert_eq!(val(&out)["blockedReason"], "falta algo");
        assert!(!apply(&out, &Edit::BlockedReason(String::new())).unwrap().contains("blockedReason"));
        let out = apply(base, &Edit::TimeSpent(Some(45))).unwrap();
        let out = apply(&out, &Edit::Estimate(Some(60))).unwrap();
        let out = apply(&out, &Edit::StoryPoints(Some(2.5))).unwrap();
        let v = val(&out);
        assert_eq!((v["timeSpentMinutes"].as_i64(), v["estimatedMinutes"].as_i64(), v["storyPoints"].as_f64()), (Some(45), Some(60), Some(2.5)));
        assert!(!apply(&out, &Edit::Estimate(None)).unwrap().contains("estimatedMinutes"));
        let out = apply(base, &Edit::RecurringRule(Some(" FREQ=DAILY ".into()))).unwrap();
        assert_eq!(val(&out)["recurringRule"], "FREQ=DAILY");
        assert!(!apply(&out, &Edit::RecurringRule(Some("  ".into()))).unwrap().contains("recurringRule"));
    }

    #[test]
    fn subtask_edits_keep_the_other_fields() {
        let base = r#"{"v":4,"title":"x","status":"todo","futureField":1}"#;
        let out = apply(base, &Edit::SubAdd { id: "st_1".into(), title: "uno".into() }).unwrap();
        let out = apply(&out, &Edit::SubAdd { id: "st_2".into(), title: "dos".into() }).unwrap();
        let out = apply(&out, &Edit::SubAdd { id: "st_3".into(), title: "tres".into() }).unwrap();
        assert_eq!(val(&out)["subtasks"][0], val(r#"{"id":"st_1","title":"uno","status":"todo"}"#));
        let titles = |s: &str| parse(s).unwrap().subtasks.iter().map(|x| x.title.clone()).collect::<Vec<_>>();
        assert_eq!(titles(&out), ["uno", "dos", "tres"]);
        let moved = apply(&out, &Edit::SubMove { from: 2, to: 0 }).unwrap();
        assert_eq!(titles(&moved), ["tres", "uno", "dos"]);
        assert_eq!(titles(&apply(&moved, &Edit::SubMove { from: 0, to: 1 }).unwrap()), ["uno", "tres", "dos"]);
        assert!(apply(&out, &Edit::SubMove { from: 0, to: 3 }).is_none());
        let out = apply(&out, &Edit::SubTitle(1, "DOS".into())).unwrap();
        let out = apply(&out, &Edit::SubPriority(1, Some("high"))).unwrap();
        let out = apply(&out, &Edit::SubDescription(1, "nota".into())).unwrap();
        let out = apply(&out, &Edit::SubStart(1, Some("2026-01-01".into()))).unwrap();
        let out = apply(&out, &Edit::SubDue(1, Some("2026-01-05".into()))).unwrap();
        let out = apply(&out, &Edit::SubTime(1, Some(20))).unwrap();
        let out = apply(&out, &Edit::Subtask(1)).unwrap();
        let v = val(&out);
        assert_eq!(
            v["subtasks"][1],
            val(r#"{"id":"st_2","title":"DOS","status":"done","priority":"high","description":"nota","startDate":"2026-01-01","dueDate":"2026-01-05","timeSpentMinutes":20}"#)
        );
        assert_eq!(v["futureField"], 1);
        // Clearing a field removes its key.
        let out = apply(&out, &Edit::SubPriority(1, None)).unwrap();
        let out = apply(&out, &Edit::SubDescription(1, String::new())).unwrap();
        assert!(val(&out)["subtasks"][1].get("priority").is_none() && val(&out)["subtasks"][1].get("description").is_none());
        let out = apply(&out, &Edit::SubDelete(0)).unwrap();
        assert_eq!(titles(&out), ["DOS", "tres"]);
        let out = apply(&out, &Edit::SubDelete(0)).unwrap();
        let out = apply(&out, &Edit::SubDelete(0)).unwrap();
        assert!(!out.contains("subtasks"));
        assert!(apply(&out, &Edit::SubDelete(0)).is_none());
        assert!(apply(RAW, &Edit::SubTitle(9, "x".into())).is_none());
    }

    #[test]
    fn untouched_tasks_stay_byte_identical_and_unknown_keys_survive() {
        // The extra fields are read, not rewritten: nothing here writes unless an edit is applied.
        let raw = r#"{"v":4,"title":"x","status":"todo","description":"d","subtasks":[{"id":"a","title":"t","status":"todo","x":{"k":[1]}}],"customProperties":{"a":1}}"#;
        let _ = parse(raw).unwrap();
        let out = apply(raw, &Edit::SubTitle(0, "u".into())).unwrap();
        assert!(out.contains(r#""x":{"k":[1]}"#) && out.contains(r#""customProperties":{"a":1}"#));
    }

    #[test]
    fn typed_dates() {
        let today = days_from_civil(2026, 12, 10); // a Thursday
        let p = |s: &str| parse_date_input(s, today);
        assert_eq!(p("hoy").as_deref(), Some("2026-12-10"));
        assert_eq!(p("Mañana").as_deref(), Some("2026-12-11"));
        assert_eq!(p("pasado mañana").as_deref(), Some("2026-12-12"));
        for (s, day) in [("demà", "2026-12-11"), ("mañá", "2026-12-11"), ("amanhã", "2026-12-11"), ("bihar", "2026-12-11"), ("depois de amanhã", "2026-12-12"), ("demà passat", "2026-12-12"), ("gaur", "2026-12-10")] {
            assert_eq!(p(s).as_deref(), Some(day), "{s}");
        }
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

    fn day(s: &str) -> i64 {
        parse_iso(s).unwrap()
    }

    fn complete(raw: &str, today: &str) -> Option<TaskData> {
        rolled(raw, &apply(raw, &Edit::Status(Status::Done)).unwrap(), day(today)).map(|r| parse(&r.text).unwrap())
    }

    #[test]
    fn completing_a_repeating_task_moves_it_to_its_next_date() {
        let t = complete(RAW, "2026-03-05").unwrap();
        assert_eq!((t.status, t.due.as_deref(), t.column.as_deref()), (Status::Todo, Some("2026-03-12T10:30"), Some("col_todo")));
        assert!(t.subtasks.iter().all(|s| !s.done), "the subtasks start again");
        assert_eq!((t.title.as_str(), t.reminder), ("Hacer **algo**", true));
        // Late: the first one from today on, not one still in the past.
        assert_eq!(complete(RAW, "2026-03-20").unwrap().due.as_deref(), Some("2026-03-26T10:30"));
        assert_eq!(complete(r#"{"title":"x","recurrence":"daily","dueDate":"2026-03-05"}"#, "2026-03-06").unwrap().due.as_deref(), Some("2026-03-06"));
        // Done before its day: the one after that day.
        assert_eq!(complete(RAW, "2026-03-01").unwrap().due.as_deref(), Some("2026-03-12T10:30"));
    }

    #[test]
    fn rules_move_dates_along_and_end() {
        let raw = r#"{"title":"x","recurringRule":"FREQ=WEEKLY;BYDAY=MO,WE;COUNT=3","startDate":"2026-03-01","dueDate":"2026-03-02","subtasks":[{"id":"a","title":"a","dueDate":"2026-03-01"}]}"#;
        let t = complete(raw, "2026-03-02").unwrap();
        assert_eq!((t.due.as_deref(), t.start.as_deref(), t.subtasks[0].due.as_deref()), (Some("2026-03-04"), Some("2026-03-03"), Some("2026-03-03")));
        assert_eq!(t.recurring_rule.as_deref(), Some("FREQ=WEEKLY;BYDAY=MO,WE;COUNT=2"));
        for last in ["FREQ=DAILY;COUNT=1", "FREQ=DAILY;UNTIL=20260302", "FREQ=NONSENSE"] {
            let raw = format!(r#"{{"title":"x","recurringRule":"{last}","dueDate":"2026-03-02"}}"#);
            assert!(complete(&raw, "2026-03-02").is_none(), "{last}");
        }
        // A leap day waits for the next one.
        assert_eq!(complete(r#"{"title":"x","recurrence":"yearly","dueDate":"2028-02-29"}"#, "2028-02-29").unwrap().due.as_deref(), Some("2032-02-29"));
        // Without a date it counts from today.
        assert_eq!(complete(r#"{"title":"x","recurrence":"daily"}"#, "2026-03-02").unwrap().due.as_deref(), Some("2026-03-03"));
    }

    #[test]
    fn only_completing_moves_a_task() {
        let today = day("2026-03-05");
        assert!(rolled(RAW, &apply(RAW, &Edit::Title("otro".into())).unwrap(), today).is_none());
        let done = r#"{"title":"x","status":"done","recurrence":"daily","dueDate":"2026-03-05"}"#;
        assert!(rolled(done, &apply(done, &Edit::Title("y".into())).unwrap(), today).is_none());
        let plain = r#"{"title":"x","dueDate":"2026-03-05"}"#;
        assert!(complete(plain, "2026-03-05").is_none());
    }

    #[test]
    fn repeat_is_stored_one_way_only() {
        let word = apply(r#"{"title":"x","recurringRule":"FREQ=DAILY;INTERVAL=2"}"#, &Edit::Repeat(Some("FREQ=WEEKLY".into()))).unwrap();
        let t = parse(&word).unwrap();
        assert_eq!((t.recurrence.as_deref(), t.recurring_rule.as_deref(), t.repeat_rule().as_deref()), (Some("weekly"), None, Some("FREQ=WEEKLY")));
        let t = parse(&apply(&word, &Edit::Repeat(Some("FREQ=WEEKLY;INTERVAL=2".into()))).unwrap()).unwrap();
        assert_eq!((t.recurrence.as_deref(), t.repeat_rule().as_deref()), (Some("rule"), Some("FREQ=WEEKLY;INTERVAL=2")));
        let t = parse(&apply(&word, &Edit::Repeat(None)).unwrap()).unwrap();
        assert_eq!((t.recurrence, t.recurring_rule), (None, None));
    }
}
