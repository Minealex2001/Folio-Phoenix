//! What a task and a board remember of a service, inside their own stored JSON.
//!
//! A task keeps the old app's `external` object (`provider`, `issueId`, `issueKey`, `cloudId`: the connection) and,
//! in `seen`, each field as it was in the two places the last time they agreed. Comparing with it tells which side
//! changed, field by field: a title changed here and a status changed there do not get in each other's way. Only
//! when both changed the same field, and not to the same thing, there is a [`Clash`], and the card asks.

use folio_interop::kanban::{self, Column};
use folio_interop::task_block::{self, Edit, Status, TaskData};
use folio_store::TaskPriority;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::{Change, Item, Place, Service};

// ------------------------------------------------------------------ the board

/// Where a board's tasks come from.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    /// The connection, which is of one person: the rest see the cards and do not sync them.
    pub conn: String,
    pub service: Service,
    pub place: Place,
    /// Bring pull (merge) requests too.
    pub pulls: bool,
    /// Make there the cards that are new here.
    pub create: bool,
    /// Column id → state id.
    pub map: Vec<(String, String)>,
    /// The latest change seen, by the service's clock. `None`: never synced.
    pub since: Option<i64>,
    /// Tasks that were here before `create` was turned on, or whose issue is gone: they stay only here.
    pub apart: Vec<String>,
}

impl Link {
    pub fn state_of(&self, column: &str) -> Option<&str> {
        self.map.iter().find(|(c, _)| c == column).map(|(_, s)| s.as_str())
    }
}

fn object(raw: &str) -> Option<Map<String, Value>> {
    match serde_json::from_str(raw).ok()? {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

fn text_of(m: &Map<String, Value>, k: &str) -> Option<String> {
    m.get(k)?.as_str().map(str::to_string)
}

pub fn link(board: &str) -> Option<Link> {
    let m = object(board)?;
    let l = m.get("link")?.as_object()?;
    let names = |k: &str| l.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
    Some(Link {
        conn: text_of(l, "conn")?,
        service: Service::parse(l.get("service")?.as_str()?)?,
        place: Place { id: text_of(l, "place")?, name: text_of(l, "name").unwrap_or_default() },
        pulls: l.get("pulls").and_then(Value::as_bool) == Some(true),
        create: l.get("create").and_then(Value::as_bool) == Some(true),
        map: l.get("map").and_then(Value::as_object).map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect()).unwrap_or_default(),
        since: l.get("since").and_then(Value::as_i64),
        apart: names("apart"),
    })
}

/// The board's text with this link, or without any.
pub fn with_link(board: &str, link: Option<&Link>) -> Option<String> {
    // A board nobody touched yet gets its columns written, or the link would point at nothing.
    let full = if object(board).is_some_and(|m| m.contains_key("columns")) { board.to_string() } else { kanban::edit_config(board, &kanban::ConfigEdit::ShowDone(true))? };
    let mut m = object(&full)?;
    match link {
        None => {
            m.shift_remove("link");
        }
        Some(l) => {
            let map: Map<String, Value> = l.map.iter().map(|(c, s)| (c.clone(), Value::from(s.as_str()))).collect();
            let mut v = json!({"conn": l.conn, "service": l.service.id(), "place": l.place.id, "name": l.place.name, "map": map});
            let o = v.as_object_mut()?;
            if l.pulls {
                o.insert("pulls".into(), true.into());
            }
            if l.create {
                o.insert("create".into(), true.into());
            }
            if let Some(s) = l.since {
                o.insert("since".into(), s.into());
            }
            if !l.apart.is_empty() {
                o.insert("apart".into(), json!(l.apart));
            }
            m.insert("link".into(), v);
        }
    }
    serde_json::to_string(&m).ok()
}

/// The state each column most likely stands for.
pub fn guess(columns: &[Column], states: &[crate::State]) -> Vec<(String, String)> {
    let doing = ["doing", "in progress", "wip", "en curso", "in review", "started"];
    let norm = |s: &str| s.trim().to_lowercase();
    columns
        .iter()
        .filter_map(|c| {
            let name = norm(&c.label());
            let by_name = states.iter().find(|s| norm(&s.name) == name);
            let status = task_block::column_status(&c.id);
            let by_meaning = || states.iter().find(|s| status.is_some() && s.means == status);
            let by_word = || (status == Some(Status::InProgress)).then(|| states.iter().find(|s| s.means.is_none() && doing.iter().any(|d| norm(&s.name).contains(d)))).flatten();
            by_name.or_else(by_meaning).or_else(by_word).map(|s| (c.id.clone(), s.id.clone()))
        })
        .collect()
}

// ------------------------------------------------------------------ the task

/// A task's other half.
#[derive(Clone, Debug, PartialEq)]
pub struct Ext {
    pub service: Service,
    pub id: String,
    pub key: String,
    pub conn: String,
    pub url: String,
    pub pull: bool,
    pub clash: Option<Clash>,
}

/// What it says there of the fields both sides changed.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Clash {
    pub title: Option<String>,
    /// `(id, name)`.
    pub state: Option<(String, String)>,
    pub priority: Option<Option<TaskPriority>>,
    pub due: Option<Option<String>>,
    /// Markdown.
    pub body: Option<String>,
}

impl Clash {
    pub fn is_empty(&self) -> bool {
        *self == Clash::default()
    }
}

pub fn ext(task: &str) -> Option<Ext> {
    // (most tasks have none: not worth parsing)
    if !task.contains("\"external\"") {
        return None;
    }
    let m = object(task)?;
    let e = m.get("external")?.as_object()?;
    let id = text_of(e, "issueId").filter(|s| !s.trim().is_empty())?;
    Some(Ext {
        service: Service::parse(e.get("provider")?.as_str()?)?,
        key: text_of(e, "issueKey").unwrap_or_else(|| id.clone()),
        id,
        conn: text_of(e, "cloudId").unwrap_or_default(),
        url: text_of(e, "url").unwrap_or_default(),
        pull: e.get("pull").and_then(Value::as_bool) == Some(true),
        clash: e.get("clash").and_then(Value::as_object).map(clash_of).filter(|c| !c.is_empty()),
    })
}

fn priority_of(v: &Value) -> Option<TaskPriority> {
    v.as_str().and_then(TaskPriority::parse)
}

fn clash_of(m: &Map<String, Value>) -> Clash {
    Clash {
        title: text_of(m, "title"),
        state: text_of(m, "state").map(|s| (s.clone(), text_of(m, "stateName").unwrap_or(s))),
        priority: m.get("priority").map(priority_of),
        due: m.get("due").map(|v| v.as_str().map(str::to_string)),
        body: text_of(m, "body"),
    }
}

fn clash_json(c: &Clash) -> Value {
    let mut m = Map::new();
    let mut put = |k: &str, v: Option<Value>| {
        if let Some(v) = v {
            m.insert(k.into(), v);
        }
    };
    put("title", c.title.as_deref().map(Value::from));
    put("state", c.state.as_ref().map(|s| Value::from(s.0.as_str())));
    put("stateName", c.state.as_ref().map(|s| Value::from(s.1.as_str())));
    put("priority", c.priority.map(|p| p.map_or(Value::Null, |p| kanban::priority_key(p).into())));
    put("due", c.due.clone().map(|d| d.map_or(Value::Null, Value::from)));
    put("body", c.body.as_deref().map(Value::from));
    Value::Object(m)
}

/// Each field the last time both sides had the same.
#[derive(Clone, Debug, PartialEq, Default)]
struct Seen {
    title: String,
    state: String,
    column: String,
    priority: Option<TaskPriority>,
    due: Option<String>,
    /// Of the description there and of the one here: they are written differently.
    body: String,
    mine: String,
    assignee: Option<String>,
    tags: Vec<String>,
    steps: Vec<(String, bool)>,
}

impl Seen {
    fn read(m: &Map<String, Value>) -> Option<Self> {
        let s = m.get("external")?.get("seen")?.as_object()?;
        Some(Self {
            title: text_of(s, "title")?,
            state: text_of(s, "state").unwrap_or_default(),
            column: text_of(s, "column").unwrap_or_default(),
            priority: s.get("priority").and_then(priority_of),
            due: text_of(s, "due"),
            body: text_of(s, "body").unwrap_or_default(),
            mine: text_of(s, "mine").unwrap_or_default(),
            assignee: text_of(s, "assignee"),
            tags: s.get("tags").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default(),
            steps: s.get("steps").and_then(Value::as_object).map(|o| o.iter().map(|(k, v)| (k.clone(), v.as_bool() == Some(true))).collect()).unwrap_or_default(),
        })
    }

    fn json(&self) -> Value {
        let mut m = Map::new();
        m.insert("title".into(), self.title.as_str().into());
        m.insert("state".into(), self.state.as_str().into());
        m.insert("column".into(), self.column.as_str().into());
        if let Some(p) = self.priority {
            m.insert("priority".into(), kanban::priority_key(p).into());
        }
        if let Some(d) = &self.due {
            m.insert("due".into(), d.as_str().into());
        }
        m.insert("body".into(), self.body.as_str().into());
        m.insert("mine".into(), self.mine.as_str().into());
        if let Some(a) = &self.assignee {
            m.insert("assignee".into(), a.as_str().into());
        }
        if !self.tags.is_empty() {
            m.insert("tags".into(), json!(self.tags));
        }
        if !self.steps.is_empty() {
            m.insert("steps".into(), Value::Object(self.steps.iter().map(|(k, v)| (k.clone(), Value::from(*v))).collect()));
        }
        Value::Object(m)
    }
}

/// Short: it says «the same or not», nothing else.
fn mark(s: &str) -> String {
    let s = s.replace("\r\n", "\n");
    Sha256::digest(s.trim().as_bytes())[..8].iter().map(|b| format!("{b:02x}")).collect()
}

fn column_id(t: &TaskData, columns: &[Column]) -> String {
    columns.get(kanban::column_index(t.column.as_deref(), t.status, columns)).map(|c| c.id.clone()).unwrap_or_default()
}

/// Whether something here is not there yet (so it is worth asking for that one issue).
pub fn touched(task: &str, link: &Link, columns: &[Column]) -> bool {
    let (Some(m), Some(t)) = (object(task), task_block::parse(task)) else { return false };
    if m.get("external").and_then(|e| e.get("pull")).and_then(Value::as_bool) == Some(true) {
        return false;
    }
    let Some(s) = Seen::read(&m) else { return true };
    let col = column_id(&t, columns);
    t.title.trim() != s.title
        || col != s.column && link.state_of(&col).is_some_and(|x| x != s.state)
        || t.priority != s.priority
        || t.due_date() != s.due
        || mark(&t.description) != s.mine
        || t.subtasks.iter().any(|x| s.steps.iter().any(|(id, done)| *id == x.id && *done != x.done))
}

enum Way {
    Same,
    /// What is there wins.
    Take,
    /// What is here wins.
    Give,
    Clash,
}

fn way<T: PartialEq>(here: &T, seen: &T, there: &T) -> Way {
    match (here == there, here == seen, there == seen) {
        (true, ..) => Way::Same,
        (_, true, _) => Way::Take,
        (_, _, true) => Way::Give,
        _ => Way::Clash,
    }
}

pub struct Merged {
    pub text: String,
    /// What to change there. Once it is, [`merge`] again with what comes back.
    pub give: Change,
    pub clash: bool,
}

/// Bring a task up to date with its issue. `sent`: what was just changed there, which `item` already has (perhaps
/// written its own way: that is no change). `None`: the text is not a task.
pub fn merge(task: &str, item: &Item, link: &Link, columns: &[Column], states: &[crate::State], sent: &Change) -> Option<Merged> {
    let m = object(task).or_else(|| task.trim().is_empty().then(Map::new))?;
    let t = task_block::parse(task)?;
    let col = column_id(&t, columns);
    let old = Seen::read(&m).unwrap_or_else(|| {
        // Never compared (a card from the old app): what was waiting to be sent there still is; the rest, as it is there.
        let waiting = m.get("external").and_then(|e| e.get("syncState")).and_then(Value::as_str) == Some("needsPush");
        if waiting {
            Seen { title: item.title.trim().into(), state: item.state.clone(), column: String::new(), priority: item.priority, due: item.due.clone(), body: mark(&item.body), mine: String::new(), ..Default::default() }
        } else {
            Seen { title: t.title.trim().into(), state: link.state_of(&col).unwrap_or("").into(), column: col.clone(), priority: t.priority, due: t.due_date(), body: String::new(), mine: mark(&t.description), ..Default::default() }
        }
    });
    let mut seen = old.clone();
    let (mut edits, mut give, mut clash) = (Vec::new(), Change::default(), Clash::default());

    // A pull request is only read: what is done to it here stays here, and what changes there comes.
    let mine = |w: Way, moved: bool, sent: bool| match w {
        _ if sent => Way::Same,
        Way::Give | Way::Clash if item.pull => if moved { Way::Take } else { Way::Same },
        w => w,
    };

    let title = item.title.trim().to_string();
    match mine(way(&t.title.trim().to_string(), &old.title, &title), old.title != title, sent.title.is_some()) {
        Way::Same => seen.title = t.title.trim().to_string(),
        Way::Take => {
            edits.push(Edit::Title(title.clone()));
            seen.title = title;
        }
        // (a task without a title is one being written)
        Way::Give if t.title.trim().is_empty() => {}
        Way::Give => give.title = Some(t.title.trim().to_string()),
        Way::Clash => clash.title = Some(title),
    }

    // The column, by what it stands for there. One that stands for nothing says nothing.
    let here = link.state_of(&col).map(str::to_string);
    let there_moved = old.state != item.state;
    let here_moved = old.column != col && here.is_some() && here.as_deref() != Some(old.state.as_str());
    let state_way = if here.as_deref() == Some(item.state.as_str()) {
        Way::Same
    } else if here.is_none() && !there_moved {
        Way::Same
    } else {
        match (here_moved, there_moved) {
            (true, true) => Way::Clash,
            (true, false) => Way::Give,
            _ => Way::Take,
        }
    };
    match mine(state_way, there_moved, sent.state.is_some()) {
        Way::Same => (seen.state, seen.column) = (item.state.clone(), col.clone()),
        Way::Take => {
            seen.state = item.state.clone();
            let to = link.map.iter().filter(|(_, s)| *s == item.state).find_map(|(c, _)| columns.iter().find(|x| x.id == *c));
            // A state no column stands for: at least, done or not.
            let to = to.or_else(|| (item.done != t.done()).then(|| kanban::column_for_status(columns, if item.done { Status::Done } else { Status::Todo })).flatten());
            if let Some(c) = to {
                let status = task_block::column_status(&c.id).or(if item.done { Some(Status::Done) } else { t.done().then_some(Status::InProgress) });
                edits.push(Edit::Column { id: c.id.clone(), status });
                seen.column = c.id.clone();
            } else {
                seen.column = col.clone();
            }
        }
        Way::Give => give.state = here.map(|h| (item.state.clone(), h)),
        Way::Clash => {
            let name = states.iter().find(|s| s.id == item.state).map_or_else(|| item.state.clone(), |s| s.name.clone());
            clash.state = Some((item.state.clone(), name));
        }
    }

    if item.has_priority {
        match mine(way(&t.priority, &old.priority, &item.priority), old.priority != item.priority, sent.priority.is_some()) {
            Way::Same => seen.priority = t.priority,
            Way::Take => {
                edits.push(Edit::Priority(item.priority.map(priority_word)));
                seen.priority = item.priority;
            }
            Way::Give => give.priority = Some(t.priority),
            Way::Clash => clash.priority = Some(item.priority),
        }
    } else {
        seen.priority = t.priority;
    }

    let due = t.due_date();
    if item.has_due {
        match mine(way(&due, &old.due, &item.due), old.due != item.due, sent.due.is_some()) {
            Way::Same => seen.due = due,
            Way::Take => {
                edits.push(Edit::Due(item.due.clone()));
                seen.due = item.due.clone();
            }
            Way::Give => give.due = Some(due),
            Way::Clash => clash.due = Some(item.due.clone()),
        }
    } else {
        seen.due = due;
    }

    // The description is written differently in each place: each side is compared with itself.
    let (body, was) = (mark(&item.body), mark(&t.description));
    match mine(
        match (was != old.mine, body != old.body) {
            (false, false) => Way::Same,
            (false, true) => Way::Take,
            (true, false) => Way::Give,
            (true, true) => {
                if mark(&folio_interop::blocks_to_markdown(&t.description_doc())) == body {
                    Way::Same
                } else {
                    Way::Clash
                }
            }
        },
        body != old.body,
        sent.body.is_some(),
    ) {
        Way::Same => (seen.body, seen.mine) = (body, was),
        Way::Take => {
            let blocks = folio_interop::markdown_to_blocks(&item.body);
            edits.push(Edit::DescriptionDoc(blocks));
            seen.body = body;
            // `mine`: once it is written, below.
            seen.mine = String::new();
        }
        Way::Give => give.body = Some(folio_interop::blocks_to_markdown(&t.description_doc())),
        Way::Clash => clash.body = Some(item.body.clone()),
    }

    // Who and which labels: only read. What was added here stays.
    if item.assignee != old.assignee {
        edits.push(Edit::Assignee(item.assignee.clone()));
        seen.assignee = item.assignee.clone();
    }
    for gone in old.tags.iter().filter(|x| !item.tags.contains(x)) {
        edits.push(Edit::TagRemove(gone.clone()));
    }
    for tag in item.tags.iter().filter(|x| !old.tags.contains(x)) {
        edits.push(Edit::TagAdd(tag.clone()));
    }
    seen.tags = item.tags.clone();

    let mut text = task.to_string();
    for e in &edits {
        text = task_block::apply(&text, e)?;
    }
    text = steps(&text, item, &old, &mut seen, &mut give, sent)?;
    if seen.mine.is_empty() {
        seen.mine = mark(&task_block::parse(&text)?.description);
    }

    let mut m = object(&text)?;
    let mut e = m.get("external").and_then(Value::as_object).cloned().unwrap_or_default();
    e.insert("provider".into(), link.service.id().into());
    e.insert("issueId".into(), item.id.as_str().into());
    e.insert("issueKey".into(), item.key.as_str().into());
    e.insert("cloudId".into(), link.conn.as_str().into());
    e.insert("url".into(), item.url.as_str().into());
    if item.pull {
        e.insert("pull".into(), true.into());
    }
    e.insert("remoteUpdatedAtMs".into(), item.at.into());
    e.shift_remove("claim");
    e.shift_remove("claimAt");
    let bad = !clash.is_empty();
    e.insert("syncState".into(), if bad { "conflict" } else if give.is_empty() { "ok" } else { "needsPush" }.into());
    e.insert("seen".into(), seen.json());
    if bad {
        e.insert("clash".into(), clash_json(&clash));
    } else {
        e.shift_remove("clash");
    }
    let same = m.get("external").and_then(Value::as_object) == Some(&e);
    if !same {
        m.insert("external".into(), Value::Object(e));
        text = serde_json::to_string(&m).ok()?;
    }
    Some(Merged { text, give, clash: bad })
}

/// The word stored for a priority.
fn priority_word(p: TaskPriority) -> &'static str {
    kanban::priority_key(p)
}

/// The checklist: ticked on either side, it is ticked on both.
fn steps(task: &str, item: &Item, old: &Seen, seen: &mut Seen, give: &mut Change, sent: &Change) -> Option<String> {
    let mut text = task.to_string();
    if item.steps.is_empty() && old.steps.is_empty() {
        return Some(text);
    }
    let was = |id: &str| old.steps.iter().find(|(i, _)| i == id).map(|(_, d)| *d);
    let subs = |text: &str| task_block::parse(text).map(|t| t.subtasks);
    // Gone from there. From the last, or the numbers move.
    for (n, s) in subs(&text)?.iter().enumerate().rev() {
        if was(&s.id).is_some() && !item.steps.iter().any(|x| x.id == s.id) {
            text = task_block::apply(&text, &Edit::SubDelete(n))?;
        }
    }
    seen.steps.clear();
    for s in &item.steps {
        let here = subs(&text)?;
        let Some(n) = here.iter().position(|x| x.id == s.id) else {
            if was(&s.id).is_some() {
                // Deleted here: it stays there, and does not come back.
                seen.steps.push((s.id.clone(), s.done));
                continue;
            }
            text = task_block::apply(&text, &Edit::SubAdd { id: s.id.clone(), title: s.title.clone() })?;
            if s.done {
                text = task_block::apply(&text, &Edit::Subtask(here.len()))?;
            }
            seen.steps.push((s.id.clone(), s.done));
            continue;
        };
        if here[n].title != s.title {
            text = task_block::apply(&text, &Edit::SubTitle(n, s.title.clone()))?;
        }
        if here[n].done == s.done {
            seen.steps.push((s.id.clone(), s.done));
        } else if was(&s.id) == Some(s.done) && sent.is_empty() {
            give.steps.push((s.id.clone(), here[n].done));
            seen.steps.push((s.id.clone(), s.done));
        } else {
            text = task_block::apply(&text, &Edit::Subtask(n))?;
            seen.steps.push((s.id.clone(), s.done));
        }
    }
    Some(text)
}

/// Settle a clash. `here`: what is here goes there with the next sync; otherwise, what is there comes now.
pub fn settle(task: &str, here: bool, link: &Link, columns: &[Column]) -> Option<String> {
    let c = ext(task)?.clash?;
    let mut text = task.to_string();
    let mut edits = Vec::new();
    let to = c.state.as_ref().and_then(|(s, _)| link.map.iter().filter(|(_, x)| x == s).find_map(|(id, _)| columns.iter().find(|k| k.id == *id)));
    if !here {
        if let Some(t) = &c.title {
            edits.push(Edit::Title(t.clone()));
        }
        if let Some(k) = to {
            edits.push(Edit::Column { id: k.id.clone(), status: task_block::column_status(&k.id) });
        }
        if let Some(p) = c.priority {
            edits.push(Edit::Priority(p.map(priority_word)));
        }
        if let Some(d) = &c.due {
            edits.push(Edit::Due(d.clone()));
        }
        if let Some(b) = &c.body {
            edits.push(Edit::DescriptionDoc(folio_interop::markdown_to_blocks(b)));
        }
    }
    for e in &edits {
        text = task_block::apply(&text, e)?;
    }
    let mut m = object(&text)?;
    let mut seen = Seen::read(&m)?;
    if let Some(t) = &c.title {
        seen.title = t.clone();
    }
    if let Some((s, _)) = &c.state {
        seen.state = s.clone();
        // Another column than the one it is in: it was moved here, and it has to be said there.
        seen.column = match (here, to) {
            (true, _) => String::new(),
            (false, Some(k)) => k.id.clone(),
            (false, None) => column_id(&task_block::parse(&text)?, columns),
        };
    }
    if let Some(p) = c.priority {
        seen.priority = p;
    }
    if let Some(d) = &c.due {
        seen.due = d.clone();
    }
    if let Some(b) = &c.body {
        seen.body = mark(b);
        seen.mine = if here { String::new() } else { mark(&task_block::parse(&text)?.description) };
    }
    let e = m.get_mut("external")?.as_object_mut()?;
    e.shift_remove("clash");
    e.insert("seen".into(), seen.json());
    e.insert("syncState".into(), if here { "needsPush" } else { "ok" }.into());
    serde_json::to_string(&m).ok()
}

/// The task on its own again: what it had of the service is forgotten.
pub fn unlinked(task: &str) -> Option<String> {
    let mut m = object(task)?;
    m.shift_remove("external")?;
    serde_json::to_string(&m).ok()
}

/// Who is going to make this task there. Two computers may be looking at the same new card: the one whose name
/// is still on it at the next pass does it.
pub fn claim(task: &str) -> Option<(String, i64)> {
    let m = object(task)?;
    let e = m.get("external")?;
    Some((e.get("claim")?.as_str()?.to_string(), e.get("claimAt").and_then(Value::as_i64).unwrap_or(0)))
}

pub fn claimed(task: &str, by: &str, now: i64) -> Option<String> {
    let mut m = object(task)?;
    m.insert("external".into(), json!({"claim": by, "claimAt": now}));
    serde_json::to_string(&m).ok()
}
