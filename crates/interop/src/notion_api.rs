//! What Notion's API said of a workspace (kept as it came by `folio_connect::notion`) to a folder the Markdown
//! importer reads, as [`crate::evernote`] does with its files. Nothing here touches the network.
//!
//! The folder of the copy:
//! - `space.json`: `{"name", "top": [ids]}`, the chosen pages and databases in their order.
//! - `pages/<id>.json`: `{"page", "markdown", "comments"}`, of every page, also the rows of a database.
//! - `db/<id>.json`: `{"database", "sources": [{"source", "rows": [page]}], "views"}`.
//!   One without sources is linked: other views of a database that is elsewhere, the one its views say.
//! - `people.json`: names by id. `users.json`: `{"name", "email"}` by id. `me.json`: whose the permission is, with its `id`.
//! - `relations.json`: the data sources that a relation or a rollup reaches and were not brought, with their database.
//! - `files.json`: files by address (those of Notion, without its query) as `files/<n>/<name>`,
//!   or empty if it is not there any more.
//! - `book/`: what is written here (short names: a path of Windows has little room), with the `files/` in it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use folio_core::database::panel::{GRID, Tile};
use folio_core::database::formula::{FVal, Names, from_notion};
use folio_core::database::filter::EACH;
use folio_core::database::geo::Place;
use folio_core::database::value::{Ctx, currency, num_value, pretty_date};
use folio_core::database::chart::{Agg, Chart, ChartKind, Mark, Order, Split, Step, Tall, Theme};
use folio_core::database::{Around, LOCAL, ME, computed, Condition, Database, FilterOp, Group, Logic, PropType, Property, Row, SortSpec, View, ViewType};
use folio_core::{Highlight, Marks, Span};
use folio_i18n::tr;
use folio_store::Store;
use folio_store::related::{ROW_OF, row_of};
use serde_json::{Map, Value, json};

use crate::import::{ImportOptions, ImportReport};
use crate::notion_html::{Blocks, comments, emoji_of};
use crate::notion_text::{World, id_of, mentions};
use crate::{Progress, Tally, frontmatter};

/// The folder it writes and, inside, the one of the files.
pub const BOOK: &str = "book";
pub const FILES: &str = "files";
/// Says to the importer that the folder was written here.
pub(crate) const MARK: &str = ".notion-api";

/// The key of `files.json` for an address: they change their query every hour.
pub fn file_key(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or(url)
}

/// An id as the API and its addresses write it, with or without dashes.
pub fn plain_id(id: &str) -> String {
    id.chars().filter(|c| *c != '-').flat_map(char::to_lowercase).collect()
}

/// Bring a copy into a notebook. `sections`: each chosen page is a section of it.
pub fn import(store: &mut Store, copy: &Path, sections: bool, temp_dir: Option<&Path>, progress: &Progress) -> Result<ImportReport> {
    let (notes, databases) = convert(copy, sections, progress)?;
    let opts = ImportOptions { sources: vec![copy.join(BOOK)], temp_dir: temp_dir.map(Path::to_path_buf), ..Default::default() };
    let prep = crate::import::prepare(&opts, progress)?;
    let mut report = crate::import::commit(store, prep, &opts.limits, progress)?;
    let mut all = notes;
    all.merge(std::mem::take(&mut report.approximations));
    // A page that did not come is not a change on the way.
    let unshared = tr!("store-import-note-notion-unshared");
    let (out, changed) = all.0.into_iter().partition(|i| i.0 == unshared);
    report.approximations = crate::Tally(changed);
    report.skipped.merge(crate::Tally(out));
    report.databases = databases;
    if let Some(name) = json_of(&copy.join("me.json")).and_then(|m| m["name"].as_str().map(str::to_string)).filter(|n| !n.is_empty()) {
        store.add_me(&name)?;
    }
    Ok(report)
}

fn json_of(p: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(p).ok()?).ok()
}

/// The words of a `rich_text`.
pub fn words(rich: &Value) -> String {
    rich.as_array().into_iter().flatten().filter_map(|t| t["plain_text"].as_str()).collect()
}

/// The title of a page or a database, as the API gives them.
pub fn title_of(o: &Value) -> String {
    if o["title"].is_array() {
        return words(&o["title"]).trim().to_string();
    }
    let p = o["properties"].as_object().into_iter().flatten().find(|(_, p)| p["type"] == "title");
    p.map(|(_, p)| words(&p["title"]).trim().to_string()).unwrap_or_default()
}

struct Item {
    title: String,
    /// `Some`: a database.
    db: Option<Value>,
    /// A row: its page, as its database gives it.
    row: Option<Value>,
    kids: Vec<String>,
    parent: Option<String>,
}

struct Copy {
    dir: PathBuf,
    items: HashMap<String, Item>,
    /// Data sources by id: their database.
    sources: HashMap<String, String>,
    people: HashMap<String, String>,
    files: HashMap<String, String>,
    /// Databases seen inside a page: that page.
    placed: HashMap<String, String>,
    /// By data source: what the others call it (the group of its blocks) and the linked databases that show it.
    shown: HashMap<String, (String, Vec<String>)>,
    /// The tables of all of them as they were first read, by what they are called.
    first: std::sync::Arc<BTreeMap<String, std::sync::Arc<Database>>>,
    /// The columns whose result is brought, by data source: Folio cannot work it out.
    fixed: HashSet<(String, String)>,
    emails: HashMap<String, String>,
    /// The name of whose permission it is.
    me: Option<String>,
    notes: Tally,
}

/// The page being written.
struct Here<'a> {
    copy: &'a mut Copy,
    page: String,
    up: String,
    /// Only finding out which databases it shows.
    looking: bool,
    /// The databases of this page.
    own: HashSet<String>,
}

impl Copy {
    fn target(&self, id: &str) -> Option<(String, String)> {
        let id = self.sources.get(id).map_or(id, String::as_str);
        let i = self.items.get(id)?;
        Some((i.title.clone(), self.placed.get(id).cloned().unwrap_or_else(|| id.to_string())))
    }

    fn path(&self, url: &str, up: &str) -> Option<String> {
        // (outside Notion the query is part of the address)
        Some(format!("{up}{}", crate::names::encode_path(self.files.get(file_key(url)).or_else(|| self.files.get(url)).filter(|p| !p.is_empty())?)))
    }

    /// An icon: an emoji, or a picture that came.
    fn icon(&self, o: &Value, up: &str) -> Option<String> {
        let i = &o["icon"];
        match i["type"].as_str()? {
            "emoji" => i["emoji"].as_str().map(str::to_string),
            "icon" => emoji_of(i["icon"]["name"].as_str()?).map(str::to_string),
            t => {
                let url = i[t]["url"].as_str()?;
                self.path(url, up).or_else(|| emoji_of(url).filter(|_| url.contains("notion.so/icons/")).map(str::to_string))
            }
        }
    }

    fn cover(&self, o: &Value, up: &str) -> Option<String> {
        let c = &o["cover"];
        let url = c[c["type"].as_str()?]["url"].as_str()?;
        self.path(url, up).or_else(|| Some(url.to_string()).filter(|u| u.starts_with("https://") && c["type"] == "external" && !self.files.contains_key(u)))
    }

    /// A dashboard is of no data source: here, of the one that most of what it shows is of.
    fn panels(db: &mut Value) {
        let Some(views) = db["views"].as_array().cloned() else { return };
        for v in db["views"].as_array_mut().into_iter().flatten().filter(|v| v["type"] == "dashboard" && v["data_source_id"].is_null()) {
            let shown: Vec<String> = v["configuration"]["rows"].as_array().into_iter().flatten().flat_map(|r| r["widgets"].as_array()).flatten().filter_map(|w| w["view_id"].as_str().map(plain_id)).collect();
            let of: Vec<&Value> = views.iter().filter(|w| w["id"].as_str().is_some_and(|i| shown.contains(&plain_id(i)))).map(|w| &w["data_source_id"]).filter(|d| d.is_string()).collect();
            if let Some(most) = of.iter().rev().max_by_key(|d| of.iter().filter(|o| o == d).count()) {
                v["data_source_id"] = (*most).clone();
            }
        }
    }

    /// Whether it only shows what is in another database.
    fn linked(&self, id: &str) -> bool {
        self.items.get(id).and_then(|i| i.db.as_ref()).is_some_and(|d| d["sources"].as_array().is_some_and(Vec::is_empty))
    }

    /// The data sources a linked database shows, of those that came.
    fn linked_to(&self, id: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for v in self.items[id].db.iter().flat_map(|d| d["views"].as_array()).flatten() {
            let ds = plain_id(v["data_source_id"].as_str().unwrap_or(""));
            if self.sources.contains_key(&ds) && !out.contains(&ds) {
                out.push(ds);
            }
        }
        out
    }

    fn person(&self, u: &Value) -> String {
        u["name"].as_str().map(str::to_string).or_else(|| self.people.get(&plain_id(u["id"].as_str()?)).cloned()).unwrap_or_default()
    }

    fn rich(&self, v: &Value) -> String {
        let spans: Vec<Span> = v
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| {
                let a = &t["annotations"];
                let on = |k: &str| a[k].as_bool().unwrap_or(false);
                let text = t["plain_text"].as_str().unwrap_or("");
                if t["type"] == "equation" {
                    return Span { text: format!("\\({}\\)", t["equation"]["expression"].as_str().unwrap_or(text)), marks: Marks { math: true, ..Marks::default() }, link: None };
                }
                let mut marks = Marks { bold: on("bold"), italic: on("italic"), strike: on("strikethrough"), code: on("code"), ..Marks::default() };
                marks.highlight = a["color"].as_str().and_then(|c| c.strip_suffix("_background")).map(Highlight::from_name);
                let href = t["href"].as_str().filter(|h| !h.is_empty());
                marks.underline = on("underline") && href.is_none();
                let page = t["mention"].get(t["mention"]["type"].as_str().unwrap_or("")).and_then(|m| m["id"].as_str()).filter(|_| t["mention"]["type"] != "user");
                let page = page.map(plain_id).or_else(|| crate::notion_rows::page_in_url(href?)).and_then(|id| self.target(&id));
                let text = match &page {
                    Some((title, _)) if text.is_empty() || text == "Untitled" => title.clone(),
                    _ => text.to_string(),
                };
                let link = page.map(|(_, id)| format!("folio://open/{id}")).or_else(|| href.filter(|h| h.contains(':')).map(str::to_string));
                Span { text, marks, link }
            })
            .collect();
        crate::inline::to_folio(&folio_core::merge_spans(&spans))
    }
}

impl World for Here<'_> {
    fn page(&self, id: &str) -> Option<(String, String)> {
        self.copy.target(id)
    }

    fn person(&self, id: &str) -> Option<String> {
        self.copy.people.get(id).cloned()
    }

    fn file(&self, url: &str) -> Option<String> {
        self.copy.path(url, &self.up)
    }

    fn address(&self) -> Option<String> {
        Some(format!("https://www.notion.so/{}", self.page))
    }

    fn database(&mut self, id: &str) -> Option<Blocks> {
        let id = self.copy.sources.get(id).cloned().unwrap_or_else(|| id.to_string());
        // Shown once: where it is; anywhere else, a link to it.
        if !self.own.remove(&id) {
            return None;
        }
        if self.looking {
            self.copy.placed.insert(id, self.page.clone());
            return Some(Blocks::default());
        }
        let mut b = Blocks::default();
        if self.copy.linked(&id) {
            self.copy.tables(&id, &self.up, &mut b);
            return Some(b);
        }
        self.copy.tables(&id, &self.up, &mut b);
        Some(b)
    }
}

fn line(s: &str) -> String {
    crate::inline::to_folio(&[Span { text: s.to_string(), marks: Marks::default(), link: None }])
}

fn link(text: &str, id: &str) -> String {
    let text = if text.trim().is_empty() { tr!("common-untitled") } else { text.trim().to_string() };
    crate::inline::to_folio(&[Span { text, marks: Marks::default(), link: Some(format!("folio://open/{id}")) }])
}

/// `2026-01-02T10:30:00.000+01:00` as Folio keeps it: the day and, if it has one, its time there.
fn moment(s: &str) -> String {
    match (s.get(..10), s.get(11..16)) {
        (Some(d), Some(t)) => format!("{d}T{t}"),
        _ => s.to_string(),
    }
}

/// A column of a table.
#[derive(Default)]
struct Col {
    id: String,
    /// Notion's: its id and its name.
    theirs: (String, String),
    name: String,
    ty: PropType,
    options: Vec<String>,
    /// By row.
    cells: Vec<Value>,
    /// Notion's type.
    was: String,
    /// Of a state: its groups, with their id, their name and the options in each.
    groups: Vec<(String, String, Vec<String>)>,
    /// What its numbers are of, or what goes before the number of a row.
    unit: Option<String>,
    formula: Option<String>,
    /// The data source of a relation, and the property of it that says the same.
    to: Option<(String, Option<String>)>,
    /// The relation, the property there and what is worked out.
    rollup: Option<(String, String, &'static str)>,
    /// The address of its people.
    emails: Map<String, Value>,
}

/// The id of a property here: the same in every place that names it.
fn col_id(theirs: &str) -> String {
    match theirs {
        "title" => "p_title".into(),
        id => id.bytes().fold("p_".to_string(), |s, b| s + &format!("{b:02x}")),
    }
}

/// What a rollup of Notion works out, here.
fn rollup_op(f: &str) -> Option<&'static str> {
    let f = match f {
        "average" => "avg",
        f => f,
    };
    folio_core::database::rollup_ops().iter().map(|o| o.0).find(|o| *o == f)
}

/// A date of Notion as Folio keeps it, with its time and its end.
fn when(d: &Value) -> String {
    let of = |k: &str| d[k].as_str().map(moment).unwrap_or_default();
    let (a, b) = (of("start"), of("end"));
    if b.is_empty() || a.is_empty() { a } else { folio_core::database::When::parse(&format!("{a}/{b}")).map(|w| w.iso()).unwrap_or(a) }
}

fn place(v: &Value) -> Option<Place> {
    let word = |k: &str| v[k].as_str().map(str::trim).filter(|s| !s.is_empty());
    let name = [word("name"), word("address").filter(|a| word("name") != Some(a))].into_iter().flatten().collect::<Vec<_>>().join(", ");
    let at = v["lat"].as_f64().zip(v["lon"].as_f64());
    (at.is_some() || !name.is_empty()).then(|| Place::new(&name, at))
}

fn ms(v: &Value) -> Option<Value> {
    folio_core::database::value::parse_date(v.as_str()?).map(|d| json!(d.0))
}

/// The value of a formula or an item of a rollup inside it, as `(type, value)`.
fn inner(v: &Value) -> (&str, &Value) {
    let ty = v["type"].as_str().unwrap_or("");
    let i = &v[ty];
    match ty {
        "formula" => {
            let t = i["type"].as_str().unwrap_or("");
            (t, &i[t])
        }
        "rollup" if i["type"] != "array" => {
            let t = i["type"].as_str().unwrap_or("");
            (t, &i[t])
        }
        _ => (ty, i),
    }
}

/// Whether what Folio works out is what Notion said. Of the texts, only that there is one: a date is not written the same.
fn agrees(v: &FVal, said: &Value, times: f64) -> bool {
    let (ty, i) = inner(said);
    match ty {
        "number" => match (v.number(), i.as_f64()) {
            (Some(a), Some(b)) => (a - b * times).abs() <= 1e-6 * (b * times).abs().max(1.),
            (a, b) => a.unwrap_or(0.) == 0. && b.unwrap_or(0.) == 0.,
        },
        "boolean" => v.truthy() == i.as_bool().unwrap_or(false),
        "date" => match (v.when(), i["start"].as_str().and_then(folio_core::database::value::parse_date)) {
            (Some(a), Some(b)) => (a.at.day() - b.day()).abs() <= 1,
            (a, b) => a.is_none() && b.is_none(),
        },
        "string" => v.is_empty() == i.as_str().unwrap_or("").trim().is_empty(),
        _ => true,
    }
}

impl Copy {
    fn read(dir: &Path) -> Result<Copy> {
        let map = |n: &str| -> HashMap<String, String> { json_of(&dir.join(n)).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default() };
        let mut c = Copy { dir: dir.to_path_buf(), items: HashMap::new(), sources: HashMap::new(), people: map("people.json"), files: map("files.json"), placed: HashMap::new(), shown: HashMap::new(), first: Default::default(), fixed: HashSet::new(), emails: HashMap::new(), me: json_of(&dir.join("me.json")).and_then(|m| m["name"].as_str().map(str::to_string)).filter(|n| !n.is_empty()), notes: Tally::default() };
        for (id, u) in json_of(&dir.join("users.json")).as_ref().and_then(Value::as_object).into_iter().flatten() {
            if let Some(e) = u["email"].as_str() {
                c.emails.insert(id.clone(), e.to_string());
            }
        }
        let names = |d: &str| -> Vec<String> {
            let mut v: Vec<String> = fs::read_dir(dir.join(d)).into_iter().flatten().flatten().filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(".json")?.to_string())).collect();
            v.sort();
            v
        };
        for id in names("db") {
            let Some(mut db) = json_of(&dir.join("db").join(format!("{id}.json"))) else { continue };
            Copy::panels(&mut db);
            let mut title = title_of(&db["database"]);
            if title.is_empty() {
                title = db["sources"][0]["source"].get("title").map(|t| words(t)).unwrap_or_default();
            }
            let mut kids = Vec::new();
            for s in db["sources"].as_array().into_iter().flatten() {
                c.sources.insert(plain_id(s["source"]["id"].as_str().unwrap_or("")), id.clone());
                for r in s["rows"].as_array().into_iter().flatten() {
                    let rid = plain_id(r["id"].as_str().unwrap_or(""));
                    if !rid.is_empty() && !c.items.contains_key(&rid) {
                        c.items.insert(rid.clone(), Item { title: title_of(r), db: None, row: Some(r.clone()), kids: Vec::new(), parent: Some(id.clone()) });
                        kids.push(rid);
                    }
                }
            }
            c.items.insert(id, Item { title, db: Some(db), row: None, kids, parent: None });
        }
        let pages = names("pages");
        for id in &pages {
            if !c.items.contains_key(id)
                && let Some(p) = json_of(&dir.join("pages").join(format!("{id}.json")))
            {
                c.items.insert(id.clone(), Item { title: title_of(&p["page"]), db: None, row: None, kids: Vec::new(), parent: None });
            }
        }
        // Who holds whom, in the order of the page.
        for id in &pages {
            let Some(p) = c.page(id) else { continue };
            for k in mentions(p["markdown"].as_str().unwrap_or("")).inside {
                let k = c.sources.get(&k).cloned().unwrap_or(k);
                let free = c.items.get(&k).is_some_and(|i| i.parent.is_none()) && !c.above(id, &k);
                if free {
                    c.items.get_mut(&k).unwrap().parent = Some(id.clone());
                    c.items.get_mut(id).unwrap().kids.push(k);
                }
            }
        }
        for ds in c.sources.keys() {
            c.shown.insert(ds.clone(), (folio_store::new_sync_group(), Vec::new()));
        }
        let mut linked: Vec<String> = c.items.keys().filter(|k| c.linked(k)).cloned().collect();
        linked.sort();
        for id in linked {
            for ds in c.linked_to(&id) {
                c.shown.entry(ds).or_default().1.push(id.clone());
            }
        }
        c.look();
        Ok(c)
    }

    /// Read every table once, and see that what Folio works out in each column is what Notion said. Where it is not, the
    /// result is brought as it was.
    fn look(&mut self) {
        let mut all: Vec<String> = self.sources.keys().cloned().collect();
        all.sort();
        let mut first = BTreeMap::new();
        for ds in &all {
            let Some((_, s)) = self.source(ds) else { continue };
            let rows = s["rows"].as_array().cloned().unwrap_or_default();
            let cols = self.columns(&s["source"], &rows, &[], "");
            first.insert(self.shown[ds].0.clone(), std::sync::Arc::new(self.data(ds, &s, &cols)));
        }
        self.first = std::sync::Arc::new(first);
        self.notes = Tally::default();
        let mut bad = HashSet::new();
        for ds in &all {
            let Some((_, s)) = self.source(ds) else { continue };
            let group = &self.shown[ds].0;
            let mut db = (*self.first[group]).clone();
            db.around = Around { tables: self.first.clone(), own: vec![group.clone()], me: Vec::new(), ..Default::default() };
            let ctx = Ctx { now_ms: folio_store::notebooks::now_ms() as i64, offset_ms: 0 };
            for p in db.properties.iter().filter(|p| p.ty.is_computed()) {
                let Some((name, _)) = s["source"]["properties"].as_object().into_iter().flatten().find(|(_, x)| col_id(&crate::names::decode_percent(x["id"].as_str().unwrap_or(""))) == p.id) else { continue };
                let moves = p.formula.as_deref().is_some_and(|f| f.contains("now(") || f.contains("today("));
                let times = if folio_core::database::unit_of(&db, p).as_deref() == Some("%") { 100. } else { 1. };
                let rows = s["rows"].as_array().into_iter().flatten();
                let (mut tried, mut wrong) = (0, 0);
                for r in rows {
                    let said = &r["properties"][name.as_str()];
                    let Some(row) = r["id"].as_str().and_then(|id| db.row(&format!("r_{}", plain_id(id)))) else { continue };
                    tried += 1;
                    match computed(&db, row, p, ctx) {
                        // (one that cannot be read can never be)
                        Err(_) => wrong += 1000,
                        Ok(v) if !moves && !agrees(&v, said, times) => wrong += 1,
                        Ok(_) => {}
                    }
                }
                // (Notion itself is behind in some: it says so of what goes through many pages)
                if wrong * 10 > tried {
                    bad.insert((ds.clone(), p.id.clone()));
                }
            }
        }
        self.fixed = bad;
    }

    fn page(&self, id: &str) -> Option<Value> {
        json_of(&self.dir.join("pages").join(format!("{id}.json")))
    }

    /// Whether `who` is `of` or holds it.
    fn above(&self, of: &str, who: &str) -> bool {
        let mut at = Some(of.to_string());
        while let Some(i) = at {
            if i == who {
                return true;
            }
            at = self.items.get(&i).and_then(|x| x.parent.clone());
        }
        false
    }

    /// The text of a page and what it lost.
    fn text(&mut self, id: &str, up: &str, looking: bool) -> Blocks {
        let Some(p) = self.page(id) else { return Blocks::default() };
        let own = self.items[id].kids.iter().filter(|k| self.items[*k].db.is_some() && (looking || self.placed.contains_key(*k))).cloned().collect();
        let title = self.items[id].title.clone();
        let md = p["markdown"].as_str().unwrap_or("").to_string();
        let mut t = crate::notion_text::read(&md, &title, &mut Here { copy: self, page: id.to_string(), up: up.to_string(), looking, own });
        if looking {
            return t.blocks;
        }
        self.notes.merge(std::mem::take(&mut t.notes));
        for _ in mentions(&md).pictures.iter().filter(|u| self.files.get(*u).is_some_and(String::is_empty)) {
            self.notes.add(&tr!("store-import-note-notion-picture-gone"), Some(&title));
        }
        let said: Vec<_> = p["comments"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| {
                let of = c["discussion_id"].as_str().map(plain_id);
                let about = t.talks.iter().find(|(u, _)| of.is_some() && id_of(u) == of).map(|a| a.1.trim()).filter(|a| !a.is_empty());
                let mut text = self.rich(&c["rich_text"]);
                if let Some(a) = about {
                    let quoted = crate::inline::to_folio(&[Span { text: format!("«{a}»"), marks: Marks { italic: true, ..Marks::default() }, link: None }]);
                    text = format!("{quoted}\n{text}");
                }
                for f in c["attachments"].as_array().into_iter().flatten() {
                    if let Some(path) = f["file"]["url"].as_str().and_then(|u| self.path(u, up)) {
                        let name = crate::names::decode_percent(&crate::cell_files::name_of(&path));
                        text = format!("{text}\n{}", crate::cell_files::attachment_entry(&name, &path));
                    }
                }
                let who = c["display_name"]["resolved_name"].as_str().map(str::to_string).unwrap_or_else(|| self.person(&c["created_by"]));
                (who, pretty_date(&moment(c["created_time"].as_str().unwrap_or(""))), text)
            })
            .collect();
        comments(&mut t.blocks, said.into_iter());
        t.blocks
    }

    /// The columns of a data source, in the order of its first view.
    fn columns(&mut self, source: &Value, rows: &[Value], views: &[&Value], up: &str) -> Vec<Col> {
        let mut props: Vec<(String, Value)> = source["properties"].as_object().into_iter().flatten().map(|(n, p)| (n.clone(), p.clone())).collect();
        let order: Vec<String> = views.first().and_then(|v| v["configuration"]["properties"].as_array()).into_iter().flatten().filter_map(|p| p["property_id"].as_str().map(crate::names::decode_percent)).collect();
        props.sort_by_key(|(_, p)| (p["type"] != "title", p["id"].as_str().map(crate::names::decode_percent).and_then(|id| order.iter().position(|o| *o == id)).unwrap_or(usize::MAX)));
        let mine = plain_id(source["id"].as_str().unwrap_or(""));
        let mut out: Vec<Col> = Vec::new();
        for (name, p) in &props {
            let ty = p["type"].as_str().unwrap_or("");
            let conf = &p[ty];
            let theirs = (crate::names::decode_percent(p["id"].as_str().unwrap_or("")), name.clone());
            let mut col = Col { id: col_id(&theirs.0), theirs, name: name.clone(), was: ty.to_string(), ..Default::default() };
            let options = || -> Vec<String> { conf["options"].as_array().into_iter().flatten().filter_map(|o| o["name"].as_str().map(str::to_string)).collect() };
            let vals: Vec<Value> = rows.iter().map(|r| r["properties"][name.as_str()].clone()).collect();
            let fixed = self.fixed.contains(&(mine.clone(), col.id.clone()));
            match ty {
                "title" => col.cells = rows.iter().zip(&vals).map(|(r, v)| Value::String(link(&words(&v["title"]), &plain_id(r["id"].as_str().unwrap_or(""))))).collect(),
                "number" => {
                    let format = conf["format"].as_str().unwrap_or("number");
                    let times = if format == "percent" { 100. } else { 1. };
                    col.unit = currency(format).map(str::to_string);
                    col.ty = PropType::Number;
                    col.cells = vals.iter().map(|v| v["number"].as_f64().map(|f| num_value((f * times * 1e9).round() / 1e9)).unwrap_or(Value::Null)).collect();
                }
                "select" | "status" => {
                    (col.ty, col.options) = (PropType::Select, options());
                    for g in conf["groups"].as_array().into_iter().flatten() {
                        let ids = g["option_ids"].as_array().cloned().unwrap_or_default();
                        let names = conf["options"].as_array().into_iter().flatten().filter(|o| ids.contains(&o["id"])).filter_map(|o| o["name"].as_str().map(str::to_string)).collect();
                        col.groups.push((g["id"].as_str().unwrap_or("").into(), g["name"].as_str().unwrap_or("").into(), names));
                    }
                    col.cells = vals.iter().map(|v| json!(v[ty]["name"].as_str().unwrap_or(""))).collect();
                }
                "multi_select" => {
                    (col.ty, col.options) = (PropType::MultiSelect, options());
                    col.cells = vals.iter().map(|v| Value::Array(v[ty].as_array().into_iter().flatten().filter_map(|o| o["name"].as_str().map(|s| json!(s))).collect())).collect();
                }
                "date" => {
                    col.ty = PropType::Date;
                    col.cells = vals.iter().map(|v| json!(when(&v["date"]))).collect();
                }
                // (each row says them of itself: `data`)
                "created_time" => col.ty = PropType::CreatedTime,
                "last_edited_time" => col.ty = PropType::EditedTime,
                "created_by" => col.ty = PropType::CreatedBy,
                "last_edited_by" => col.ty = PropType::EditedBy,
                "unique_id" => (col.ty, col.unit) = (PropType::Id, conf["prefix"].as_str().filter(|p| !p.is_empty()).map(str::to_string)),
                "place" => {
                    col.ty = PropType::Place;
                    col.cells = vals.iter().map(|v| json!(place(&v["place"]).map(|p| p.encode()).unwrap_or_default())).collect();
                }
                "checkbox" => {
                    col.ty = PropType::Checkbox;
                    col.cells = vals.iter().map(|v| Value::Bool(v["checkbox"].as_bool().unwrap_or(false))).collect();
                }
                "url" | "email" | "phone_number" => {
                    col.ty = match ty {
                        "url" => PropType::Url,
                        "email" => PropType::Email,
                        _ => PropType::Phone,
                    };
                    col.cells = vals.iter().map(|v| json!(v[ty].as_str().unwrap_or(""))).collect();
                }
                "files" => {
                    col.ty = PropType::Files;
                    for (r, v) in rows.iter().zip(&vals) {
                        let items: Vec<String> = v["files"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|f| {
                                let name = f["name"].as_str().unwrap_or("").to_string();
                                let url = f[f["type"].as_str().unwrap_or("file")]["url"].as_str().unwrap_or("");
                                match self.path(url, up) {
                                    Some(p) => crate::cell_files::attachment_entry(&name, &p),
                                    None if f["type"] == "external" => url.to_string(),
                                    None => {
                                        self.notes.add(&tr!("store-import-note-notion-no-file"), Some(&name));
                                        crate::cell_files::attachment_entry(&name, &format!("https://www.notion.so/{}", plain_id(r["id"].as_str().unwrap_or(""))))
                                    }
                                }
                            })
                            .collect();
                        col.cells.push(items.into());
                    }
                }
                "people" => {
                    col.ty = PropType::Person;
                    for v in &vals {
                        let who: Vec<&Value> = v["people"].as_array().into_iter().flatten().collect();
                        for u in &who {
                            if let Some(e) = u["person"]["email"].as_str().or_else(|| self.emails.get(&plain_id(u["id"].as_str()?)).map(String::as_str)) {
                                col.emails.insert(self.person(u), json!(e));
                            }
                        }
                        col.cells.push(json!(who.into_iter().map(|u| self.person(u)).filter(|s| !s.is_empty()).collect::<Vec<_>>()));
                    }
                }
                "relation" => {
                    let to = conf["data_source_id"].as_str().map(plain_id).unwrap_or_default();
                    // (a table that was not brought: what is known of its pages)
                    let here = self.sources.contains_key(&to);
                    for v in &vals {
                        let ids: Vec<String> = v["relation"].as_array().into_iter().flatten().filter_map(|r| r["id"].as_str().map(plain_id)).collect();
                        let known: Vec<(String, String)> = ids.iter().filter_map(|i| self.target(i)).collect();
                        for _ in known.len()..ids.len() {
                            self.notes.add(&tr!("store-import-note-notion-unshared"), Some(name));
                        }
                        col.cells.push(match here {
                            true => ids.iter().map(|i| json!(format!("r_{i}"))).collect(),
                            false => json!(known.iter().map(|(t, i)| link(t, i)).collect::<Vec<_>>().join(", ")),
                        });
                    }
                    if here {
                        let back = conf["dual_property"]["synced_property_id"].as_str().map(|p| col_id(&crate::names::decode_percent(p)));
                        (col.ty, col.to) = (PropType::Relation, Some((to, back)));
                    }
                }
                "formula" if !fixed && conf["expression"].as_str().is_some_and(|e| !e.trim().is_empty()) => {
                    (col.ty, col.formula) = (PropType::Formula, conf["expression"].as_str().map(str::to_string));
                }
                "rollup" if !fixed && self.rolls(&source["properties"], conf).is_some() => {
                    (col.ty, col.rollup) = (PropType::Rollup, self.rolls(&source["properties"], conf));
                }
                "formula" | "rollup" => {
                    self.notes.add(&tr!("store-import-note-notion-results"), Some(name));
                    let kind = vals.iter().map(inner).find(|(t, v)| !v.is_null() && !t.is_empty() && *t != "unsupported" && *t != "incomplete").map(|x| x.0.to_string()).unwrap_or_default();
                    match kind.as_str() {
                        "number" => {
                            col.ty = PropType::Number;
                            // (a third is not worth sixteen figures)
                            col.cells = vals.iter().map(|v| inner(v).1.as_f64().map(|n| num_value((n * 1e4).round() / 1e4)).unwrap_or(Value::Null)).collect();
                        }
                        "boolean" => {
                            col.ty = PropType::Checkbox;
                            col.cells = vals.iter().map(|v| Value::Bool(inner(v).1.as_bool().unwrap_or(false))).collect();
                        }
                        "date" => {
                            col.ty = PropType::Date;
                            col.cells = vals.iter().map(|v| json!(when(inner(v).1))).collect();
                        }
                        _ => col.cells = vals.iter().map(|v| json!(self.shown(v))).collect(),
                    }
                }
                // What a page does with it, not a datum.
                "button" => continue,
                _ => col.cells = vals.iter().map(|v| json!(self.shown(v))).collect(),
            }
            for v in col.cells.iter().filter(|_| col.ty == PropType::Select) {
                if let Some(s) = v.as_str().filter(|s| !s.is_empty() && !col.options.iter().any(|o| o == s)) {
                    col.options.push(s.to_string());
                }
            }
            out.push(col);
        }
        // Two columns with the same name would be one.
        let mut seen: HashSet<String> = HashSet::new();
        for c in &mut out {
            let base = c.name.clone();
            let mut n = 2;
            while !seen.insert(c.name.to_lowercase()) {
                c.name = format!("{base} {n}");
                n += 1;
            }
        }
        // The formulas, with the names of here. What is a percentage is kept a hundred times larger.
        let percent = |name: &str| source["properties"][name]["number"]["format"] == "percent";
        let names: Vec<((String, String), String)> = out.iter().map(|c| (c.theirs.clone(), c.name.clone())).collect();
        let named = |f: &dyn Fn(&(String, String)) -> bool| names.iter().find(|n| f(&n.0)).map(|n| n.1.clone());
        for c in &mut out {
            let Some(f) = &c.formula else { continue };
            let by_id = |id: &str| named(&|t| t.0 == crate::names::decode_percent(id));
            let by_name = |n: &str| named(&|t| t.1 == n);
            let mut f = from_notion(f, &Names { by_id: &by_id, by_name: &by_name });
            for (t, name) in names.iter().filter(|(t, _)| percent(&t.1)) {
                let _ = t;
                let prop = format!("prop({})", json!(name));
                f = f.replace(&prop, &format!("{prop}.divide(100)"));
            }
            c.formula = Some(f);
        }
        out
    }

    /// A rollup said as Folio says it, if the table it looks at is here.
    fn rolls(&self, props: &Value, conf: &Value) -> Option<(String, String, &'static str)> {
        let op = rollup_op(conf["function"].as_str()?)?;
        let rel = props.as_object()?.values().find(|p| p["type"] == "relation" && (p["id"] == conf["relation_property_id"] || p["name"] == conf["relation_property_name"]))?;
        let to = self.source(&plain_id(rel["relation"]["data_source_id"].as_str()?))?.1;
        let there = to["source"]["properties"].as_object()?;
        let target = there.iter().find(|(n, p)| p["id"] == conf["rollup_property_id"] || conf["rollup_property_name"] == **n)?.1;
        let id = |p: &Value| p["id"].as_str().map(|i| col_id(&crate::names::decode_percent(i)));
        Some((id(rel)?, id(target)?, op))
    }

    /// The properties and the rows of a data source.
    fn data(&self, ds: &str, s: &Value, cols: &[Col]) -> Database {
        let mut t = Database::empty();
        t.properties = cols
            .iter()
            .map(|c| {
                let mut p = Property::new(&c.id, &c.name, c.ty);
                p.options = c.options.clone();
                p.unit = c.unit.clone();
                p.formula = c.formula.clone();
                if let Some((to, back)) = &c.to {
                    p.relation_target = Some(if to == ds { LOCAL.to_string() } else { self.shown[to].0.clone() });
                    p.back_relation = back.clone().filter(|b| *b != c.id);
                }
                if let Some((rel, target, op)) = &c.rollup {
                    (p.rollup_relation, p.rollup_target, p.rollup_op) = (Some(rel.clone()), Some(target.clone()), Some(op.to_string()));
                }
                if !c.emails.is_empty() {
                    p.extra.insert(folio_core::database::EMAILS.into(), Value::Object(c.emails.clone()));
                }
                p
            })
            .collect();
        let number = cols.iter().find(|c| c.ty == PropType::Id).map(|c| c.theirs.1.as_str());
        t.rows = s["rows"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(n, r)| {
                let mut row = Row::new(&format!("r_{}", plain_id(r["id"].as_str().unwrap_or(""))));
                row.values.extend(cols.iter().filter_map(|c| Some((c.id.clone(), c.cells.get(n)?.clone()))));
                let who = |k: &str| Some(self.person(&r[k])).filter(|w| !w.is_empty()).map(Value::from);
                use folio_core::database::stamp::*;
                for (k, v) in [(MADE, ms(&r["created_time"])), (CHANGED, ms(&r["last_edited_time"])), (MADE_BY, who("created_by")), (CHANGED_BY, who("last_edited_by")), (NUMBER, number.map(|n| r["properties"][n]["unique_id"]["number"].clone()).filter(Value::is_number))] {
                    row.extra.extend(v.map(|v| (k.to_string(), v)));
                }
                row
            })
            .collect();
        t
    }

    /// Any property in words.
    fn shown(&self, v: &Value) -> String {
        let (ty, i) = inner(v);
        match ty {
            "title" | "rich_text" => self.rich(i),
            "string" | "url" | "email" | "phone_number" => line(i.as_str().unwrap_or("")),
            "number" => i.as_f64().map(|f| num_value(f).to_string()).unwrap_or_default(),
            "boolean" | "checkbox" => (if i.as_bool() == Some(true) { "✓" } else { "" }).to_string(),
            "select" | "status" => line(i["name"].as_str().unwrap_or("")),
            "multi_select" => i.as_array().into_iter().flatten().filter_map(|o| o["name"].as_str()).map(line).collect::<Vec<_>>().join(", "),
            "date" => {
                let of = |k: &str| i[k].as_str().map(|s| pretty_date(&moment(s)));
                [of("start"), of("end")].into_iter().flatten().collect::<Vec<_>>().join(" → ")
            }
            "created_time" | "last_edited_time" => i.as_str().map(|s| pretty_date(&moment(s))).unwrap_or_default(),
            "people" => i.as_array().into_iter().flatten().map(|u| line(&self.person(u))).collect::<Vec<_>>().join(", "),
            "created_by" | "last_edited_by" => line(&self.person(i)),
            "relation" => i.as_array().into_iter().flatten().filter_map(|r| self.target(&plain_id(r["id"].as_str()?))).map(|(t, i)| link(&t, &i)).collect::<Vec<_>>().join(", "),
            "files" => i.as_array().into_iter().flatten().filter_map(|f| f["name"].as_str()).map(line).collect::<Vec<_>>().join(", "),
            "unique_id" => i["number"].as_i64().map(|n| i["prefix"].as_str().filter(|p| !p.is_empty()).map(|p| format!("{p}-{n}")).unwrap_or_else(|| n.to_string())).unwrap_or_default(),
            "place" => place(i).map(|p| line(&p.label())).unwrap_or_default(),
            "verification" => (if i["state"] == "verified" { "✓" } else { "" }).to_string(),
            "rollup" => i["array"].as_array().into_iter().flatten().map(|x| self.shown(x)).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
            _ => String::new(),
        }
    }

    /// The tables of a database: one for each of its data sources, or of those it is linked to.
    fn tables(&mut self, id: &str, up: &str, out: &mut Blocks) {
        let Some(db) = self.items[id].db.clone() else { return };
        let linked = self.linked(id);
        let of: Vec<String> = if linked { self.linked_to(id) } else { db["sources"].as_array().into_iter().flatten().filter_map(|s| s["source"]["id"].as_str().map(plain_id)).collect() };
        let title = Some(self.items[id].title.clone()).filter(|t| !t.is_empty() && t != "Untitled");
        for ds in &of {
            let mut called = title.clone();
            let Some((home, source)) = self.source(ds) else { continue };
            let views: Vec<Value> = db["views"].as_array().into_iter().flatten().filter(|v| plain_id(v["data_source_id"].as_str().unwrap_or("")) == *ds || v["data_source_id"].is_null() && of.len() == 1).cloned().collect();
            if linked {
                let name = title.clone().filter(|_| of.len() == 1).unwrap_or_else(|| self.items[&home].title.clone());
                // Nothing that can be shown: the table is one click away.
                if !views.iter().any(|v| v["type"].as_str().and_then(view_type).is_some()) {
                    let to = self.target(&home).map_or(home, |t| t.1);
                    out.push("paragraph", &link(&name, &to), 0, None, Map::new());
                    continue;
                }
                called = Some(name);
            } else if of.len() > 1 {
                called = Some(title_of(&source["source"]));
            }
            // (what is said of a table, once: by its own block)
            let kept = linked.then(|| std::mem::take(&mut self.notes));
            let t = self.table(ds, &home, &source, up);
            if let Some(k) = kept {
                self.notes = k;
            }
            let mut extra = Map::new();
            if let Some(name) = called.filter(|n| !n.trim().is_empty()) {
                extra.insert(folio_core::database::TITLE.into(), json!(line(&name)));
            }
            if let Some((group, _)) = self.shown.get(ds) {
                extra.insert(folio_store::SYNC_GROUP.into(), json!(group));
                if linked {
                    extra.insert(folio_core::database::PLACE.into(), json!(id));
                }
            }
            out.push("database", &t.encode(), 0, None, extra);
        }
    }

    /// A data source, with its rows, and its database.
    fn source(&self, ds: &str) -> Option<(String, Value)> {
        let home = self.sources.get(ds)?;
        let all = self.items[home].db.as_ref()?["sources"].as_array()?;
        Some((home.clone(), all.iter().find(|s| s["source"]["id"].as_str().map(plain_id).as_deref() == Some(ds))?.clone()))
    }

    /// The table of a data source with all its views: its own and, each in its place, those of the databases linked to it.
    fn table(&mut self, ds: &str, home: &str, s: &Value, up: &str) -> Database {
        let views_of = |c: &Copy, id: &str, alone: bool| -> Vec<Value> {
            let all = c.items[id].db.as_ref().and_then(|d| d["views"].as_array().cloned()).unwrap_or_default();
            all.into_iter().filter(|v| plain_id(v["data_source_id"].as_str().unwrap_or("")) == *ds || v["data_source_id"].is_null() && alone).collect()
        };
        let alone = self.items[home].db.as_ref().and_then(|d| d["sources"].as_array()).is_some_and(|s| s.len() == 1);
        let own = views_of(self, home, alone);
        let rows = s["rows"].as_array().cloned().unwrap_or_default();
        let mut cols = self.columns(&s["source"], &rows, &own.iter().collect::<Vec<_>>(), up);
        // The pictures of the cards that are not of a column: one of their own, in no view.
        let all: Vec<Value> = own.iter().cloned().chain(self.shown.get(ds).map(|s| s.1.clone()).unwrap_or_default().iter().flat_map(|id| views_of(self, id, false))).collect();
        for kind in ["page_cover", "page_content"] {
            if all.iter().any(|v| v["configuration"]["cover"]["type"] == kind) {
                cols.extend(self.pictures(kind, &rows, up, cols.len()));
            }
        }
        let mut t = self.data(ds, s, &cols);
        t.views = self.views(&own, &cols, "v");
        if t.views.is_empty() {
            t.views.push(View::new("v_1", ViewType::Table.label(), ViewType::Table));
        }
        t.active_view_id = t.tabs().first().map(|v| v.id.clone());
        for id in self.shown.get(ds).map(|s| s.1.clone()).unwrap_or_default() {
            let about = self.about(&id, &s["source"], &cols);
            let theirs = views_of(self, &id, false);
            for mut v in self.views(&theirs, &cols, &format!("v_{id}")) {
                if v.filter.is_none() && v.ty != ViewType::Panel && let Some(c) = &about {
                    let mut g = Group::new(Logic::And);
                    g.conditions.push(c.clone());
                    v.filter = Some(g);
                }
                t.views.push(v);
                t.set_view_place(t.views.len() - 1, &id);
            }
        }
        t
    }

    /// The cover of each row, or the first picture in its page.
    fn pictures(&self, kind: &str, rows: &[Value], up: &str, n: usize) -> Option<Col> {
        let of = |r: &Value| -> Option<String> {
            if kind == "page_cover" {
                return self.cover(r, up);
            }
            let page = self.page(&plain_id(r["id"].as_str()?))?;
            let first = mentions(page["markdown"].as_str()?).pictures.into_iter().next()?;
            self.path(&first, up).or_else(|| Some(first).filter(|u| u.starts_with("https://") && !self.files.contains_key(u)))
        };
        let cells: Vec<Value> = rows
            .iter()
            .map(|r| match of(r) {
                Some(p) if p.starts_with("https://") => json!([p]),
                Some(p) => json!([crate::cell_files::attachment_entry(p.rsplit('/').next().unwrap_or(&p), &p)]),
                None => json!([]),
            })
            .collect();
        if cells.iter().all(|c| *c == json!([])) {
            return None;
        }
        let name = if kind == "page_cover" { tr!("store-import-notion-cover") } else { tr!("store-import-notion-picture") };
        Some(Col { id: format!("p_c{n}p"), theirs: (kind.into(), String::new()), name, ty: PropType::Files, cells, was: kind.into(), ..Default::default() })
    }

    /// In the page of a row, a linked database shows what is of that row (the tasks of a project), and Notion does not say
    /// so in the filter: it is the column that points at the table of the page, if there is only one. With that column
    /// empty in every row there is nothing to tell by, and all are shown.
    fn about(&self, id: &str, source: &Value, cols: &[Col]) -> Option<Condition> {
        let page = self.items[id].parent.clone()?;
        let row = self.items[&page].row.as_ref()?;
        let of = row["parent"]["data_source_id"].as_str().map(plain_id).or_else(|| {
            let sources = self.items[self.items[&page].parent.as_ref()?].db.as_ref()?["sources"].as_array()?.clone();
            let s = sources.iter().find(|s| s["rows"].as_array().is_some_and(|r| r.iter().any(|r| r["id"].as_str().map(plain_id).as_deref() == Some(&page))))?;
            s["source"]["id"].as_str().map(plain_id)
        })?;
        let mut to = source["properties"].as_object()?.iter().filter(|(_, p)| p["relation"]["data_source_id"].as_str().map(plain_id).as_deref() == Some(&of));
        let (name, _) = to.next().filter(|_| to.next().is_none())?;
        let col = cols.iter().find(|c| c.theirs.1 == *name).filter(|c| c.cells.iter().any(|x| x.as_array().is_some_and(|a| !a.is_empty()) || x.as_str().is_some_and(|t| !t.is_empty())))?;
        let title = &self.items[&page].title;
        let what = if col.ty == PropType::Relation { format!("r_{page}") } else { link(title, &page) };
        (col.ty == PropType::Relation || !title.is_empty()).then(|| Condition::new(&col.id, FilterOp::Contains, Some(json!(what))))
    }

    /// The views `all`, each dashboard with those it shows.
    fn views(&mut self, all: &[Value], cols: &[Col], id: &str) -> Vec<View> {
        let mut out: Vec<(String, View)> = Vec::new();
        for (n, v) in all.iter().enumerate() {
            let Some(mut made) = self.view(v, cols) else { continue };
            made.id = format!("{id}_{}", n + 1);
            out.push((plain_id(v["id"].as_str().unwrap_or("")), made));
        }
        for v in all.iter().filter(|v| v["type"] == "dashboard") {
            let mut tiles = Vec::new();
            for row in v["configuration"]["rows"].as_array().into_iter().flatten() {
                let of = |w: &Value| out.iter().find(|o| !o.0.is_empty() && Some(&o.0) == w["view_id"].as_str().map(plain_id).as_ref() && o.1.ty != ViewType::Panel).map(|o| o.1.id.clone());
                let mut line: Vec<Tile> = row["widgets"].as_array().into_iter().flatten().filter_map(|w| Some(Tile::new(&of(w)?, w["width"].as_u64().unwrap_or(GRID as u64).min(GRID as u64) as u8))).collect();
                // Each row ends where theirs does: the last one takes what is left.
                let taken: u32 = line.iter().map(|t| t.wide as u32).sum();
                if let Some(t) = line.last_mut().filter(|_| taken < GRID as u32) {
                    t.wide += GRID - taken as u8;
                }
                tiles.extend(line);
            }
            let own = plain_id(v["id"].as_str().unwrap_or(""));
            if let Some(o) = out.iter_mut().find(|o| o.0 == own && o.1.ty == ViewType::Panel) {
                o.1.panel = tiles;
            }
        }
        // (one with nothing that can be shown says nothing)
        out.into_iter().map(|o| o.1).filter(|v| v.ty != ViewType::Panel || !v.panel.is_empty()).collect()
    }

    fn view(&mut self, v: &Value, cols: &[Col]) -> Option<View> {
        let Some(ty) = view_type(v["type"].as_str()?) else {
            self.notes.add(&tr!("store-import-note-notion-views"), v["name"].as_str());
            return None;
        };
        let conf = &v["configuration"];
        let of = |key: &Value| -> Option<&Col> {
            let k = key.as_str()?;
            let k = crate::names::decode_percent(k);
            cols.iter().find(|c| c.theirs.0 == k).or_else(|| cols.iter().find(|c| c.theirs.1 == k)).or_else(|| cols.iter().find(|c| c.was == k && k.ends_with("_time")))
        };
        let name = v["name"].as_str().filter(|n| !n.trim().is_empty()).unwrap_or(ty.label());
        // (Folio's boards are of options: without any, its rows at least)
        let ty = if ty == ViewType::Board && !cols.iter().any(|c| c.ty == PropType::Select) { ViewType::Table } else { ty };
        let mut out = View::new("v", name, ty);
        if ty == ViewType::Board {
            // (Folio groups by an option)
            let by = of(&conf["group_by"]["property_id"]).filter(|c| c.ty == PropType::Select).or_else(|| cols.iter().find(|c| c.ty == PropType::Select));
            out.group_by = by.map(|c| c.id.clone());
            out.group_by.as_ref()?;
        }
        let days = |c: &&Col| c.ty.is_date() || c.ty.is_computed();
        let day = of(&conf["date_property_id"]).filter(days).or_else(|| cols.iter().find(|c| c.ty == PropType::Date)).or_else(|| cols.iter().find(|c| c.ty.is_date()));
        match ty {
            ViewType::Calendar => out.calendar_date = Some(day?.id.clone()),
            ViewType::Timeline => {
                out.timeline_start = Some(day?.id.clone());
                out.timeline_end = of(&conf["end_date_property_id"]).filter(days).map(|c| c.id.clone());
            }
            ViewType::Form => {
                out.form.closed = conf["is_form_closed"] == true;
            }
            ViewType::Map => {
                out.map_by = of(&conf["map_by"]).or_else(|| of(&conf["map_by"]["property_id"])).filter(|c| c.ty == PropType::Place).or_else(|| cols.iter().find(|c| c.ty == PropType::Place)).map(|c| c.id.clone());
            }
            ViewType::Chart => out.chart = chart_of(conf, &of, cols.iter().find(|c| c.was == "title").map_or("", |c| c.id.as_str())),
            _ => {}
        }
        if matches!(ty, ViewType::Gallery | ViewType::Board) {
            let c = &conf["cover"];
            out.gallery_image = match c["type"].as_str() {
                Some(own @ ("page_cover" | "page_content")) => cols.iter().find(|c| c.was == own),
                _ => of(&c["property_id"]),
            }
            .map(|c| c.id.clone());
            out.card_size = conf["cover_size"].as_str().and_then(folio_core::database::Card::from_stored);
            out.whole_picture = conf["cover_aspect"] == "contain";
        }
        if folio_core::database::layout::groups(ty) {
            let g = &conf["group_by"];
            out.rows_by = of(&g["property_id"]).filter(|c| folio_core::database::layout::groups_by(c.ty)).map(|c| c.id.clone());
            // (of a formula, as its result)
            let step = g["group_by"].as_str().or_else(|| g["group_by"]["group_by"].as_str());
            out.rows_step = step.and_then(Step::from_stored).unwrap_or(out.rows_step);
            out.hide_empty = g["hide_empty_groups"] == true;
        }
        out.wrap = conf["wrap_cells"] == true;
        let shown = conf["properties"].as_array().cloned().unwrap_or_default();
        let hidden: Vec<&Col> = shown.iter().filter(|p| p["visible"] == false).filter_map(|p| of(&p["property_id"])).collect();
        let drawn = |c: &Col| matches!(c.was.as_str(), "page_cover" | "page_content");
        if !hidden.is_empty() || cols.iter().any(drawn) {
            out.visible = cols.iter().filter(|c| !drawn(c)).filter(|c| c.was == "title" || !hidden.iter().any(|h| h.theirs == c.theirs)).map(|c| c.id.clone()).collect();
        }
        for p in &shown {
            if let (Some(c), Some(w)) = (of(&p["property_id"]), p["width"].as_f64()) {
                out.set_width(&c.id, w as f32);
            }
        }
        for s in v["sorts"].as_array().into_iter().flatten() {
            if let Some(c) = of(&s["property"]) {
                out.sorts.push(SortSpec::new(&c.id, s["direction"] == "descending"));
            }
        }
        // The filter of the view and the quick ones over it, each a property: `{"Estado": {"status": {…}}}`.
        let quick = v["quick_filters"].as_object().into_iter().flatten().filter(|(_, r)| r.as_object().is_some_and(|r| !r.is_empty()));
        let quick = quick.map(|(p, r)| {
            let mut f = r.clone();
            f["property"] = json!(p);
            f
        });
        let mut all = Group::new(Logic::And);
        for f in Some(v["filter"].clone()).filter(Value::is_object).into_iter().chain(quick) {
            match self.filter(&f, &of) {
                Some(Rule::Group(g)) => all.groups.push(g),
                Some(Rule::One(c)) => all.conditions.push(c),
                None => self.notes.add(&tr!("store-import-note-notion-filters"), Some(name)),
            }
        }
        out.filter = match (all.conditions.len(), all.groups.len()) {
            (0, 0) => None,
            (0, 1) => all.groups.pop(),
            _ => Some(all),
        };
        Some(out)
    }

    /// `None` when Folio has no way to say all of it: half a filter would show other rows.
    fn filter<'a>(&self, f: &Value, of: &dyn Fn(&Value) -> Option<&'a Col>) -> Option<Rule> {
        for (k, logic) in [("and", Logic::And), ("or", Logic::Or)] {
            if let Some(a) = f[k].as_array() {
                let mut g = Group::new(logic);
                for x in a {
                    match self.filter(x, of)? {
                        Rule::One(c) => g.conditions.push(c),
                        Rule::Group(x) => g.groups.push(x),
                    }
                }
                return Some(Rule::Group(g));
            }
        }
        // (when a page was made or changed, that may not be a column)
        let col = of(if f["property"].is_null() { &f["timestamp"] } else { &f["property"] })?;
        let (_, mut rule) = f.as_object()?.iter().find(|(k, v)| *k != "property" && v.is_object())?;
        // A formula says first the type of its result, and a rollup, whether it is of any, of all or of none.
        let mut each = None;
        while let Some((k, v)) = rule.as_object()?.iter().next().filter(|(k, v)| v.is_object() && !is_stretch(k)) {
            if let "any" | "every" | "none" = k.as_str() {
                each = Some(k.clone());
            }
            rule = v;
        }
        let (op, v) = rule.as_object().filter(|o| o.len() == 1)?.iter().next()?;
        let one = |op: FilterOp, v: Option<Value>| {
            let mut c = Condition::new(&col.id, op, v);
            if let Some(e) = &each {
                c.extra.insert(EACH.into(), json!(e));
            }
            Some(Rule::One(c))
        };
        if is_stretch(op) {
            let mut words = op.split('_');
            let name = format!("{}{}", words.next()?, words.map(|w| w[..1].to_uppercase() + &w[1..]).collect::<String>());
            return one(FilterOp::Within, Some(json!(name)));
        }
        let looks_date = |s: &str| s.len() >= 10 && folio_core::database::value::parse_date(s).is_some();
        let say = |v: &Value| -> Option<Value> {
            let name = |s: &str| -> Option<String> {
                Some(match s {
                    "me" if matches!(col.was.as_str(), "people" | "created_by" | "last_edited_by") || col.ty.is_computed() => ME.into(),
                    "today" => "@today".into(),
                    "tomorrow" => "@tomorrow".into(),
                    "yesterday" => "@yesterday".into(),
                    "one_week_ago" => "@weekAgo".into(),
                    "one_week_from_now" => "@weekAhead".into(),
                    "one_month_ago" => "@monthAgo".into(),
                    "one_month_from_now" => "@monthAhead".into(),
                    s if matches!(col.was.as_str(), "people" | "created_by" | "last_edited_by") => self.people.get(&plain_id(s)).cloned()?,
                    s if col.ty == PropType::Relation => format!("r_{}", plain_id(s)),
                    s if col.was == "relation" => self.target(&plain_id(s)).map(|(t, i)| link(&t, &i))?,
                    // (what a rollup shows of a relation or of people)
                    s if col.ty.is_computed() && s.len() == 36 && plain_id(s).len() == 32 => self.people.get(&plain_id(s)).cloned().or_else(|| self.target(&plain_id(s)).map(|t| t.0))?,
                    s if (col.ty.is_date() || col.ty.is_computed()) && looks_date(s) => moment(s),
                    s if col.ty.is_date() => return Some(s.to_string()).filter(|s| looks_date(s)),
                    s => s.to_string(),
                })
            };
            match v {
                Value::String(s) => Some(Value::String(name(s)?)),
                Value::Number(n) if col.unit.as_deref() == Some("%") => Some(num_value(n.as_f64()? * 100.)),
                Value::Number(_) | Value::Bool(_) => Some(v.clone()),
                _ => None,
            }
        };
        // Those that ask for several things at once.
        if let Some(a) = v.as_array() {
            let not = op.starts_with("does_not") || op == "group_does_not_equal";
            if op.starts_with("group_") {
                let mut g = Group::new(if not { Logic::And } else { Logic::Or });
                for x in a {
                    let Rule::Group(x) = states(col, x.as_str()?, !not)? else { return None };
                    g.groups.push(x);
                }
                return Some(Rule::Group(g));
            }
            if !matches!(op.as_str(), "equals" | "contains" | "does_not_equal" | "does_not_contain") {
                return None;
            }
            let all = a.iter().map(&say).collect::<Option<Vec<_>>>()?;
            if FilterOp::InList.fits(col.ty) {
                return one(if not { FilterOp::NotInList } else { FilterOp::InList }, Some(Value::Array(all)));
            }
            let mut g = Group::new(if not { Logic::And } else { Logic::Or });
            let how = if op.ends_with("equals") || op.ends_with("equal") { [FilterOp::Equals, FilterOp::NotEquals] } else { [FilterOp::Contains, FilterOp::NotContains] };
            g.conditions = all.into_iter().filter_map(|v| if let Some(Rule::One(c)) = one(how[usize::from(not)], Some(v)) { Some(c) } else { None }).collect();
            return Some(Rule::Group(g));
        }
        let op = match op.as_str() {
            "is_empty" => return one(FilterOp::IsEmpty, None),
            "is_not_empty" => return one(FilterOp::IsNotEmpty, None),
            "group_equals" => return states(col, v.as_str()?, true),
            "group_does_not_equal" => return states(col, v.as_str()?, false),
            "equals" => FilterOp::Equals,
            "does_not_equal" => FilterOp::NotEquals,
            "contains" => FilterOp::Contains,
            "does_not_contain" => FilterOp::NotContains,
            "starts_with" => FilterOp::StartsWith,
            "ends_with" => FilterOp::EndsWith,
            "greater_than" | "after" => FilterOp::GreaterThan,
            "less_than" | "before" => FilterOp::LessThan,
            "greater_than_or_equal_to" | "on_or_after" => FilterOp::AtLeast,
            "less_than_or_equal_to" | "on_or_before" => FilterOp::AtMost,
            _ => return None,
        };
        one(op, Some(say(v)?))
    }
}

/// A chart. What has no place in Folio's (limits of the axis, colours by value…) is left as Folio does it.
fn chart_of<'a>(conf: &Value, of: &dyn Fn(&Value) -> Option<&'a Col>, first: &str) -> Chart {
    let is = |k: &str| conf[k].as_str().unwrap_or("");
    let group = |k: &str| of(&conf[k]["property_id"]);
    let mut c = Chart { kind: ChartKind::from_stored(is("chart_type")).unwrap_or(ChartKind::Column), ..Chart::default() };
    // (one column for each row, when it does not group: its value is what is added)
    let (x, plain) = (group("x_axis").or_else(|| of(&conf["x_axis_property_id"])), of(&conf["y_axis_property_id"]));
    c.x = Some(x.map_or_else(|| first.to_string(), |c| c.id.clone()));
    let by = conf["x_axis"]["group_by"].as_str().or(conf["stack_by"]["group_by"].as_str()).unwrap_or("");
    c.step = Step::from_stored(by).unwrap_or(Step::Month);
    let y = if c.kind == ChartKind::Number { &conf["value"] } else { &conf["y_axis"] };
    let agg = match y["aggregator"].as_str().unwrap_or(if plain.is_some() { "sum" } else { "count" }) {
        "count_values" | "not_empty" => Agg::Filled,
        "average" => Agg::Avg,
        "percent_empty" => Agg::PercentEmpty,
        "percent_not_empty" => Agg::PercentFilled,
        "percent_checked" => Agg::PercentChecked,
        "percent_unchecked" => Agg::PercentUnchecked,
        a => Agg::from_stored(a).unwrap_or(Agg::Count),
    };
    let measured = of(&y["property_id"]).or(plain);
    if let Some(m) = measured.filter(|m| agg.fits(m.ty)) {
        (c.agg, c.y) = (agg, Some(m.id.clone()));
    }
    let days = x.is_some_and(|c| c.ty.is_date());
    c.order = match is("sort") {
        "x_ascending" if !days => Order::Az,
        "x_descending" => Order::Za,
        "y_ascending" => Order::Low,
        "y_descending" => Order::High,
        _ => Order::Own,
    };
    c.by = group("stack_by").map(|c| c.id.clone());
    c.split = match is("group_style") {
        "percent" => Split::Percent,
        "side_by_side" => Split::Beside,
        _ => Split::Stacked,
    };
    c.theme = Theme::from_stored(is("color_theme")).unwrap_or(Theme::Accent);
    c.tall = match is("height") {
        "extra_large" => Tall::Huge,
        h => Tall::from_stored(h).unwrap_or(Tall::Medium),
    };
    c.legend = is("legend_position") != "off" || is("donut_labels").starts_with("name");
    c.labels = if c.kind == ChartKind::Donut { is("donut_labels") != "none" } else { conf["show_data_labels"] == true };
    c.all = conf["hide_empty_groups"] == false;
    c.running = conf["cumulative"] == true;
    c.smooth = conf["smooth_line"] == true;
    c.axis_names = !matches!(is("axis_labels"), "" | "none");
    let times = if measured.is_some_and(|m| m.unit.as_deref() == Some("%")) { 100. } else { 1. };
    c.marks = conf["reference_lines"].as_array().into_iter().flatten().filter_map(|l| Some(Mark { value: l["value"].as_f64()? * times, label: l["label"].as_str().unwrap_or("").trim().into() })).collect();
    c.caption = conf["caption"].as_str().unwrap_or("").trim().into();
    c
}

fn view_type(name: &str) -> Option<ViewType> {
    Some(match name {
        "table" => ViewType::Table,
        "list" => ViewType::List,
        "board" => ViewType::Board,
        "calendar" => ViewType::Calendar,
        "gallery" => ViewType::Gallery,
        "timeline" => ViewType::Timeline,
        "chart" => ViewType::Chart,
        "dashboard" => ViewType::Panel,
        "form" | "form_editor" => ViewType::Form,
        "map" => ViewType::Map,
        _ => return None,
    })
}

/// `this_week` and the like.
fn is_stretch(op: &str) -> bool {
    matches!(op.split_once('_'), Some(("this" | "past" | "next", "week" | "month" | "year")))
}

/// A group of the states of a column: all of them.
fn states(col: &Col, group: &str, is: bool) -> Option<Rule> {
    let of = col.groups.iter().find(|g| g.0 == group || g.1.to_lowercase() == group.to_lowercase())?;
    let mut g = Group::new(if is { Logic::Or } else { Logic::And });
    g.conditions.extend(of.2.iter().map(|o| Condition::new(&col.id, if is { FilterOp::Equals } else { FilterOp::NotEquals }, Some(json!(o)))));
    Some(Rule::Group(g)).filter(|_| !of.2.is_empty())
}

enum Rule {
    One(Condition),
    Group(Group),
}

struct Writer<'a> {
    copy: Copy,
    root: PathBuf,
    sections: bool,
    /// The row each page is, by id.
    rows: HashMap<String, Value>,
    progress: &'a Progress,
}

impl Writer<'_> {
    fn up(depth: usize) -> String {
        "../".repeat(depth)
    }

    fn save(&self, dir: &[String], n: usize, id: &str, title: &str, folio: Map<String, Value>, object: Option<&Value>, body: &str) -> Result<()> {
        let up = Self::up(dir.len());
        let mut fields = vec![("title".to_string(), json!(title)), ("id".to_string(), json!(id)), ("order".to_string(), json!(n))];
        let mut folio = folio;
        if let Some(o) = object {
            if let Some(i) = self.copy.icon(o, &up) {
                fields.push(("emoji".into(), json!(i)));
            }
            if let Some(c) = self.copy.cover(o, &up) {
                folio.insert("cover".into(), json!({"kind": "image", "value": c}));
            }
            let about = words(&o["description"]);
            if !about.trim().is_empty() {
                folio.insert("description".into(), json!(about.trim()));
            }
            for (k, theirs) in [("created", "created_time"), ("updated", "last_edited_time")] {
                if let Some(t) = o[theirs].as_str() {
                    fields.push((k.into(), json!(t)));
                }
            }
        }
        if !folio.is_empty() {
            fields.push(("folio".into(), Value::Object(folio)));
        }
        let mut path = self.root.clone();
        path.extend(dir);
        fs::create_dir_all(&path)?;
        fs::write(path.join(format!("{n}.md")), frontmatter::write(&fields) + body)?;
        Ok(())
    }

    fn write(&mut self, id: &str, dir: &[String], n: usize) -> Result<()> {
        self.progress.check()?;
        let up = Self::up(dir.len());
        let item = &self.copy.items[id];
        let (title, mut kids) = (item.title.clone(), item.kids.clone());
        let row = item.row.clone();
        let top = dir.is_empty() && self.sections;
        let mut folio = Map::new();
        let (object, blocks) = match item.db.clone() {
            Some(db) => {
                let mut b = Blocks::default();
                self.copy.tables(id, &up, &mut b);
                self.properties(&db);
                (db["database"].clone(), b)
            }
            None => {
                let object = row.unwrap_or_else(|| self.copy.page(id).map(|p| p["page"].clone()).unwrap_or_default());
                (object, self.copy.text(id, &up, false))
            }
        };
        if let Some(r) = self.rows.remove(id) {
            folio.insert(ROW_OF.into(), r);
        }
        let mut inside = dir.to_vec();
        inside.push(n.to_string());
        let mut first = 1;
        if top {
            // A section is a name in the tree: what the page says goes in one of its pages.
            let only_links = blocks.0.iter().all(|b| b["type"] == "paragraph" && b["text"].as_str().is_some_and(|t| t.starts_with('[') && t.contains("](folio://open/") && t.ends_with(')')));
            let mut f = Map::new();
            f.insert("isSection".into(), json!(true));
            let own = !only_links;
            self.save(dir, n, &if own { format!("section-{id}") } else { id.to_string() }, &title, f, (!own).then_some(&object), "")?;
            if own {
                // (its files are one folder up from there)
                let up = Self::up(inside.len());
                let notes = std::mem::take(&mut self.copy.notes);
                let blocks = if self.copy.items[id].db.is_some() {
                    let mut b = Blocks::default();
                    self.copy.tables(id, &up, &mut b);
                    b
                } else {
                    self.copy.text(id, &up, false)
                };
                self.copy.notes = notes;
                self.save(&inside, first, id, &title, folio, Some(&object), &blocks.markers())?;
                first += 1;
                if self.copy.items[id].db.is_some() {
                    inside.push("1".into());
                    first = 1;
                }
            }
        } else {
            self.save(dir, n, id, &title, folio, Some(&object), &blocks.markers())?;
        }
        self.progress.step();
        // The rows of a table inside the page: together in a folder, after its pages.
        let (tables, rest): (Vec<_>, Vec<_>) = kids.drain(..).partition(|k| self.copy.placed.contains_key(k));
        for k in &rest {
            self.write(k, &inside, first)?;
            first += 1;
        }
        for t in &tables {
            let item = &self.copy.items[t];
            let (title, rows, db) = (item.title.clone(), item.kids.clone(), item.db.clone());
            if let Some(db) = &db {
                self.properties(db);
            }
            if rows.is_empty() {
                continue;
            }
            let mut f = Map::new();
            f.insert("isFolder".into(), json!(true));
            self.save(&inside, first, &format!("rows-{t}"), &title, f, db.as_ref().map(|d| &d["database"]), "")?;
            let mut deeper = inside.clone();
            deeper.push(first.to_string());
            first += 1;
            for (k, r) in rows.iter().enumerate() {
                self.write(r, &deeper, k + 1)?;
            }
        }
        Ok(())
    }

    /// Which row each page of a database is: it shows what the table says of it.
    fn properties(&mut self, db: &Value) {
        for s in db["sources"].as_array().into_iter().flatten() {
            let Some((group, _)) = self.copy.shown.get(&plain_id(s["source"]["id"].as_str().unwrap_or(""))) else { continue };
            for id in s["rows"].as_array().into_iter().flatten().filter_map(|r| r["id"].as_str().map(plain_id)) {
                self.rows.insert(id.clone(), row_of(group, &format!("r_{id}")));
            }
        }
    }
}

/// Write the folder; what was approximate, and how many databases there are.
fn convert(dir: &Path, sections: bool, progress: &Progress) -> Result<(Tally, usize)> {
    let space = json_of(&dir.join("space.json")).context("space.json")?;
    let root = dir.join(BOOK);
    fs::create_dir_all(&root)?;
    // What an import that was cut left written.
    for e in fs::read_dir(&root)?.flatten() {
        let name = e.file_name();
        if name.to_str().is_some_and(|n| n.trim_end_matches(".md").bytes().all(|c| c.is_ascii_digit())) {
            let p = e.path();
            if p.is_dir() { fs::remove_dir_all(p)? } else { fs::remove_file(p)? }
        }
    }
    fs::write(root.join(MARK), "")?;
    let mut copy = Copy::read(dir)?;
    let total = copy.items.len();
    // Which databases show inside a page.
    let with: Vec<String> = copy.items.iter().filter(|(_, i)| i.db.is_none() && i.kids.iter().any(|k| copy.items[k].db.is_some())).map(|(k, _)| k.clone()).collect();
    for id in with {
        copy.text(&id, "", true);
    }
    copy.notes = Tally::default();
    let mut top: Vec<String> = space["top"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(plain_id)).filter(|t| copy.items.get(t).is_some_and(|i| i.parent.is_none())).collect();
    let mut rest: Vec<String> = copy.items.iter().filter(|(id, i)| i.parent.is_none() && !top.contains(id)).map(|(id, _)| id.clone()).collect();
    rest.sort();
    top.extend(rest);
    let databases = copy.items.iter().filter(|(id, i)| i.db.is_some() && !copy.linked(id)).count();
    progress.stage("Convirtiendo", total);
    let mut w = Writer { copy, root, sections, rows: HashMap::new(), progress };
    for (n, id) in top.iter().enumerate() {
        w.write(id, &[], n + 1)?;
    }
    Ok((w.copy.notes, databases))
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::database::cell_text;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa1";
    const B: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa2";
    const DB: &str = "ddddddddddddddddddddddddddddddd1";
    const DS: &str = "ddddddddddddddddddddddddddddddd2";
    const R1: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb1";
    const R2: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb2";
    const ANA: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeee1";

    fn rich(t: &str) -> Value {
        json!([{"type": "text", "plain_text": t, "annotations": {}}])
    }

    fn page(title: &str, more: Value) -> Value {
        let mut p = json!({"created_time": "2026-01-02T03:04:05.000Z", "properties": {"title": {"id": "title", "type": "title", "title": rich(title)}}});
        p.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default());
        p
    }

    /// A workspace: a page with a table inside, whose rows have pages, and a subpage.
    fn space(dir: &Path) {
        let put = |p: &str, v: Value| {
            let p = dir.join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, v.to_string()).unwrap();
        };
        let put_text = |p: &str, t: &[u8]| {
            fs::create_dir_all(dir.join(p).parent().unwrap()).unwrap();
            fs::write(dir.join(p), t).unwrap();
        };
        put_text("book/files/1/foto (1).png", b"png");
        put_text("book/files/2/notas.md", b"# no soy una pagina");
        put("space.json", json!({"name": "Espacio", "top": [A]}));
        put("people.json", json!({ANA: "Ana"}));
        put("files.json", json!({"https://f.aws/foto": "files/1/foto (1).png", "https://f.aws/notas": "files/2/notas.md"}));
        let md = format!(
            "Hola\n\n![pie](https://f.aws/foto?X-Amz-Signature=1)\n\n<page url=\"https://www.notion.so/{B}\">Hija</page>\n\n<database url=\"https://www.notion.so/{DB}\" data-source-url=\"collection://{DS}\" inline=\"true\">Tareas</database>\n\n<span discussion-urls=\"discussion://{R2}\">esto</span>"
        );
        put(&format!("pages/{A}.json"), json!({
            "page": page("Casa", json!({"icon": {"type": "file", "file": {"url": "https://f.aws/foto?X-Amz-Signature=2"}}, "cover": {"type": "external", "external": {"url": "https://x.es/a.jpg"}}})),
            "markdown": md,
            "comments": [{"discussion_id": R2, "created_time": "2026-02-03T10:00:00.000Z", "created_by": {"id": ANA}, "rich_text": rich("Bien")}],
        }));
        put(&format!("pages/{B}.json"), json!({"page": page("Hija", json!({"icon": {"type": "emoji", "emoji": "🌱"}})), "markdown": format!("Ver <mention url=\"https://www.notion.so/{DB}\" type=\"database\" /> y <mention url=\"https://www.notion.so/{R1}\" />")}));
        put(&format!("pages/{R1}.json"), json!({"markdown": "Dentro"}));
        let row = |id: &str, title: &str, p: Value| {
            let mut props = p;
            props["Nombre"] = json!({"id": "title", "type": "title", "title": rich(title)});
            json!({"id": id, "created_time": "2026-05-01T08:00:00.000Z", "properties": props})
        };
        let file = json!([{"name": "notas.md", "type": "file", "file": {"url": "https://f.aws/notas?X-Amz-Signature=3"}}]);
        put(&format!("db/{DB}.json"), json!({
            "database": {"title": rich("Tareas"), "is_inline": true},
            "sources": [{"source": {"id": DS, "properties": {
                "Avance": {"id": "av", "name": "Avance", "type": "number", "number": {"format": "percent"}},
                "Estado": {"id": "%3Aes", "type": "status", "status": {"options": [{"name": "Por hacer"}, {"name": "Hecho"}]}},
                "Nombre": {"id": "title", "type": "title", "title": {}},
                "Cuándo": {"id": "cu", "type": "date", "date": {}},
                "Quién": {"id": "qu", "type": "people", "people": {}},
                "Adjunto": {"id": "ad", "type": "files", "files": {}},
                "Bloquea": {"id": "bl", "type": "relation", "relation": {"data_source_id": DS}},
                "Doble": {"id": "do", "type": "formula", "formula": {"expression": "{{notion:block_property:av:00000000-0000-0000-0000-000000000000:00000000-0000-0000-0000-000000000000}} * 2"}},
                "Rara": {"id": "ra", "type": "formula", "formula": {"expression": "algoQueNoHay(1)"}},
                "Suma": {"id": "su", "type": "rollup", "rollup": {"function": "sum", "relation_property_id": "bl", "relation_property_name": "Bloquea", "rollup_property_id": "av", "rollup_property_name": "Avance"}},
                "Hecha": {"id": "he", "type": "created_time", "created_time": {}},
                "Sitio": {"id": "si", "type": "place", "place": {}},
                "Clave": {"id": "cl", "type": "unique_id", "unique_id": {"prefix": "T"}},
            }}, "rows": [
                row(R1, "Pintar", json!({
                    "Avance": {"type": "number", "number": 0.07}, "Estado": {"type": "status", "status": {"name": "Hecho"}},
                    "Cuándo": {"type": "date", "date": {"start": "2026-05-06T10:30:00.000+02:00", "end": "2026-05-07"}},
                    "Quién": {"type": "people", "people": [{"id": ANA}]}, "Adjunto": {"type": "files", "files": file},
                    "Bloquea": {"type": "relation", "relation": [{"id": R2}]}, "Doble": {"type": "formula", "formula": {"type": "number", "number": 0.14}},
                    "Rara": {"type": "formula", "formula": {"type": "string", "string": "sale"}}, "Suma": {"type": "rollup", "rollup": {"type": "number", "number": 0.5, "function": "sum"}},
                    "Hecha": {"type": "created_time", "created_time": "2026-05-01T08:00:00.000Z"}, "Sitio": {"type": "place", "place": {"name": "Prado", "lat": 40.4138, "lon": -3.6921}},
                    "Clave": {"type": "unique_id", "unique_id": {"prefix": "T", "number": 3}},
                })),
                row(R2, "Lijar", json!({"Avance": {"type": "number", "number": 0.5}, "Estado": {"type": "status", "status": null}, "Doble": {"type": "formula", "formula": {"type": "number", "number": 1}}, "Suma": {"type": "rollup", "rollup": {"type": "number", "number": 0}}})),
            ]}],
            "views": [
                {"name": "Tablero", "type": "board", "data_source_id": DS, "sorts": [{"property": "Cuándo", "direction": "descending"}],
                 "filter": {"and": [{"property": "%3Aes", "status": {"equals": "Hecho"}}, {"or": [{"property": "Avance", "number": {"greater_than": 0.05}}, {"property": "Doble", "formula": {"number": {"is_empty": true}}}]}]},
                 "configuration": {"group_by": {"type": "status", "property_id": ":es"}, "properties": [{"property_id": "title", "visible": true}, {"property_id": ":es", "visible": true}, {"property_id": "cl", "visible": false}]}},
                {"name": "Reciente", "type": "timeline", "data_source_id": DS, "filter": {"property": "Cuándo", "date": {"past_week": {}}}, "configuration": {"date_property_id": "cu"}},
                {"name": "Gráfico", "type": "chart", "data_source_id": DS, "configuration": {
                    "type": "chart", "chart_type": "donut", "x_axis": {"type": "status", "property_id": "%3Aes", "group_by": "option"}, "y_axis": {"aggregator": "sum", "property_id": "av"},
                    "sort": "y_descending", "color_theme": "red", "height": "large", "legend_position": "side", "donut_labels": "none", "hide_empty_groups": true,
                    "reference_lines": [{"id": "l", "value": 0.5, "label": "Meta", "color": "red", "dash_style": "dash"}]}},
                {"name": "Alta", "type": "form", "data_source_id": DS},
            ],
        }));
    }

    #[test]
    fn a_workspace_becomes_a_notebook() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = Store::create(tmp.path().join("n.folio"), Default::default()).unwrap();
        let copy = tmp.path().join("copy");
        fs::create_dir_all(&copy).unwrap();
        space(&copy);
        let report = import(&mut store, &copy, false, Some(tmp.path()), &Progress::default()).unwrap();
        let tree = store.page_tree().unwrap();
        let shape: Vec<(usize, &str)> = tree.iter().map(|e| (e.depth as usize, e.meta.title.as_str())).collect();
        assert_eq!(shape, [(0, "Casa"), (1, "Hija"), (1, "Tareas"), (2, "Pintar"), (2, "Lijar")]);
        assert_eq!((report.databases, report.attachments), (1, 2));
        let of = |t: &str| tree.iter().find(|e| e.meta.title == t).unwrap().meta.clone();
        let casa = of("Casa");
        assert!(casa.emoji.as_ref().is_some_and(|e| e.starts_with("attachments/")), "{:?}", casa.emoji);
        assert_eq!(casa.extra["cover"]["value"], "https://x.es/a.jpg");
        let blocks = store.load_blocks(&casa.id).unwrap();
        let kinds: Vec<&str> = blocks.iter().map(|b| b.kind.as_str()).collect();
        assert_eq!(kinds, ["paragraph", "image", "paragraph", "database", "paragraph", "toggle", "paragraph"]);
        assert!(blocks[1].extra["url"].as_str().or(Some(&blocks[1].text)).is_some());
        assert_eq!(blocks[2].text, format!("[Hija](folio://open/{})", of("Hija").id));
        assert_eq!(blocks[6].text, "**Ana** · 3 feb 2026, 10:00\n*«esto»*\nBien");
        // A link to a table goes to the page that shows it.
        assert_eq!(store.load_blocks(&of("Hija").id).unwrap()[0].text, format!("Ver [Tareas](folio://open/{}) y [Pintar](folio://open/{})", casa.id, of("Pintar").id));
        let db = Database::parse(&blocks[3].text).unwrap();
        let names: Vec<(&str, PropType)> = db.properties.iter().map(|p| (p.name.as_str(), p.ty)).collect();
        use PropType::*;
        assert_eq!(names[..2], [("Nombre", Text), ("Estado", Select)]);
        for want in [("Clave", Id), ("Avance", Number), ("Cuándo", Date), ("Quién", Person), ("Adjunto", Files), ("Bloquea", Relation), ("Doble", Formula), ("Rara", Text), ("Suma", Rollup), ("Hecha", CreatedTime), ("Sitio", Place)] {
            assert!(names.contains(&want), "{want:?} {names:?}");
        }
        let cell = |r: usize, n: &str| db.rows[r].values[&db.properties.iter().find(|p| p.name == n).unwrap().id].clone();
        assert_eq!(db.row_page(&db.rows[0]), Some(of("Pintar").id));
        assert_eq!((cell(0, "Avance"), cell(0, "Cuándo"), cell(0, "Quién"), cell(0, "Rara")), (json!(7), json!("2026-05-06T10:30/2026-05-07T00:00"), json!(["Ana"]), json!("sale")));
        // What Folio works out is what Notion said, and says it the same way.
        let ctx = Ctx { now_ms: 1_780_000_000_000, offset_ms: 0 };
        let read = |r: usize, n: &str| cell_text(&db, &db.rows[r], db.properties.iter().find(|p| p.name == n).unwrap(), ctx);
        assert_eq!((read(0, "Suma"), read(0, "Clave"), read(0, "Hecha"), read(0, "Sitio")), ("50\u{a0}%".into(), "T-3".into(), "1 may 2026, 08:00".into(), "Prado".into()));
        assert_eq!(read(0, "Doble"), "0.14");
        assert_eq!(cell(0, "Bloquea"), json!([db.rows[1].id]));
        assert!(cell(0, "Adjunto")[0].as_str().unwrap().starts_with("[notas.md](attachments/"), "{}", cell(0, "Adjunto"));
        assert_eq!(db.properties[1].options, ["Por hacer", "Hecho"]);
        assert_eq!(db.views.iter().map(|v| (v.name.as_str(), v.ty)).collect::<Vec<_>>(), [("Tablero", ViewType::Board), ("Reciente", ViewType::Timeline), ("Gráfico", ViewType::Chart), ("Alta", ViewType::Form)]);
        let c = &db.views[2].chart;
        let (est, ava) = (db.properties[1].id.clone(), db.properties.iter().find(|p| p.name == "Avance").unwrap());
        assert_eq!((c.kind, c.agg, c.order, c.theme, c.tall, c.labels, c.legend), (ChartKind::Donut, Agg::Sum, Order::High, Theme::Red, Tall::Large, false, true));
        assert_eq!((c.x.clone(), c.y.clone(), ava.unit.as_deref(), c.marks[0].value), (Some(est), Some(ava.id.clone()), Some("%"), 50.));
        let v = &db.views[0];
        assert_eq!(v.group_by.as_deref(), Some(db.properties[1].id.as_str()));
        assert!(v.sorts[0].desc && v.visible.len() == names.len() - 1);
        let f = v.filter.as_ref().unwrap();
        assert_eq!((f.conditions[0].value.clone(), f.groups[0].logical, f.groups[0].conditions[0].value.clone()), (Some(json!("Hecho")), Logic::Or, Some(json!(5))));
        let week = &db.views[1].filter.as_ref().unwrap().conditions[0];
        assert_eq!((week.op, week.value.clone()), (FilterOp::Within, Some(json!("pastWeek"))));
        // The page of a row says what the table says of it.
        assert!(!of("Pintar").extra.contains_key("properties"));
        let there = store.row_of(&of("Pintar").extra).unwrap().unwrap();
        assert_eq!((there.page.as_str(), there.block.id.as_str(), there.row.as_str()), (casa.id.as_str(), blocks[3].id.as_str(), db.rows[0].id.as_str()));
        assert_eq!(store.load_blocks(&of("Pintar").id).unwrap()[0].text, "Dentro");
        let notes: Vec<String> = report.approximations.lines();
        assert!(notes.len() == 1 && notes[0].contains("resultado") && notes[0].contains("Rara"), "{notes:?}");
        assert!(report.skipped.lines().is_empty(), "{:?}", report.skipped.lines());
    }

    #[test]
    fn groups_cards_and_covers_come_with_their_view() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = Store::create(tmp.path().join("n.folio"), Default::default()).unwrap();
        let copy = tmp.path().join("copy");
        fs::create_dir_all(&copy).unwrap();
        space(&copy);
        let tasks = copy.join(format!("db/{DB}.json"));
        let mut v = json_of(&tasks).unwrap();
        v["sources"][0]["rows"][0]["cover"] = json!({"type": "external", "external": {"url": "https://x.es/a.jpg"}});
        v["views"] = json!([
            {"name": "Mes", "type": "table", "data_source_id": DS, "configuration": {"wrap_cells": true, "group_by": {"type": "date", "property_id": "cu", "group_by": "week", "hide_empty_groups": true}}},
            {"name": "Fotos", "type": "gallery", "data_source_id": DS, "configuration": {"cover": {"type": "page_cover"}, "cover_size": "large", "cover_aspect": "contain"}},
            {"name": "Tablero", "type": "board", "data_source_id": DS, "configuration": {"group_by": {"type": "status", "property_id": ":es"}, "cover": {"type": "property", "property_id": "ad"}, "cover_size": "small"}},
        ]);
        fs::write(&tasks, v.to_string()).unwrap();
        import(&mut store, &copy, false, Some(tmp.path()), &Progress::default()).unwrap();
        let casa = store.page_tree().unwrap().into_iter().find(|p| p.meta.title == "Casa").unwrap().meta.id;
        let block = store.load_blocks(&casa).unwrap().into_iter().find(|b| b.kind == "database").unwrap();
        assert_eq!(block.extra[folio_core::database::TITLE], "Tareas");
        let db = Database::parse(&block.text).unwrap();
        let id = |n: &str| db.properties.iter().find(|p| p.name == n).map(|p| p.id.clone());
        let (a, b, c) = (&db.views[0], &db.views[1], &db.views[2]);
        assert_eq!((a.rows_by.clone(), a.rows_step, a.hide_empty, a.wrap), (id("Cuándo"), Step::Week, true, true));
        assert_eq!((b.gallery_image.clone(), b.card(), b.whole_picture), (id("Portada"), folio_core::database::Card::Large, true));
        assert_eq!((c.gallery_image.clone(), c.card(), c.whole_picture), (id("Adjunto"), folio_core::database::Card::Small, false));
        let cover = id("Portada").unwrap();
        assert_eq!(db.rows[0].values[&cover], json!(["https://x.es/a.jpg"]));
        assert!(db.views.iter().all(|v| !v.visible.is_empty() && !v.visible.contains(&cover)), "it is of the cards, not one more column");
    }

    #[test]
    fn a_dashboard_comes_with_what_it_shows() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = Store::create(tmp.path().join("n.folio"), Default::default()).unwrap();
        let copy = tmp.path().join("copy");
        fs::create_dir_all(&copy).unwrap();
        space(&copy);
        let tasks = copy.join(format!("db/{DB}.json"));
        let mut v = json_of(&tasks).unwrap();
        let view = |n: &str, ty: &str| json!({"id": n, "name": n, "type": ty, "data_source_id": DS, "dashboard_view_id": "panel"});
        v["views"] = json!([
            {"id": "panel", "name": "Resumen", "type": "dashboard", "data_source_id": null, "configuration": {"type": "dashboard", "rows": [
                {"id": "r1", "widgets": [{"id": "w1", "view_id": "uno", "width": 4}, {"id": "w2", "view_id": "mapa", "width": 4}, {"id": "w3", "view_id": "dos", "width": 4}], "height": 300},
                {"id": "r2", "widgets": [{"id": "w4", "view_id": "tres", "width": 12}]},
            ]}},
            {"id": "todo", "name": "Todo", "type": "table", "data_source_id": DS},
            view("uno", "chart"), view("dos", "chart"), view("tres", "table"), view("mapa", "map"),
        ]);
        fs::write(&tasks, v.to_string()).unwrap();
        import(&mut store, &copy, false, Some(tmp.path()), &Progress::default()).unwrap();
        let casa = store.page_tree().unwrap().into_iter().find(|p| p.meta.title == "Casa").unwrap().meta.id;
        let block = store.load_blocks(&casa).unwrap().into_iter().find(|b| b.kind == "database").unwrap();
        let db = Database::parse(&block.text).unwrap();
        assert_eq!(db.tabs().iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["Resumen", "Todo"]);
        let rows = db.panel_rows(&db.active_view().id, false);
        let rows: Vec<Vec<_>> = rows.iter().map(|r| r.iter().map(|(w, v)| (*w, v.name.as_str())).collect()).collect();
        assert_eq!(rows, [vec![(4, "uno"), (4, "mapa"), (4, "dos")], vec![(12, "tres")]]);
    }

    /// Two rows of a table of projects whose pages show the tasks of the other table.
    #[test]
    fn a_linked_database_is_the_same_table_with_its_own_views() {
        const PS: &str = "ddddddddddddddddddddddddddddddd3";
        const PDB: &str = "ddddddddddddddddddddddddddddddd4";
        const P1: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb3";
        const LINK: &str = "ddddddddddddddddddddddddddddddd5";
        const CHART: &str = "ddddddddddddddddddddddddddddddd6";
        const FORM: &str = "ddddddddddddddddddddddddddddddd7";
        let tmp = tempfile::tempdir().unwrap();
        let mut store = Store::create(tmp.path().join("n.folio"), Default::default()).unwrap();
        let copy = tmp.path().join("copy");
        fs::create_dir_all(&copy).unwrap();
        space(&copy);
        let read = |p: &str| json_of(&copy.join(p)).unwrap();
        let put = |p: &str, v: Value| fs::write(copy.join(p), v.to_string()).unwrap();
        let tasks = format!("db/{DB}.json");
        let mut v = read(&tasks);
        v["sources"][0]["source"]["properties"]["Proyecto"] = json!({"id": "pr", "type": "relation", "relation": {"data_source_id": PS}});
        v["sources"][0]["source"]["properties"]["Estado"]["status"] = json!({
            "options": [{"id": "1", "name": "Por hacer"}, {"id": "2", "name": "Hecho"}, {"id": "3", "name": "Descartado"}],
            "groups": [{"id": "g1", "name": "To-do", "option_ids": ["1"]}, {"id": "g3", "name": "Complete", "option_ids": ["2", "3"]}],
        });
        v["sources"][0]["rows"][0]["properties"]["Proyecto"] = json!({"type": "relation", "relation": [{"id": P1}]});
        put(&tasks, v);
        let name = json!({"id": "title", "type": "title", "title": rich("Obra")});
        let row = json!({"id": P1, "parent": {"type": "data_source_id", "data_source_id": PS}, "properties": {"Nombre": name}});
        put(&format!("db/{PDB}.json"), json!({"database": {"title": rich("Proyectos")}, "sources": [{"source": {"id": PS, "properties": {"Nombre": {"id": "title", "type": "title", "title": {}}}}, "rows": [row]}], "views": []}));
        put(&format!("pages/{P1}.json"), json!({"markdown": format!("<database url=\"https://www.notion.so/{LINK}\">Tareas</database>\n\n<database url=\"https://www.notion.so/{CHART}\">Tareas</database>\n\n<database url=\"https://www.notion.so/{FORM}\">Tareas</database>")}));
        put(&format!("db/{LINK}.json"), json!({"database": {"title": []}, "sources": [], "views": [
            {"name": "Pendientes", "type": "board", "data_source_id": DS, "filter": null, "configuration": {"group_by": {"type": "status", "property_id": ":es"}},
             "quick_filters": {"Estado": {"status": {"group_does_not_equal": "g3"}}, "Avance": {}}},
            {"name": "Todas", "type": "table", "data_source_id": DS, "filter": null, "quick_filters": null},
        ]}));
        put(&format!("db/{CHART}.json"), json!({"database": {"title": []}, "sources": [], "views": [{"name": "Reparto", "type": "chart", "data_source_id": DS}]}));
        put(&format!("db/{FORM}.json"), json!({"database": {"title": []}, "sources": [], "views": [{"name": "Alta", "type": "form", "data_source_id": DS}]}));
        let mut a = read(&format!("pages/{A}.json"));
        a["markdown"] = json!(format!("{}\n\n<database url=\"https://www.notion.so/{PDB}\">Proyectos</database>", a["markdown"].as_str().unwrap()));
        put(&format!("pages/{A}.json"), a);

        let report = import(&mut store, &copy, false, Some(tmp.path()), &Progress::default()).unwrap();
        assert_eq!(report.databases, 2);
        let tree = store.page_tree().unwrap();
        let of = |t: &str| tree.iter().find(|e| e.meta.title == t).unwrap().meta.id.clone();
        let tables = |p: &str| store.load_blocks(&of(p)).unwrap().into_iter().filter(|b| b.kind == "database").collect::<Vec<_>>();
        let (home, there) = (tables("Casa"), tables("Obra"));
        assert_eq!((home.len(), there.len()), (2, 3));
        // The same text in both, together from now on; each shows its own views.
        assert_eq!(home[0].text, there[0].text);
        assert!(home[0].extra[folio_store::SYNC_GROUP].is_string() && home[0].extra[folio_store::SYNC_GROUP] == there[0].extra[folio_store::SYNC_GROUP]);
        assert!(!home[0].extra.contains_key(folio_core::database::PLACE) && home[1].extra[folio_store::SYNC_GROUP] != home[0].extra[folio_store::SYNC_GROUP]);
        let views = |b: &folio_core::Block| Database::parse_in(&b.text, folio_core::database::place_in(&b.extra)).unwrap().views;
        assert_eq!(views(&home[0]).iter().map(|v| v.name.clone()).collect::<Vec<_>>(), ["Tablero", "Reciente", "Gráfico", "Alta"]);
        let own = views(&there[0]);
        assert_eq!(own.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["Pendientes", "Todas"]);
        // A whole group of states is each of them.
        let f = own[0].filter.as_ref().unwrap();
        assert_eq!(f.conditions.iter().map(|c| (c.op, c.value.clone().unwrap())).collect::<Vec<_>>(), [(FilterOp::NotEquals, json!("Hecho")), (FilterOp::NotEquals, json!("Descartado"))]);
        // Notion does not say it, but it was only what is of this project.
        let db = Database::parse(&there[0].text).unwrap();
        let col = db.properties.iter().find(|p| p.name == "Proyecto").unwrap();
        let there_row = db.rows[0].values[&col.id][0].clone();
        let c = &own[1].filter.as_ref().unwrap().conditions[0];
        assert_eq!((c.op, c.value.clone(), c.property_id.as_str()), (FilterOp::Contains, Some(there_row.clone()), col.id.as_str()));
        // One with only a chart is the chart, and one with only a form, the form.
        assert_eq!(views(&there[1]).iter().map(|v| (v.name.clone(), v.ty)).collect::<Vec<_>>(), [("Reparto".into(), ViewType::Chart)]);
        assert_eq!(views(&there[2])[0].ty, ViewType::Form);
        assert!(report.skipped.lines().is_empty(), "{:?}", report.skipped.lines());
    }

    #[test]
    fn pictures_stay_in_their_columns() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = Store::create(tmp.path().join("n.folio"), Default::default()).unwrap();
        let copy = tmp.path().join("copy");
        fs::create_dir_all(&copy).unwrap();
        space(&copy);
        fs::write(copy.join("files.json"), json!({"https://f.aws/foto": "files/1/foto (1).png", "https://x.es/viva.png?w=1": "files/1/foto (1).png", "https://x.es/ida.png?w=1": ""}).to_string()).unwrap();
        let md = "<columns>\n\t<column>\n\t\t![](https://f.aws/foto?X-Amz-Signature=1)\n\t</column>\n\t<column>\n\t\tAl lado\n\t</column>\n</columns>\n![](https://x.es/viva.png?w=1)\n![](https://x.es/ida.png?w=1)";
        fs::write(copy.join(format!("pages/{A}.json")), json!({"page": page("Casa", json!({})), "markdown": md}).to_string()).unwrap();
        let report = import(&mut store, &copy, false, Some(tmp.path()), &Progress::default()).unwrap();
        let casa = store.page_tree().unwrap()[0].meta.id.clone();
        let blocks = store.load_blocks(&casa).unwrap();
        assert_eq!(blocks.iter().map(|b| b.kind.as_str()).collect::<Vec<_>>(), ["column_list", "image", "image"]);
        let c = crate::composite::Columns::parse(&blocks[0].text, &mut String::new).unwrap();
        let file = c.columns[0].blocks[0].text.clone();
        assert!(c.columns[0].blocks[0].kind == "image" && file.starts_with("attachments/"), "{file}");
        // One of another website came too; the other is not there any more, and it is said.
        assert_eq!((blocks[1].text.as_str(), blocks[2].text.as_str()), (file.as_str(), "https://x.es/ida.png?w=1"));
        assert!(report.approximations.lines().iter().any(|n| n.contains("ya no están")));
        assert!(!store.page_attachment_refs(&casa).unwrap().is_empty());
    }

    #[test]
    fn a_chosen_page_can_be_a_section() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = Store::create(tmp.path().join("n.folio"), Default::default()).unwrap();
        let copy = tmp.path().join("copy");
        fs::create_dir_all(&copy).unwrap();
        space(&copy);
        for _ in 0..2 {
            // (the second time, over what the first left written)
            convert(&copy, true, &Progress::default()).unwrap();
        }
        import(&mut store, &copy, true, Some(tmp.path()), &Progress::default()).unwrap();
        let shape: Vec<(usize, String)> = store.page_tree().unwrap().iter().map(|e| (e.depth as usize, e.meta.title.clone())).collect();
        assert_eq!(shape.iter().map(|s| (s.0, s.1.as_str())).collect::<Vec<_>>(), [(0, "Casa"), (1, "Casa"), (1, "Hija"), (1, "Tareas"), (2, "Pintar"), (2, "Lijar")]);
        assert_eq!(store.sections().unwrap().len(), 1);
        let casa = store.page_tree().unwrap()[1].meta.id.clone();
        assert_eq!(store.load_blocks(&casa).unwrap()[1].kind, "image");
    }
}
