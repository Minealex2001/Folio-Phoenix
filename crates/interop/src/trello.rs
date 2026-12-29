//! Trello's boards, as «Export as JSON» gives them: each one is a page with a board, its lists are the columns and
//! its cards, the tasks.
//!
//! The format is that of Trello's API: <https://support.atlassian.com/trello/docs/exporting-data-from-trello/> and
//! <https://developer.atlassian.com/cloud/trello/guides/rest-api/object-definitions/>. The files of a card are not in
//! it, only their addresses. Nothing here touches the network.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;
use folio_i18n::tr;
use serde_json::{Map, Value, json};

use crate::evernote::{stamp, when};
use crate::import::Limits;
use crate::notion_html::Blocks;
use crate::others::{Page, letters};
use crate::task_block::{self, Edit, Status};
use crate::{Progress, Tally};

/// Whether a `.json` is a board.
pub(crate) fn is_board(text: &str) -> bool {
    text.contains("\"idList\"") && text.contains("\"lists\"") && serde_json::from_str::<Value>(text).is_ok_and(|v| board(&v))
}

fn board(v: &Value) -> bool {
    v["lists"].is_array() && v["cards"].is_array()
}

fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v[k].as_array().map(Vec::as_slice).unwrap_or_default()
}

fn txt<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("").trim()
}

/// Its place among the others.
fn sorted(v: &[Value]) -> Vec<&Value> {
    let mut v: Vec<&Value> = v.iter().collect();
    v.sort_by(|a, b| a["pos"].as_f64().unwrap_or(0.0).total_cmp(&b["pos"].as_f64().unwrap_or(0.0)));
    v
}

/// The first eight digits of an identifier are the seconds it was made at
/// (<https://support.atlassian.com/trello/docs/getting-the-time-a-card-or-board-was-created/>).
fn born(id: &str) -> Option<String> {
    let s = i64::from_str_radix(id.get(..8)?, 16).ok()?;
    (s > 0).then(|| crate::iso_from_ms(s * 1000))
}

pub(crate) fn convert(files: &[PathBuf], dest: &Path, limits: &Limits, progress: &Progress, notes: &mut Tally, skipped: &mut Tally) -> Result<usize> {
    let t0 = web_time::Instant::now();
    progress.stage(&tr!("store-import-stage-trello"), files.len());
    let (mut n, mut cards) = (0, 0);
    for p in files {
        progress.check()?;
        let v = crate::zipx::read_limited(p, limits.max_text_bytes * 4).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        match v.filter(board) {
            Some(v) => {
                cards += list(&v, "cards").len();
                page(&v, n, notes).save(&dest.join(format!("b{n:06}.md")))?;
                n += 1;
            }
            None => skipped.add(&tr!("store-import-note-trello-not"), p.file_name().and_then(|n| n.to_str())),
        }
        progress.step();
    }
    folio_log::info("import: trello converted", &[("boards", n.into()), ("cards", cards.into()), ("ms", folio_log::since(t0))]);
    Ok(n)
}

/// What a list's name says of its cards, in the languages Folio speaks.
fn means(name: &str) -> Option<Status> {
    let n: String = name.chars().filter(|c| c.is_alphanumeric() || *c == ' ').collect::<String>().trim().to_lowercase();
    let is = |l: &[&str]| l.contains(&n.as_str());
    if is(&["done", "completed", "complete", "finished", "hecho", "hechas", "hechos", "lista de cosas hechas", "completado", "completadas", "terminado", "terminadas", "finalizado", "fet", "fets", "acabat", "eginda", "eginak", "feito", "feitas", "rematado", "concluído", "concluídas"]) {
        Some(Status::Done)
    } else if is(&["doing", "in progress", "wip", "en curso", "en proceso", "en progreso", "haciendo", "en curs", "en procés", "fent", "egiten", "abian", "en marcha", "facendo", "em andamento", "em progresso", "fazendo"]) {
        Some(Status::InProgress)
    } else if is(&["to do", "todo", "to dos", "por hacer", "pendiente", "pendientes", "lista de tareas", "tareas pendientes", "per fer", "pendent", "pendents", "egiteko", "egitekoak", "por facer", "pendentes", "a fazer", "pendente"]) {
        Some(Status::Todo)
    } else {
        None
    }
}

/// The colours Trello gives new labels, for its lists.
const COLORS: [u32; 6] = [0xFF90A4AE, 0xFF42A5F5, 0xFFFFB74D, 0xFFBA68C8, 0xFF4DB6AC, 0xFFE57373];
const DONE: u32 = 0xFF66BB6A;
const ARCHIVED: &str = "trello_archived";

fn page(b: &Value, order: usize, notes: &mut Tally) -> Page {
    let name = if txt(b, "name").is_empty() { "Trello" } else { txt(b, "name") };
    let mut out = Blocks::default();
    if !txt(b, "desc").is_empty() {
        for d in crate::markdown_to_blocks(txt(b, "desc")) {
            out.push(&d.kind, &d.text, d.depth, d.checked, d.extra);
        }
    }
    let open: Vec<&Value> = sorted(list(b, "lists")).into_iter().filter(|l| l["closed"] != true).collect();
    let mut columns = Vec::new();
    // Each list and the column it is; only the first one of a kind is Folio's own «Done».
    let mut column: HashMap<&str, (String, Option<Status>)> = HashMap::new();
    let mut taken = HashSet::new();
    for (i, l) in open.iter().enumerate() {
        let status = means(txt(l, "name")).filter(|s| taken.insert(s.stored()));
        let id = status.map_or_else(|| format!("trello_{}", txt(l, "id")), |s| s.stored().to_string());
        let color = if status == Some(Status::Done) { DONE } else { COLORS[i % COLORS.len()] };
        let mut c = json!({"id": id, "title": txt(l, "name"), "colorArgb": color});
        // (a limit on a list is a power-up of Trello's own; it says it in `softLimit`)
        if let Some(n) = l["softLimit"].as_u64().filter(|n| *n > 0) {
            c["limit"] = json!(n);
        }
        columns.push(c);
        column.insert(txt(l, "id"), (id, status));
    }
    let on_board = |c: &Value| c["closed"] != true && column.contains_key(txt(c, "idList"));
    let away = list(b, "cards").iter().filter(|c| !on_board(c)).count();
    if away > 0 || columns.is_empty() {
        columns.push(json!({"id": ARCHIVED, "title": tr!("store-import-trello-archived"), "colorArgb": COLORS[0], "hidden": away > 0 && !columns.is_empty()}));
    }
    if away > 0 {
        notes.add(&tr!("store-import-note-trello-archived"), Some(name));
    }
    out.push("kanban", &json!({"v": 1, "includeSimpleTodos": false, "columns": columns}).to_string(), 0, None, Map::new());
    let read = Board::new(b);
    // List by list, so that the cards of each column keep their order.
    let place: HashMap<&str, usize> = open.iter().enumerate().map(|(i, l)| (txt(l, "id"), i)).collect();
    let mut cards = sorted(list(b, "cards"));
    cards.sort_by_key(|c| (!on_board(c), place.get(txt(c, "idList")).copied().unwrap_or(usize::MAX)));
    for c in cards {
        let to = column.get(txt(c, "idList")).filter(|_| on_board(c));
        out.push("task", &read.card(c, to, notes), 0, None, Map::new());
    }
    Page { title: name.to_string(), order, created: born(txt(b, "id")), updated: when(txt(b, "dateLastActivity")).map(crate::iso_from_ms), body: out.markers(), ..Default::default() }
}

struct Board<'a> {
    people: HashMap<&'a str, &'a str>,
    checklists: HashMap<&'a str, Vec<&'a Value>>,
    comments: HashMap<&'a str, Vec<&'a Value>>,
    fields: HashMap<&'a str, &'a Value>,
}

impl<'a> Board<'a> {
    fn new(b: &'a Value) -> Self {
        let mut checklists: HashMap<&str, Vec<&Value>> = HashMap::new();
        for c in sorted(list(b, "checklists")) {
            checklists.entry(txt(c, "idCard")).or_default().push(c);
        }
        let mut comments: HashMap<&str, Vec<&Value>> = HashMap::new();
        // (the last ones come first)
        for a in list(b, "actions").iter().rev().filter(|a| a["type"] == "commentCard") {
            comments.entry(txt(&a["data"]["card"], "id")).or_default().push(a);
        }
        Self {
            people: list(b, "members").iter().map(|m| (txt(m, "id"), txt(m, "fullName"))).filter(|m| !m.1.is_empty()).collect(),
            checklists,
            comments,
            fields: list(b, "customFields").iter().map(|f| (txt(f, "id"), f)).collect(),
        }
    }

    /// The text of the task a card becomes.
    fn card(&self, c: &Value, to: Option<&(String, Option<Status>)>, notes: &mut Tally) -> String {
        let name = txt(c, "name");
        let mut o = Map::new();
        let title = if name.is_empty() { tr!("common-untitled") } else { name.split_whitespace().collect::<Vec<_>>().join(" ") };
        let mut set = |k: &str, v: Value| {
            o.insert(k.into(), v);
        };
        set("v", json!(4));
        set("title", json!(letters(&title)));
        let done = c["dueComplete"] == true;
        let (column, status) = match to {
            Some((id, s)) => (id.as_str(), if done { Status::Done } else { s.unwrap_or(Status::Todo) }),
            None => (ARCHIVED, Status::Done),
        };
        set("status", json!(status.stored()));
        set("columnId", json!(column));
        let labels: Vec<String> = list(c, "labels").iter().map(|l| if txt(l, "name").is_empty() { color(txt(l, "color")) } else { txt(l, "name").to_string() }).filter(|l| !l.is_empty()).collect();
        if !labels.is_empty() {
            set("tags", json!(labels));
        }
        if let Some(d) = when(txt(c, "due")) {
            set("dueDate", json!(stamp(d, "", false)));
            // (minutes before it; -1: none)
            if !done && to.is_some() && c["dueReminder"].as_i64().is_some_and(|m| m >= 0) {
                set("reminderEnabled", json!(true));
            }
        }
        if let Some(d) = when(txt(c, "start")) {
            set("startDate", json!(stamp(d, "", true)));
        }
        let people: Vec<&str> = list(c, "idMembers").iter().filter_map(|m| self.people.get(m.as_str()?).copied()).collect();
        if let Some(p) = people.first() {
            set("assignee", json!(p));
        }
        let lists = self.checklists.get(txt(c, "id")).map(Vec::as_slice).unwrap_or_default();
        let mut steps = Vec::new();
        for l in lists {
            for i in sorted(list(l, "checkItems")) {
                // Several lists in a card: each step says whose it is.
                let t = if lists.len() > 1 { format!("{}: {}", txt(l, "name"), txt(i, "name")) } else { txt(i, "name").to_string() };
                let mut s = json!({"id": format!("sub_{}", txt(i, "id")), "title": letters(&t), "status": if i["state"] == "complete" { "done" } else { "todo" }});
                if let Some(d) = when(txt(i, "due")) {
                    s["dueDate"] = json!(stamp(d, "", true));
                }
                steps.push(s);
            }
        }
        if !steps.is_empty() {
            set("subtasks", json!(steps));
        }

        // What a task has no place for goes in its text, in Markdown as Trello's own.
        let mut text = txt(c, "desc").to_string();
        let mut more = Vec::new();
        if people.len() > 1 {
            more.push(tr!("store-import-trello-people", names = people[1..].join(", ")));
        }
        for f in list(c, "customFieldItems") {
            if let Some((n, v)) = self.field(f) {
                more.push(format!("{}: {}", escaped(n), escaped(&v)));
            }
        }
        let files = list(c, "attachments");
        for a in sorted(files) {
            let url = txt(a, "url");
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                continue;
            }
            if a["isUpload"] == true {
                notes.add(&tr!("store-import-note-trello-files"), Some(&title));
            }
            let n = if txt(a, "name").is_empty() { url } else { txt(a, "name") };
            more.push(format!("[{}]({})", escaped(n), url.replace(' ', "%20").replace('(', "%28").replace(')', "%29")));
        }
        for a in self.comments.get(txt(c, "id")).into_iter().flatten() {
            let who = [txt(&a["memberCreator"], "fullName"), txt(&a["memberCreator"], "username")].into_iter().find(|n| !n.is_empty()).unwrap_or("?");
            let day = when(txt(a, "date")).map(|d| stamp(d, "", true)).unwrap_or_default();
            more.push(format!("**{}** · {day}: {}", escaped(who), txt(&a["data"], "text").replace("\n\n", "\n")));
        }
        for m in more {
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str(&m);
        }
        let raw = Value::Object(o).to_string();
        if text.is_empty() {
            return raw;
        }
        let blocks: Vec<_> = crate::markdown_to_blocks(&text)
            .into_iter()
            .map(|mut b| {
                b.id = crate::composite::new_inner_id("desc");
                b.depth = 0;
                b
            })
            .collect();
        // A description holds simple blocks; one with anything else stays as it was written.
        let edit = if blocks.iter().all(|b| crate::composite::column_kind_ok(&b.kind)) { Edit::DescriptionDoc(blocks) } else { Edit::Description(text) };
        task_block::apply(&raw, &edit).unwrap_or(raw)
    }

    /// The name and the value of a custom field.
    fn field(&self, item: &Value) -> Option<(&'a str, String)> {
        let f = self.fields.get(txt(item, "idCustomField"))?;
        let v = &item["value"];
        let text = if let Some(id) = item["idValue"].as_str().filter(|i| !i.is_empty()) {
            let o = list(f, "options").iter().find(|o| o["id"] == id)?;
            txt(&o["value"], "text").to_string()
        } else if let Some(d) = v["date"].as_str() {
            stamp(when(d)?, "", true)
        } else if let Some(c) = v["checked"].as_str() {
            if c == "true" { "✓".into() } else { return None }
        } else {
            v["text"].as_str().or_else(|| v["number"].as_str())?.trim().to_string()
        };
        (!text.is_empty()).then(|| (txt(f, "name"), text))
    }
}

/// Text that Markdown leaves as it is.
fn escaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\n' | '\r' => out.push(' '),
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#' | '~' | '|' | '$' | '=' => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

/// A label without a name is called as its colour.
fn color(c: &str) -> String {
    match c.trim_end_matches("_dark").trim_end_matches("_light") {
        "green" => tr!("store-import-trello-green"),
        "yellow" => tr!("store-import-trello-yellow"),
        "orange" => tr!("store-import-trello-orange"),
        "red" => tr!("store-import-trello-red"),
        "purple" => tr!("store-import-trello-purple"),
        "blue" => tr!("store-import-trello-blue"),
        "sky" => tr!("store-import-trello-sky"),
        "lime" => tr!("store-import-trello-lime"),
        "pink" => tr!("store-import-trello-pink"),
        "black" => tr!("store-import-trello-black"),
        c => c.to_string(),
    }
}
