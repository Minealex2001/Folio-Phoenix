//! The Kanban board as plain data: the stored configuration of a `kanban` block, the cards
//! (task blocks), the lanes a card list is split into (by status, priority, assignee, tag, due
//! date or page), filters and sorting, and what a drop or an Alt+arrow press changes.
//!
//! # Stored shape (kept compatible with the old app)
//!
//! The block's `text` is the old `FolioKanbanData` object: `v`, `includeSimpleTodos`, `viewMode`,
//! the integration keys and `columns: [{id, title, colorArgb}]`. Cards are the `task` blocks of
//! the same page; a task sits in the column named by its `columnId` (or, when that is missing or
//! unknown, the column of its `status`: `todo`, `in_progress`, `done`) and cards are ordered by
//! the order of their blocks on the page. Everything this app adds is optional keys on that
//! object (`groupBy`, `sort`, `showDone`) and on each column (`limit`, `collapsed`, `hidden`);
//! edits work on the stored object itself so unknown keys and key order survive, and a board
//! nobody edits is never rewritten (v1 export and import keep its bytes).
//!
//! No GPUI types: everything here is unit-tested.

use std::cmp::Ordering;

use folio_store::TaskPriority;
use serde_json::{Map, Value};

use crate::task_block::{self, Edit, Status, TaskData};

/// The three columns of a new board (the old app's `defaultColumns`): id, title (empty: the default one of the
/// current language, see `Column::label`), colour.
pub const DEFAULT_COLUMNS: [(&str, &str, u32); 3] =
    [("todo", "", 0xFF90A4AE), ("in_progress", "", 0xFF42A5F5), ("done", "", 0xFF66BB6A)];

// ------------------------------------------------------------------ configuration

/// One column of the board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    pub id: String,
    /// As stored; empty means "the default title of this id".
    pub title: String,
    /// `colorArgb` as stored.
    pub color: Option<u32>,
    /// Work-in-progress limit: it only warns, a drop is never refused.
    pub limit: Option<u32>,
    pub collapsed: bool,
    pub hidden: bool,
}

impl Column {
    /// What the header shows: the title, or the default one of a default column.
    pub fn label(&self) -> String {
        if !self.title.trim().is_empty() {
            return self.title.trim().to_string();
        }
        match task_block::column_status(&self.id) {
            Some(Status::Todo) => folio_i18n::tr_static!("views-kanban-col-todo"),
            Some(Status::InProgress) => folio_i18n::tr_static!("views-kanban-col-doing"),
            Some(Status::Done) => folio_i18n::tr_static!("views-kanban-col-done"),
            None => folio_i18n::tr_static!("views-kanban-col-generic"),
        }
        .to_string()
    }
}

/// What the cards are grouped by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Status,
    Priority,
    Assignee,
    Tag,
    /// Tasks screen only.
    Due,
    /// Tasks screen only.
    Page,
}

impl Group {
    pub fn stored(self) -> &'static str {
        match self {
            Group::Status => "status",
            Group::Priority => "priority",
            Group::Assignee => "assignee",
            Group::Tag => "tag",
            Group::Due => "due",
            Group::Page => "page",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "priority" => Group::Priority,
            "assignee" => Group::Assignee,
            "tag" => Group::Tag,
            "due" => Group::Due,
            "page" => Group::Page,
            _ => Group::Status,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Group::Status => folio_i18n::tr_static!("views-kanban-group-status"),
            Group::Priority => folio_i18n::tr_static!("views-kanban-group-priority"),
            Group::Assignee => folio_i18n::tr_static!("views-kanban-group-assignee"),
            Group::Tag => folio_i18n::tr_static!("views-kanban-group-tag"),
            Group::Due => folio_i18n::tr_static!("views-kanban-group-due"),
            Group::Page => folio_i18n::tr_static!("views-kanban-group-page"),
        }
    }

    /// The choices of a board inside a page.
    pub const BLOCK: [Group; 4] = [Group::Status, Group::Priority, Group::Assignee, Group::Tag];
    /// The choices of the board in the Tasks screen.
    pub const HUB: [Group; 4] = [Group::Status, Group::Due, Group::Page, Group::Priority];
}

/// How the cards of a lane are ordered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sort {
    /// The order of the blocks on the page (what dragging changes).
    Manual,
    Due,
    Priority,
    Title,
}

impl Sort {
    pub const ALL: [Sort; 4] = [Sort::Manual, Sort::Due, Sort::Priority, Sort::Title];

    pub fn stored(self) -> &'static str {
        match self {
            Sort::Manual => "manual",
            Sort::Due => "due",
            Sort::Priority => "priority",
            Sort::Title => "title",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "due" => Sort::Due,
            "priority" => Sort::Priority,
            "title" => Sort::Title,
            _ => Sort::Manual,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Sort::Manual => folio_i18n::tr_static!("views-kanban-sort-manual"),
            Sort::Due => folio_i18n::tr_static!("views-kanban-group-due"),
            Sort::Priority => folio_i18n::tr_static!("views-kanban-group-priority"),
            Sort::Title => folio_i18n::tr_static!("views-kanban-sort-title"),
        }
    }
}

/// The filter pills of the header.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Preset {
    All,
    Open,
    Done,
    DueToday,
    ThisWeek,
    Overdue,
}

impl Preset {
    pub const ALL: [Preset; 6] = [Preset::All, Preset::Open, Preset::Done, Preset::DueToday, Preset::ThisWeek, Preset::Overdue];

    pub fn label(self) -> &'static str {
        match self {
            Preset::All => folio_i18n::tr_static!("views-kanban-preset-all"),
            Preset::Open => folio_i18n::tr_static!("views-kanban-preset-open"),
            Preset::Done => folio_i18n::tr_static!("views-kanban-preset-done"),
            Preset::DueToday => folio_i18n::tr_static!("views-kanban-preset-due-today"),
            Preset::ThisWeek => folio_i18n::tr_static!("views-kanban-preset-this-week"),
            Preset::Overdue => folio_i18n::tr_static!("views-kanban-preset-overdue"),
        }
    }

    /// Does `c` pass? `today` is `YYYY-MM-DD`, `week_end` the Sunday of this week (same format).
    pub fn matches(self, c: &Card, today: &str, week_end: &str) -> bool {
        let due = c.data.due_date();
        let due = due.as_deref();
        let done = c.data.done();
        match self {
            Preset::All => true,
            Preset::Open => !done,
            Preset::Done => done,
            Preset::DueToday => !done && due == Some(today),
            Preset::ThisWeek => !done && due.is_some_and(|d| d >= today && d <= week_end),
            Preset::Overdue => !done && due.is_some_and(|d| d < today),
        }
    }
}

/// The board's stored configuration, read leniently (the old app's `tryParse`: no usable columns
/// or repeated ids give the three default columns).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub columns: Vec<Column>,
    pub group: Group,
    pub sort: Sort,
    /// `showDone`: tasks with status `done` are listed (default yes).
    pub show_done: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self { columns: default_columns(), group: Group::Status, sort: Sort::Manual, show_done: true }
    }
}

fn default_columns() -> Vec<Column> {
    DEFAULT_COLUMNS
        .iter()
        .map(|(id, _, color)| Column { id: (*id).into(), title: String::new(), color: Some(*color), limit: None, collapsed: false, hidden: false })
        .collect()
}

fn column_from(v: &Value) -> Option<Column> {
    let o = v.as_object()?;
    let id = o.get("id")?.as_str()?.trim();
    if id.is_empty() {
        return None;
    }
    Some(Column {
        id: id.to_string(),
        title: o.get("title").and_then(Value::as_str).unwrap_or("").to_string(),
        color: o.get("colorArgb").and_then(Value::as_f64).map(|n| n as i64 as u32),
        limit: o.get("limit").and_then(Value::as_u64).filter(|n| *n > 0).map(|n| n as u32),
        collapsed: o.get("collapsed").and_then(Value::as_bool) == Some(true),
        hidden: o.get("hidden").and_then(Value::as_bool) == Some(true),
    })
}

fn object_of(raw: &str) -> Option<Map<String, Value>> {
    if raw.trim().is_empty() {
        return Some(Map::new());
    }
    match serde_json::from_str::<Value>(raw).ok()? {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

/// Read a `kanban` block's text. Never fails: text that is not an object reads as a new board.
pub fn parse_config(raw: &str) -> Config {
    let Some(m) = object_of(raw) else { return Config::default() };
    let cols: Vec<Column> = m.get("columns").and_then(Value::as_array).map(|a| a.iter().filter_map(column_from).collect()).unwrap_or_default();
    let mut ids: Vec<&str> = cols.iter().map(|c| c.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    let columns = if cols.is_empty() || ids.len() != cols.len() { default_columns() } else { cols };
    Config {
        columns,
        group: m.get("groupBy").and_then(Value::as_str).map(Group::parse).filter(|g| Group::BLOCK.contains(g)).unwrap_or(Group::Status),
        sort: m.get("sort").and_then(Value::as_str).map(Sort::parse).unwrap_or(Sort::Manual),
        show_done: m.get("showDone").and_then(Value::as_bool) != Some(false),
    }
}

/// A change to the board's configuration.
#[derive(Clone, Debug, PartialEq)]
pub enum ConfigEdit {
    AddColumn { id: String, title: String, color: u32 },
    RemoveColumn(String),
    Rename(String, String),
    Recolor(String, u32),
    /// `None` removes the limit.
    Limit(String, Option<u32>),
    Collapse(String, bool),
    Hide(String, bool),
    /// Move a column one place left (`-1`) or right (`1`).
    Shift(String, i32),
    Group(Group),
    Sort(Sort),
    ShowDone(bool),
}

/// The block text with `edit` applied. Works on the stored object (unknown keys and their order
/// are kept); the first edit of a new or unusable board writes the old app's full default shape.
pub fn edit_config(raw: &str, edit: &ConfigEdit) -> Option<String> {
    let mut m = object_of(raw)?;
    if raw.trim().is_empty() {
        m.insert("v".into(), Value::from(2));
        m.insert("includeSimpleTodos".into(), Value::Bool(true));
        m.insert("viewMode".into(), Value::from("kanban"));
    }
    // Make the effective columns explicit before touching them.
    let usable = {
        let stored: Vec<Column> = m.get("columns").and_then(Value::as_array).map(|a| a.iter().filter_map(column_from).collect()).unwrap_or_default();
        let mut ids: Vec<&str> = stored.iter().map(|c| c.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        !stored.is_empty() && ids.len() == stored.len()
    };
    if !usable {
        let cols = default_columns().into_iter().map(|c| column_json(&c)).collect();
        m.insert("columns".into(), Value::Array(cols));
    }
    match edit {
        ConfigEdit::Group(g) => {
            m.insert("groupBy".into(), Value::from(g.stored()));
        }
        ConfigEdit::Sort(s) => {
            m.insert("sort".into(), Value::from(s.stored()));
        }
        ConfigEdit::ShowDone(on) => {
            if *on {
                m.shift_remove("showDone");
            } else {
                m.insert("showDone".into(), Value::Bool(false));
            }
        }
        other => {
            let arr = m.get_mut("columns")?.as_array_mut()?;
            edit_columns(arr, other)?;
        }
    }
    serde_json::to_string(&Value::Object(m)).ok()
}

fn column_json(c: &Column) -> Value {
    let mut o = Map::new();
    o.insert("id".into(), Value::from(c.id.as_str()));
    o.insert("title".into(), Value::from(c.title.as_str()));
    if let Some(col) = c.color {
        o.insert("colorArgb".into(), Value::from(col as i64));
    }
    Value::Object(o)
}

fn find(arr: &[Value], id: &str) -> Option<usize> {
    arr.iter().position(|v| v.get("id").and_then(Value::as_str).map(str::trim) == Some(id))
}

fn set_flag(o: &mut Map<String, Value>, key: &str, on: bool) {
    if on {
        o.insert(key.into(), Value::Bool(true));
    } else {
        o.shift_remove(key);
    }
}

fn edit_columns(arr: &mut Vec<Value>, edit: &ConfigEdit) -> Option<()> {
    match edit {
        ConfigEdit::AddColumn { id, title, color } => {
            if find(arr, id).is_some() {
                return None;
            }
            arr.push(column_json(&Column { id: id.clone(), title: title.clone(), color: Some(*color), limit: None, collapsed: false, hidden: false }));
        }
        ConfigEdit::RemoveColumn(id) => {
            // A board keeps at least one column.
            if arr.len() <= 1 {
                return None;
            }
            arr.remove(find(arr, id)?);
        }
        ConfigEdit::Shift(id, by) => {
            let i = find(arr, id)?;
            let j = i as i32 + by;
            if j < 0 || j as usize >= arr.len() {
                return None;
            }
            arr.swap(i, j as usize);
        }
        ConfigEdit::Rename(id, t) => {
            let i = find(arr, id)?;
            arr[i].as_object_mut()?.insert("title".into(), Value::from(t.trim()));
        }
        ConfigEdit::Recolor(id, c) => {
            let i = find(arr, id)?;
            arr[i].as_object_mut()?.insert("colorArgb".into(), Value::from(*c as i64));
        }
        ConfigEdit::Limit(id, n) => {
            let i = find(arr, id)?;
            let o = arr[i].as_object_mut()?;
            match n.filter(|n| *n > 0) {
                Some(n) => {
                    o.insert("limit".into(), Value::from(n));
                }
                None => {
                    o.shift_remove("limit");
                }
            }
        }
        ConfigEdit::Collapse(id, on) => {
            let i = find(arr, id)?;
            set_flag(arr[i].as_object_mut()?, "collapsed", *on);
        }
        ConfigEdit::Hide(id, on) => {
            let i = find(arr, id)?;
            set_flag(arr[i].as_object_mut()?, "hidden", *on);
        }
        ConfigEdit::Group(_) | ConfigEdit::Sort(_) | ConfigEdit::ShowDone(_) => return None,
    }
    Some(())
}

/// A fresh column id like the old app's (`col_<microseconds>`); `n` keeps ids apart in a test.
pub fn new_column_id(micros: u128) -> String {
    format!("col_{micros}")
}

// ------------------------------------------------------------------ cards

/// One task as the board sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    /// The task block's id (stable across edits and moves).
    pub key: String,
    pub data: TaskData,
    /// Tasks screen: the page the task lives on (id, title).
    pub page: Option<(String, String)>,
}

/// The column a card sits in, as an index into `columns` (an unknown column falls back to the
/// status' column, then to the first one: a card is never lost).
pub fn column_of(card: &Card, columns: &[Column]) -> usize {
    column_index(card.data.column.as_deref(), card.data.status, columns)
}

/// [`column_of`] from what the task stores.
pub fn column_index(column: Option<&str>, status: Status, columns: &[Column]) -> usize {
    let by_alias = |id: &str| -> Option<usize> {
        if let Some(i) = columns.iter().position(|c| c.id == id) {
            return Some(i);
        }
        let st = task_block::column_status(id)?;
        columns.iter().position(|c| task_block::column_status(&c.id) == Some(st))
    };
    column.and_then(by_alias).or_else(|| by_alias(status.stored())).unwrap_or(0)
}

/// The column that stands for `status` on this board, if there is one.
pub fn column_for_status(columns: &[Column], status: Status) -> Option<&Column> {
    columns.iter().find(|c| c.id == status.stored()).or_else(|| columns.iter().find(|c| task_block::column_status(&c.id) == Some(status)))
}

// ------------------------------------------------------------------ lanes

/// Where a lane's colour comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    /// A stored `colorArgb`.
    Argb(u32),
    Neutral,
    Danger,
    Warning,
    Info,
    Success,
}

/// Work-in-progress state of a lane with a limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wip {
    None,
    /// `count` of `limit`.
    Under { count: usize, limit: u32 },
    Reached { limit: u32 },
    Over { by: usize },
}

pub fn wip(count: usize, limit: Option<u32>) -> Wip {
    match limit {
        None => Wip::None,
        Some(l) if count > l as usize => Wip::Over { by: count - l as usize },
        Some(l) if count == l as usize => Wip::Reached { limit: l },
        Some(l) => Wip::Under { count, limit: l },
    }
}

/// A group of cards: a column when grouped by status, otherwise one value of the grouping field.
#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    pub key: String,
    pub label: String,
    pub tint: Tint,
    /// Indices into the card slice, in display order.
    pub cards: Vec<usize>,
    /// Cards of the lane before the filter (what the limit counts).
    pub total: usize,
    pub limit: Option<u32>,
    pub collapsed: bool,
    /// Can a card be dropped here (the drop writes the lane's value into the task)?
    pub droppable: bool,
    /// A column of the board (can be renamed, recoloured, moved, deleted).
    pub column: bool,
}

impl Lane {
    pub fn wip(&self) -> Wip {
        wip(self.total, self.limit)
    }
}

/// Everything that decides which cards are shown and how they are split.
#[derive(Clone, Debug)]
pub struct View<'a> {
    pub cfg: &'a Config,
    pub group: Group,
    pub sort: Sort,
    pub preset: Preset,
    pub show_done: bool,
    /// Local date `YYYY-MM-DD` and the Sunday of its week.
    pub today: &'a str,
    pub week_end: &'a str,
    /// Day count of `today` (for the due-date lanes).
    pub today_day: i64,
}

const PRIORITIES: [(&str, &str); 5] = [("highest", "views-tasks-prio-highest"), ("high", "views-tasks-prio-high"), ("medium", "views-tasks-prio-medium"), ("low", "views-tasks-prio-low"), ("lowest", "views-tasks-prio-lowest")];

/// Stored name of a priority (what `Edit::Priority` takes).
pub fn priority_key(p: TaskPriority) -> &'static str {
    match p {
        TaskPriority::Highest => "highest",
        TaskPriority::High => "high",
        TaskPriority::Medium => "medium",
        TaskPriority::Low => "low",
        TaskPriority::Lowest => "lowest",
    }
}

fn priority_rank(p: Option<TaskPriority>) -> u8 {
    match p {
        Some(TaskPriority::Highest) => 0,
        Some(TaskPriority::High) => 1,
        Some(TaskPriority::Medium) => 2,
        Some(TaskPriority::Low) => 3,
        Some(TaskPriority::Lowest) => 4,
        None => 5,
    }
}

/// Due-date lane of a task.
fn due_key(c: &Card, v: &View) -> &'static str {
    let Some(d) = c.data.due_date() else { return "none" };
    let d = d.as_str();
    if c.data.done() {
        return "done";
    }
    if d < v.today {
        "overdue"
    } else if d == v.today {
        "today"
    } else if folio_core::calendar::date::parse_iso(d) == Some(v.today_day + 1) {
        "tomorrow"
    } else if d <= v.week_end {
        "week"
    } else {
        "later"
    }
}

const DUE_LANES: [(&str, &str); 7] = [
    ("overdue", "views-kanban-preset-overdue"),
    ("today", "common-today"),
    ("tomorrow", "common-tomorrow"),
    ("week", "views-kanban-preset-this-week"),
    ("later", "views-kanban-lane-later"),
    ("none", "views-kanban-lane-no-date"),
    ("done", "views-kanban-preset-done"),
];

fn cmp_cards(a: &Card, b: &Card, sort: Sort, ia: usize, ib: usize) -> Ordering {
    let by_title = || folio_core::fold(&a.data.title).cmp(&folio_core::fold(&b.data.title));
    match sort {
        Sort::Manual => ia.cmp(&ib),
        Sort::Due => match (a.data.due_date(), b.data.due_date()) {
            (Some(x), Some(y)) => x.cmp(&y).then_with(by_title),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => ia.cmp(&ib),
        },
        Sort::Priority => priority_rank(a.data.priority).cmp(&priority_rank(b.data.priority)).then(ia.cmp(&ib)),
        Sort::Title => by_title().then(ia.cmp(&ib)),
    }
}

fn passes(c: &Card, v: &View) -> bool {
    (v.show_done || !c.data.done()) && v.preset.matches(c, v.today, v.week_end)
}

fn push_lane(lanes: &mut Vec<Lane>, key: &str, label: String, tint: Tint, droppable: bool) {
    lanes.push(Lane { key: key.to_string(), label, tint, cards: Vec::new(), total: 0, limit: None, collapsed: false, droppable, column: false });
}

/// Split `cards` into lanes for `view`. Cards keep their incoming order when sorting by
/// folio_i18n::tr_static!("views-kanban-sort-manual"); a card with several tags is listed under each of them.
pub fn build_lanes(cards: &[Card], v: &View) -> Vec<Lane> {
    let shown: Vec<usize> = (0..cards.len()).filter(|&i| passes(&cards[i], v)).collect();
    let mut lanes: Vec<Lane> = Vec::new();
    match v.group {
        Group::Status => {
            for c in v.cfg.columns.iter().filter(|c| !c.hidden) {
                push_lane(&mut lanes, &c.id, c.label(), c.color.map_or(Tint::Neutral, Tint::Argb), true);
                let l = lanes.last_mut().unwrap();
                (l.limit, l.collapsed, l.column) = (c.limit, c.collapsed, true);
            }
        }
        Group::Priority => {
            for (k, label) in PRIORITIES {
                let used = cards.iter().any(|c| c.data.priority.map(priority_key) == Some(k));
                if used || matches!(k, "high" | "medium" | "low") {
                    let tint = match k {
                        "highest" | "high" => Tint::Warning,
                        "medium" => Tint::Info,
                        _ => Tint::Neutral,
                    };
                    push_lane(&mut lanes, k, folio_i18n::tr_static(label).into(), tint, true);
                }
            }
            push_lane(&mut lanes, "none", folio_i18n::tr!("views-kanban-lane-no-priority").into(), Tint::Neutral, true);
        }
        Group::Assignee => {
            let mut names: Vec<&str> = cards.iter().filter_map(|c| c.data.assignee.as_deref()).collect();
            names.sort_by_key(|n| folio_core::fold(n));
            names.dedup();
            for n in names {
                push_lane(&mut lanes, n, n.to_string(), Tint::Info, true);
            }
            push_lane(&mut lanes, "", folio_i18n::tr!("views-kanban-lane-unassigned").into(), Tint::Neutral, true);
        }
        Group::Tag => {
            let mut tags: Vec<&str> = cards.iter().flat_map(|c| c.data.tags.iter().map(String::as_str)).collect();
            tags.sort_by_key(|t| folio_core::fold(t));
            tags.dedup();
            for t in tags {
                push_lane(&mut lanes, t, format!("#{t}"), Tint::Info, true);
            }
            push_lane(&mut lanes, "", folio_i18n::tr!("views-kanban-lane-no-tag").into(), Tint::Neutral, true);
        }
        Group::Due => {
            for (k, label) in DUE_LANES {
                let tint = match k {
                    "overdue" => Tint::Danger,
                    "today" => Tint::Warning,
                    "done" => Tint::Success,
                    _ => Tint::Neutral,
                };
                // Overdue and done are results, not places to drop a card.
                push_lane(&mut lanes, k, folio_i18n::tr_static(label).into(), tint, !matches!(k, "overdue" | "done"));
            }
        }
        Group::Page => {
            // Pages in order of first appearance; read-only (moving a task to another page by
            // drop is not supported).
            let mut seen: Vec<&str> = Vec::new();
            for c in cards {
                if let Some((id, title)) = &c.page
                    && !seen.contains(&id.as_str())
                {
                    seen.push(id);
                    let label = if title.trim().is_empty() { folio_i18n::tr!("common-untitled").to_string() } else { title.clone() };
                    push_lane(&mut lanes, id, label, Tint::Neutral, false);
                }
            }
        }
    }
    for i in 0..cards.len() {
        let c = &cards[i];
        let keys: Vec<String> = match v.group {
            Group::Status => vec![v.cfg.columns.get(column_of(c, &v.cfg.columns)).map(|c| c.id.clone()).unwrap_or_default()],
            Group::Priority => vec![c.data.priority.map_or("none", priority_key).to_string()],
            Group::Assignee => vec![c.data.assignee.clone().unwrap_or_default()],
            Group::Tag if c.data.tags.is_empty() => vec![String::new()],
            Group::Tag => c.data.tags.clone(),
            Group::Due => vec![due_key(c, v).to_string()],
            Group::Page => vec![c.page.as_ref().map(|p| p.0.clone()).unwrap_or_default()],
        };
        let visible = shown.binary_search(&i).is_ok();
        for k in keys {
            if let Some(l) = lanes.iter_mut().find(|l| l.key == k) {
                l.total += 1;
                if visible {
                    l.cards.push(i);
                }
            }
        }
    }
    for l in &mut lanes {
        l.cards.sort_by(|&a, &b| cmp_cards(&cards[a], &cards[b], v.sort, a, b));
    }
    lanes
}

// ------------------------------------------------------------------ drops

/// Where a dropped card goes relative to another one (by key), when the order is manual.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Before(String),
    After(String),
}

/// What a drop changes: edits to the task and, for manual order, where its block goes.
#[derive(Clone, Debug, PartialEq)]
pub struct DropPlan {
    pub key: String,
    pub edits: Vec<Edit>,
    pub place: Option<Place>,
}

/// The date a due-date lane stands for (`None` removes the date).
fn due_for_lane(lane: &str, today_day: i64) -> Option<Option<String>> {
    Some(match lane {
        "today" => Some(task_block::iso_in(today_day, 0)),
        "tomorrow" => Some(task_block::iso_in(today_day, 1)),
        "week" => Some(task_block::iso_in(today_day, 2)),
        "later" => Some(task_block::next_week(today_day)),
        "none" => None,
        _ => return None,
    })
}

/// What dropping card `key` into lane `to` at position `index` of that lane (counted without the
/// card itself) changes. `from` is the lane the card was taken from (it matters for tags: the
/// card leaves one tag for another). `None`: nothing would change.
pub fn plan_drop(cards: &[Card], lanes: &[Lane], v: &View, key: &str, from: &str, to: &str, index: usize) -> Option<DropPlan> {
    let target = lanes.iter().find(|l| l.key == to)?;
    if !target.droppable {
        return None;
    }
    let ci = cards.iter().position(|c| c.key == key)?;
    let card = &cards[ci];
    let mut edits: Vec<Edit> = Vec::new();
    let moved_lane = from != to;
    match v.group {
        Group::Status if moved_lane || column_of(card, &v.cfg.columns) != v.cfg.columns.iter().position(|c| c.id == to).unwrap_or(0) => {
            edits.push(Edit::Column { id: to.to_string(), status: task_block::column_status(to) });
        }
        Group::Priority if moved_lane => {
            edits.push(Edit::Priority(PRIORITIES.iter().find(|(k, _)| *k == to).map(|(k, _)| *k)));
        }
        Group::Assignee if moved_lane => {
            edits.push(Edit::Assignee(Some(to.to_string()).filter(|s| !s.is_empty())));
        }
        Group::Tag if moved_lane => {
            if !from.is_empty() {
                edits.push(Edit::TagRemove(from.to_string()));
            }
            if !to.is_empty() {
                edits.push(Edit::TagAdd(to.to_string()));
            }
        }
        Group::Due if moved_lane => {
            edits.push(Edit::Due(due_for_lane(to, v.today_day)?));
        }
        _ => {}
    }
    // Drop edits that would not change the task (the card already has that value).
    let base = serde_json::to_string(&card_json(card)).unwrap_or_default();
    let before = task_block::parse(&base);
    edits.retain(|e| task_block::apply(&base, e).is_none_or(|new| task_block::parse(&new) != before));
    let place = if v.sort == Sort::Manual {
        let others: Vec<&Card> = target.cards.iter().map(|&i| &cards[i]).filter(|c| c.key != key).collect();
        match others.get(index) {
            Some(c) => Some(Place::Before(c.key.clone())),
            None => others.last().map(|c| Place::After(c.key.clone())),
        }
    } else {
        None
    };
    if edits.is_empty() && place.is_none() {
        return None;
    }
    Some(DropPlan { key: key.to_string(), edits, place })
}

/// A minimal task object carrying the fields the drop edits touch, to see whether an edit
/// changes anything.
fn card_json(c: &Card) -> Value {
    let mut o = Map::new();
    o.insert("title".into(), Value::from(c.data.title.as_str()));
    o.insert("status".into(), Value::from(c.data.status.stored()));
    if let Some(col) = &c.data.column {
        o.insert("columnId".into(), Value::from(col.as_str()));
    }
    if let Some(p) = c.data.priority {
        o.insert("priority".into(), Value::from(priority_key(p)));
    }
    if let Some(d) = &c.data.due {
        o.insert("dueDate".into(), Value::from(d.as_str()));
    }
    if let Some(a) = &c.data.assignee {
        o.insert("assignee".into(), Value::from(a.as_str()));
    }
    o.insert("tags".into(), Value::Array(c.data.tags.iter().map(|t| Value::from(t.as_str())).collect()));
    Value::Object(o)
}

/// A keyboard direction (Alt + arrow on a focused card).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// Alt + arrow on card `key` sitting in lane `from`: the target lane and position for
/// [`plan_drop`]. Left and right go to the neighbouring lane that accepts drops (keeping the
/// position as far as it fits), up and down reorder inside the lane (manual order only).
pub fn key_move(cards: &[Card], lanes: &[Lane], v: &View, key: &str, from: &str, dir: Dir) -> Option<DropPlan> {
    let li = lanes.iter().position(|l| l.key == from)?;
    let pos = lanes[li].cards.iter().position(|&i| cards[i].key == key)?;
    let (to, index) = match dir {
        Dir::Up | Dir::Down => {
            if v.sort != Sort::Manual {
                return None;
            }
            let n = lanes[li].cards.len();
            let new = if dir == Dir::Up { pos.checked_sub(1)? } else { (pos + 1 < n).then_some(pos + 1)? };
            (from, new)
        }
        Dir::Left | Dir::Right => {
            let mut j = li as isize;
            let step = if dir == Dir::Left { -1 } else { 1 };
            loop {
                j += step;
                let l = lanes.get(usize::try_from(j).ok()?)?;
                if l.droppable {
                    break (l.key.as_str(), pos.min(l.cards.len()));
                }
            }
        }
    };
    plan_drop(cards, lanes, v, key, from, to, index)
}

/// The toggles of the quick-complete circle: what makes the card done, or open again. A board
/// with a "done" column moves the card there (and back to "todo"), keeping columns and status
/// in step like the old app's `withKanbanColumn`.
pub fn toggle_done_edits(cfg: &Config, card: &Card) -> Vec<Edit> {
    let done = card.data.done();
    let target = if done { Status::Todo } else { Status::Done };
    let current = column_of(card, &cfg.columns);
    let current_status = cfg.columns.get(current).and_then(|c| task_block::column_status(&c.id));
    match column_for_status(&cfg.columns, target) {
        // Only move cards that sit in a default column; a custom one stays where it is.
        Some(col) if current_status.is_some() || card.data.column.is_none() => {
            vec![Edit::Column { id: col.id.clone(), status: Some(target) }]
        }
        _ => vec![Edit::Status(target)],
    }
}

/// A new task's text with `edits` applied to the minimal old shape.
pub fn new_task_text(title: &str, edits: &[Edit]) -> Option<String> {
    let mut text = task_block::apply("", &Edit::Title(title.to_string()))?;
    for e in edits {
        text = task_block::apply(&text, e)?;
    }
    Some(text)
}

/// The edits a card created inside lane `lane` starts with (so it shows up there).
pub fn edits_for_new_card(group: Group, lane: &str, today_day: i64) -> Vec<Edit> {
    match group {
        Group::Status => vec![Edit::Column { id: lane.to_string(), status: task_block::column_status(lane) }],
        Group::Priority => PRIORITIES.iter().find(|(k, _)| *k == lane).map(|(k, _)| vec![Edit::Priority(Some(*k))]).unwrap_or_default(),
        Group::Assignee if !lane.is_empty() => vec![Edit::Assignee(Some(lane.to_string()))],
        Group::Tag if !lane.is_empty() => vec![Edit::TagAdd(lane.to_string())],
        Group::Due => due_for_lane(lane, today_day).map(|d| vec![Edit::Due(d)]).unwrap_or_default(),
        _ => Vec::new(),
    }
}

// ------------------------------------------------------------------ pointer geometry

/// Which lane the pointer is over: the one whose horizontal span holds `x`, else the nearest
/// (a pointer beyond the first or last lane still means that lane). `spans` are `(left, right)`.
pub fn lane_at(spans: &[(f32, f32)], x: f32) -> Option<usize> {
    if spans.is_empty() {
        return None;
    }
    let dist = |s: &(f32, f32)| if x < s.0 { s.0 - x } else if x > s.1 { x - s.1 } else { 0. };
    spans.iter().enumerate().min_by(|a, b| dist(a.1).total_cmp(&dist(b.1))).map(|(i, _)| i)
}

/// Position of the pointer among the cards of a lane: the number of cards whose vertical middle
/// is above `y`. `mids` are the middles of the cards (without the dragged one), top to bottom.
pub fn target_index(mids: &[f32], y: f32) -> usize {
    mids.iter().take_while(|&&m| m < y).count()
}

/// How fast to scroll while the pointer is within `zone` px of the edge of `[lo, hi]`: negative
/// towards `lo`, positive towards `hi`, up to `max` px per tick; zero in the middle.
pub fn edge_scroll(pos: f32, lo: f32, hi: f32, zone: f32, max: f32) -> f32 {
    if pos < lo + zone {
        -(((lo + zone - pos) / zone).clamp(0., 1.) * max)
    } else if pos > hi - zone {
        ((pos - (hi - zone)) / zone).clamp(0., 1.) * max
    } else {
        0.
    }
}

/// The direction an Alt + key press stands for.
pub fn dir_for_key(key: &str, alt: bool, ctrl: bool, shift: bool) -> Option<Dir> {
    if !alt || ctrl || shift {
        return None;
    }
    match key {
        "left" => Some(Dir::Left),
        "right" => Some(Dir::Right),
        "up" => Some(Dir::Up),
        "down" => Some(Dir::Down),
        _ => None,
    }
}

// ------------------------------------------------------------------ moving blocks

/// Where a block run goes when a dragged task is placed next to `anchor`: the insertion index
/// (a position in the list before the move) or `None` when the block would stay where it is.
/// `from..from_end` is the moved block with its children, `anchor..anchor_end` the block it is
/// placed next to.
pub fn insertion_index(from: usize, from_end: usize, anchor: usize, anchor_end: usize, before: bool) -> Option<usize> {
    let to = if before { anchor } else { anchor_end };
    // Inside or right at the edges of its own run: nothing moves.
    if (from..=from_end).contains(&to) {
        return None;
    }
    Some(to)
}

/// The run `lo..hi` of `blocks` after moving `from..end` to `to` (see [`insertion_index`]);
/// returns `(lo, hi, new content of that run)`, which a single splice can swap in (one undo step).
pub fn moved_run<T: Clone>(blocks: &[T], from: usize, end: usize, to: usize) -> Option<(usize, usize, Vec<T>)> {
    if from >= end || end > blocks.len() || to > blocks.len() || (from..=end).contains(&to) {
        return None;
    }
    let (lo, hi) = (from.min(to), end.max(to));
    let mut run: Vec<T> = blocks[lo..hi].to_vec();
    let chunk: Vec<T> = blocks[from..end].to_vec();
    let at = if to < from {
        run.drain(from - lo..end - lo);
        to - lo
    } else {
        run.drain(0..end - from);
        to - end
    };
    run.splice(at..at, chunk);
    Some((lo, hi, run))
}

#[cfg(test)]
mod tests;
