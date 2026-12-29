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

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use folio_core::database::panel::{GRID, Tile};
use folio_core::database::value::{num_value, pretty_date};
use folio_core::database::chart::{Agg, Chart, ChartKind, Mark, Order, Split, Step, Tall, Theme};
use folio_core::database::{Condition, Database, FilterOp, Group, Logic, PropType, Property, Row, SortSpec, View, ViewType};
use folio_core::{Highlight, Marks, Span};
use folio_i18n::tr;
use folio_store::Store;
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
    /// By data source that others show too: the group of its blocks and those linked databases.
    shown: HashMap<String, (String, Vec<String>)>,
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

/// The sign of one of Notion's currencies.
fn currency(format: &str) -> Option<&'static str> {
    Some(match format {
        "percent" => "%",
        "dollar" => "$",
        "euro" => "€",
        "pound" => "£",
        "yen" => "¥",
        "ruble" => "₽",
        "rupee" => "₹",
        "won" => "₩",
        "yuan" => "CN¥",
        "real" => "R$",
        "lira" => "₺",
        "rupiah" => "Rp",
        "franc" => "CHF",
        "krona" | "norwegian_krone" | "danish_krone" => "kr",
        "zloty" => "zł",
        "baht" => "฿",
        "forint" => "Ft",
        "koruna" => "Kč",
        "shekel" => "₪",
        "philippine_peso" => "₱",
        "dirham" => "AED",
        "riyal" => "SAR",
        "ringgit" => "RM",
        "leu" => "lei",
        "rand" => "R",
        "canadian_dollar" => "CA$",
        "australian_dollar" => "A$",
        "singapore_dollar" => "S$",
        "hong_kong_dollar" => "HK$",
        "new_zealand_dollar" => "NZ$",
        "new_taiwan_dollar" => "NT$",
        "mexican_peso" => "MX$",
        "chilean_peso" => "CLP$",
        "colombian_peso" => "COP$",
        "argentine_peso" => "ARS$",
        "uruguayan_peso" => "UYU$",
        "peruvian_sol" => "S/",
        _ => return None,
    })
}

/// A column: in the table and as a property of the page of each row.
struct Col {
    id: String,
    /// Notion's: its id and its name.
    theirs: (String, String),
    name: String,
    ty: PropType,
    /// The type of a page's property.
    page: &'static str,
    options: Vec<String>,
    /// By row: in the table and in its page.
    cells: Vec<(Value, Value)>,
    /// The end of a range, not a column of Notion.
    end: bool,
    /// Notion's type.
    was: String,
    /// Of a state: its groups, with their id, their name and the options in each.
    groups: Vec<(String, String, Vec<String>)>,
    /// What its numbers are of.
    unit: Option<&'static str>,
}

impl Col {
    /// As a property of a page, where a number has no unit of its own.
    fn paged(&self) -> String {
        match self.unit {
            Some(u) => format!("{} ({u})", self.name),
            None => self.name.clone(),
        }
    }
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

impl Copy {
    fn read(dir: &Path) -> Result<Copy> {
        let map = |n: &str| -> HashMap<String, String> { json_of(&dir.join(n)).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default() };
        let mut c = Copy { dir: dir.to_path_buf(), items: HashMap::new(), sources: HashMap::new(), people: map("people.json"), files: map("files.json"), placed: HashMap::new(), shown: HashMap::new(), notes: Tally::default() };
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
        let mut linked: Vec<String> = c.items.keys().filter(|k| c.linked(k)).cloned().collect();
        linked.sort();
        for id in linked {
            for ds in c.linked_to(&id) {
                c.shown.entry(ds).or_insert_with(|| (folio_store::new_sync_group(), Vec::new())).1.push(id.clone());
            }
        }
        Ok(c)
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
        for (n, (name, p)) in props.iter().enumerate() {
            let ty = p["type"].as_str().unwrap_or("");
            let conf = &p[ty];
            let theirs = (crate::names::decode_percent(p["id"].as_str().unwrap_or("")), name.clone());
            let mut col = Col { id: if n == 0 { "p_title".into() } else { format!("p_c{n}") }, theirs, name: name.clone(), ty: PropType::Text, page: "text", options: Vec::new(), cells: Vec::new(), end: false, was: ty.to_string(), groups: Vec::new(), unit: None };
            let options = || -> Vec<String> { conf["options"].as_array().into_iter().flatten().filter_map(|o| o["name"].as_str().map(str::to_string)).collect() };
            let vals: Vec<Value> = rows.iter().map(|r| r["properties"][name.as_str()].clone()).collect();
            let same = |v: String| (Value::String(v.clone()), if v.is_empty() { Value::Null } else { Value::String(crate::inline::plain(&v)) });
            let mut ends: Vec<(Value, Value)> = Vec::new();
            let mut date = |d: &Value, timed: &mut bool| -> (Value, Value) {
                let of = |k: &str| d[k].as_str().map(moment).unwrap_or_default();
                let day = |s: &str| s.get(..10).and_then(crate::notion_props::ms_of).map(Value::from).unwrap_or(Value::Null);
                let (a, b) = (of("start"), of("end"));
                *timed |= a.len() > 10;
                ends.push((Value::String(b.clone()), day(&b)));
                (Value::String(a.clone()), day(&a))
            };
            let mut timed = false;
            match ty {
                "title" => col.cells = rows.iter().zip(&vals).map(|(r, v)| (Value::String(link(&words(&v["title"]), &plain_id(r["id"].as_str().unwrap_or("")))), Value::Null)).collect(),
                "number" => {
                    let format = conf["format"].as_str().unwrap_or("number");
                    let times = if format == "percent" { 100. } else { 1. };
                    if let Some(s) = currency(format) {
                        col.unit = Some(s);
                    }
                    (col.ty, col.page) = (PropType::Number, "number");
                    col.cells = vals.iter().map(|v| v["number"].as_f64().map(|f| num_value((f * times * 1e9).round() / 1e9)).unwrap_or(Value::Null)).map(|v| (v.clone(), v)).collect();
                }
                "select" | "status" => {
                    (col.ty, col.page, col.options) = (PropType::Select, if ty == "status" { "status" } else { "select" }, options());
                    for g in conf["groups"].as_array().into_iter().flatten() {
                        let ids = g["option_ids"].as_array().cloned().unwrap_or_default();
                        let names = conf["options"].as_array().into_iter().flatten().filter(|o| ids.contains(&o["id"])).filter_map(|o| o["name"].as_str().map(str::to_string)).collect();
                        col.groups.push((g["id"].as_str().unwrap_or("").into(), g["name"].as_str().unwrap_or("").into(), names));
                    }
                    col.cells = vals.iter().map(|v| same(v[ty]["name"].as_str().unwrap_or("").to_string())).collect();
                }
                "multi_select" => {
                    (col.ty, col.page, col.options) = (PropType::MultiSelect, "multi_select", options());
                    col.cells = vals.iter().map(|v| Value::Array(v[ty].as_array().into_iter().flatten().filter_map(|o| o["name"].as_str().map(|s| json!(s))).collect())).map(|v| (v.clone(), v)).collect();
                }
                "date" => {
                    (col.ty, col.page) = (PropType::Date, "date");
                    col.cells = vals.iter().map(|v| date(&v["date"], &mut timed)).collect();
                }
                "created_time" | "last_edited_time" => {
                    (col.ty, col.page) = (PropType::Date, "date");
                    col.cells = vals.iter().map(|v| date(&json!({"start": v[ty]}), &mut timed)).collect();
                }
                "checkbox" => {
                    (col.ty, col.page) = (PropType::Checkbox, "checkbox");
                    col.cells = vals.iter().map(|v| Value::Bool(v["checkbox"].as_bool().unwrap_or(false))).map(|v| (v.clone(), v)).collect();
                }
                "url" | "email" | "phone_number" => {
                    col.ty = match ty {
                        "url" => PropType::Url,
                        "email" => PropType::Email,
                        _ => PropType::Phone,
                    };
                    col.page = if ty == "url" { "url" } else { "text" };
                    col.cells = vals.iter().map(|v| v[ty].as_str().unwrap_or("").to_string()).map(|v| (json!(v), if v.is_empty() { Value::Null } else { json!(v) })).collect();
                }
                "files" => {
                    col.ty = PropType::Files;
                    for (r, v) in rows.iter().zip(&vals) {
                        let items: Vec<(String, String)> = v["files"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|f| {
                                let name = f["name"].as_str().unwrap_or("").to_string();
                                let url = f[f["type"].as_str().unwrap_or("file")]["url"].as_str().unwrap_or("");
                                let entry = match self.path(url, up) {
                                    Some(p) => crate::cell_files::attachment_entry(&name, &p),
                                    None if f["type"] == "external" => url.to_string(),
                                    None => {
                                        self.notes.add(&tr!("store-import-note-notion-no-file"), Some(&name));
                                        crate::cell_files::attachment_entry(&name, &format!("https://www.notion.so/{}", plain_id(r["id"].as_str().unwrap_or(""))))
                                    }
                                };
                                (name, entry)
                            })
                            .collect();
                        let names = items.iter().map(|i| i.0.as_str()).collect::<Vec<_>>().join(", ");
                        col.cells.push((Value::Array(items.iter().map(|i| json!(i.1)).collect()), if names.is_empty() { Value::Null } else { json!(names) }));
                    }
                }
                "people" | "created_by" | "last_edited_by" => {
                    self.notes.add(&tr!("store-import-note-notion-people"), Some(name));
                    let who = |v: &Value| match &v[ty] {
                        Value::Array(a) => a.iter().map(|u| self.person(u)).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
                        u => self.person(u),
                    };
                    col.cells = vals.iter().map(|v| same(line(&who(v)))).collect();
                }
                "relation" => {
                    let itself = conf["data_source_id"].as_str().map(plain_id).as_deref() == Some(&mine);
                    if itself {
                        col.ty = PropType::Relation;
                    }
                    for v in &vals {
                        let ids: Vec<String> = v["relation"].as_array().into_iter().flatten().filter_map(|r| r["id"].as_str().map(plain_id)).collect();
                        let known: Vec<(String, String)> = ids.iter().filter_map(|i| self.target(i)).collect();
                        for _ in known.len()..ids.len() {
                            self.notes.add(&tr!("store-import-note-notion-unshared"), Some(name));
                        }
                        let links = known.iter().map(|(t, i)| link(t, i)).collect::<Vec<_>>().join(", ");
                        let names = known.iter().map(|k| k.0.as_str()).collect::<Vec<_>>().join(", ");
                        let cell = if itself { Value::Array(ids.iter().map(|i| json!(format!("r_{i}"))).collect()) } else { Value::String(links) };
                        col.cells.push((cell, if names.is_empty() { Value::Null } else { json!(names) }));
                    }
                    self.notes.add(&tr!("store-import-note-notion-relations"), Some(name));
                }
                "formula" | "rollup" => {
                    self.notes.add(&tr!("store-import-note-notion-results"), Some(name));
                    let kind = vals.iter().map(inner).find(|(t, v)| !v.is_null() && !t.is_empty() && *t != "unsupported" && *t != "incomplete").map(|x| x.0.to_string()).unwrap_or_default();
                    match kind.as_str() {
                        "number" => {
                            (col.ty, col.page) = (PropType::Number, "number");
                            // (a third is not worth sixteen figures)
                            col.cells = vals.iter().map(|v| inner(v).1.as_f64().map(|n| num_value((n * 1e4).round() / 1e4)).unwrap_or(Value::Null)).map(|v| (v.clone(), v)).collect();
                        }
                        "boolean" => {
                            (col.ty, col.page) = (PropType::Checkbox, "checkbox");
                            col.cells = vals.iter().map(|v| Value::Bool(inner(v).1.as_bool().unwrap_or(false))).map(|v| (v.clone(), v)).collect();
                        }
                        "date" => {
                            (col.ty, col.page) = (PropType::Date, "date");
                            col.cells = vals.iter().map(|v| date(inner(v).1, &mut timed)).collect();
                        }
                        _ => col.cells = vals.iter().map(|v| same(self.shown(v))).collect(),
                    }
                }
                // What a page does with it, not a datum.
                "button" => continue,
                _ => col.cells = vals.iter().map(|v| same(self.shown(v))).collect(),
            }
            if timed {
                self.notes.add(&tr!("store-import-note-notion-date-time"), Some(name));
            }
            for (v, _) in col.cells.iter().filter(|_| col.ty == PropType::Select) {
                if let Some(s) = v.as_str().filter(|s| !s.is_empty() && !col.options.iter().any(|o| o == s)) {
                    col.options.push(s.to_string());
                }
            }
            let end = ends.iter().any(|e| e.0 != "").then(|| {
                self.notes.add(&tr!("store-import-note-notion-date-range"), Some(name));
                Col { id: format!("{}e", col.id), name: tr!("store-import-notion-date-end", name = name), cells: ends, end: true, options: Vec::new(), theirs: col.theirs.clone(), was: String::new(), groups: Vec::new(), ..col }
            });
            match end {
                Some(e) => {
                    let first = Col { id: e.id.trim_end_matches('e').to_string(), name: name.clone(), ty: PropType::Date, page: "date", options: Vec::new(), cells: vals.iter().map(|v| { let d = if v["type"] == "date" { &v["date"] } else { inner(v).1 }; let a = d["start"].as_str().map(moment).unwrap_or_default(); (json!(a), a.get(..10).and_then(crate::notion_props::ms_of).map(Value::from).unwrap_or(Value::Null)) }).collect(), end: false, theirs: e.theirs.clone(), was: ty.to_string(), groups: Vec::new(), unit: None };
                    out.push(first);
                    out.push(e);
                }
                None => out.push(col),
            }
        }
        // Two columns with the same name (the end of a range, a unit) would be one.
        let mut seen: HashSet<String> = HashSet::new();
        for c in &mut out {
            let base = c.name.clone();
            let mut n = 2;
            while !seen.insert(c.name.to_lowercase()) {
                c.name = format!("{base} {n}");
                n += 1;
            }
        }
        out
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
            "place" => line(&["name", "address"].iter().filter_map(|k| i[*k].as_str()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")),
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
                // Nothing that can be shown (a form, a map): the table is one click away.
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
        let mut t = Database::empty();
        t.properties = cols
            .iter()
            .map(|c| {
                let mut p = Property::new(&c.id, &c.name, c.ty);
                p.options = c.options.clone();
                p.unit = c.unit.map(str::to_string);
                p.relation_target = (c.ty == PropType::Relation).then(|| "local-db".to_string());
                p
            })
            .collect();
        t.rows = rows
            .iter()
            .enumerate()
            .map(|(n, r)| {
                let mut row = Row::new(&format!("r_{}", plain_id(r["id"].as_str().unwrap_or(""))));
                row.values.extend(cols.iter().map(|c| (c.id.clone(), c.cells.get(n).map(|x| x.0.clone()).unwrap_or(Value::Null))));
                row
            })
            .collect();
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
                    self.notes.add(&tr!("store-import-note-notion-of-row"), Some(&v.name));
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
        let cells: Vec<(Value, Value)> = rows
            .iter()
            .map(|r| match of(r) {
                Some(p) if p.starts_with("https://") => (json!([p]), Value::Null),
                Some(p) => (json!([crate::cell_files::attachment_entry(p.rsplit('/').next().unwrap_or(&p), &p)]), Value::Null),
                None => (json!([]), Value::Null),
            })
            .collect();
        if cells.iter().all(|c| c.0 == json!([])) {
            return None;
        }
        let name = if kind == "page_cover" { tr!("store-import-notion-cover") } else { tr!("store-import-notion-picture") };
        Some(Col { id: format!("p_c{n}p"), theirs: (kind.into(), String::new()), name, ty: PropType::Files, page: "text", options: Vec::new(), cells, end: false, was: kind.into(), groups: Vec::new(), unit: None })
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
        let col = cols.iter().find(|c| c.theirs.1 == *name).filter(|c| c.cells.iter().any(|x| x.0.as_array().is_some_and(|a| !a.is_empty()) || x.0.as_str().is_some_and(|t| !t.is_empty())))?;
        let title = &self.items[&page].title;
        // (the link itself: the title is also in that of others, as «Obra» in «Obra 2»)
        let what = if col.ty == PropType::Relation { title.clone() } else { link(title, &page) };
        (!title.is_empty()).then(|| Condition::new(&col.id, FilterOp::Contains, Some(json!(what))))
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
            cols.iter().find(|c| !c.end && c.theirs.0 == k).or_else(|| cols.iter().find(|c| !c.end && c.theirs.1 == k))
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
        let end_of = |c: &Col| cols.iter().find(|e| e.end && e.theirs == c.theirs).map(|e| e.id.clone());
        let day = of(&conf["date_property_id"]).filter(|c| c.ty == PropType::Date).or_else(|| cols.iter().find(|c| c.ty == PropType::Date));
        match ty {
            ViewType::Calendar => out.calendar_date = Some(day?.id.clone()),
            ViewType::Timeline => {
                out.timeline_start = Some(day?.id.clone());
                out.timeline_end = of(&conf["end_date_property_id"]).filter(|c| c.ty == PropType::Date).map(|c| c.id.clone()).or_else(|| end_of(day?));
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
        let col = of(&f["property"])?;
        let (_, mut rule) = f.as_object()?.iter().find(|(k, v)| *k != "property" && v.is_object())?;
        // (a formula says the type of its result first)
        if let Some((k, v)) = rule.as_object()?.iter().next().filter(|(_, v)| v.is_object())
            && matches!(k.as_str(), "string" | "number" | "checkbox" | "date")
        {
            rule = v;
        }
        let (op, v) = rule.as_object().filter(|o| o.len() == 1)?.iter().next()?;
        let one = |op: FilterOp, v: Option<Value>| Some(Rule::One(Condition::new(&col.id, op, v)));
        let value = || -> Option<Value> {
            let name = |s: &str| -> Option<String> {
                match col.was.as_str() {
                    "people" | "created_by" | "last_edited_by" => self.people.get(&plain_id(s)).cloned(),
                    // (one of its own rows is looked for by what is read; that of another table, by its link)
                    "relation" if col.ty == PropType::Relation && op.ends_with("contain") | op.ends_with("contains") => self.target(&plain_id(s)).map(|t| t.0),
                    "relation" if col.ty == PropType::Relation => Some(format!("r_{}", plain_id(s))),
                    "relation" => self.target(&plain_id(s)).map(|(t, i)| link(&t, &i)),
                    // («today» and the like move with the day)
                    _ if col.ty == PropType::Date => Some(moment(s)).filter(|s| s.starts_with(|c: char| c.is_ascii_digit())),
                    _ => Some(s.to_string()),
                }
            };
            match v {
                Value::String(s) => Some(Value::String(name(s)?)),
                Value::Array(a) => a.iter().map(|x| Some(Value::String(name(x.as_str()?)?))).collect::<Option<Vec<_>>>().map(Value::Array),
                Value::Number(n) if col.unit == Some("%") => Some(num_value(n.as_f64()? * 100.)),
                Value::Number(_) | Value::Bool(_) => Some(v.clone()),
                _ => None,
            }
        };
        match op.as_str() {
            "is_empty" => one(FilterOp::IsEmpty, None),
            "is_not_empty" => one(FilterOp::IsNotEmpty, None),
            "equals" | "contains" if v.is_array() => one(FilterOp::InList, Some(value()?)).filter(|_| FilterOp::InList.fits(col.ty)),
            // (a group of the states: all of them)
            "group_equals" | "group_does_not_equal" => {
                let v = v.as_str()?;
                let of = col.groups.iter().find(|g| g.0 == v || g.1.to_lowercase() == v.to_lowercase())?;
                let is = op == "group_equals";
                let mut g = Group::new(if is { Logic::Or } else { Logic::And });
                g.conditions.extend(of.2.iter().map(|o| Condition::new(&col.id, if is { FilterOp::Equals } else { FilterOp::NotEquals }, Some(json!(o)))));
                Some(Rule::Group(g)).filter(|_| !of.2.is_empty())
            }
            _ if v.is_array() => None,
            "equals" => one(FilterOp::Equals, Some(value()?)),
            "does_not_equal" => one(FilterOp::NotEquals, Some(value()?)),
            "contains" => one(FilterOp::Contains, Some(value()?)),
            "does_not_contain" => one(FilterOp::NotContains, Some(value()?)),
            "greater_than" | "after" => one(FilterOp::GreaterThan, Some(value()?)),
            "less_than" | "before" => one(FilterOp::LessThan, Some(value()?)),
            _ => None,
        }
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
    let days = x.is_some_and(|c| c.ty == PropType::Date);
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
    let times = if measured.is_some_and(|m| m.unit == Some("%")) { 100. } else { 1. };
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
        _ => return None,
    })
}

enum Rule {
    One(Condition),
    Group(Group),
}

struct Writer<'a> {
    copy: Copy,
    root: PathBuf,
    sections: bool,
    /// The properties of the rows, by id.
    props: HashMap<String, Value>,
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
        if let Some(p) = self.props.remove(id) {
            folio.insert("properties".into(), p);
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

    /// What the page of each row of a database says of it.
    fn properties(&mut self, db: &Value) {
        let kept = std::mem::take(&mut self.copy.notes);
        for s in db["sources"].as_array().into_iter().flatten() {
            let views: Vec<&Value> = db["views"].as_array().into_iter().flatten().filter(|v| v["data_source_id"] == s["source"]["id"]).collect();
            let rows = s["rows"].as_array().cloned().unwrap_or_default();
            let cols = self.copy.columns(&s["source"], &rows, &views, "");
            let own = plain_id(s["source"]["id"].as_str().unwrap_or(""));
            for (n, r) in rows.iter().enumerate() {
                let props: Vec<Value> = cols
                    .iter()
                    .filter(|c| c.was != "title")
                    .map(|c| {
                        let mut o = json!({"id": format!("n{}{}", &own[..own.len().min(6)], c.id), "name": c.paged(), "type": c.page});
                        if let Some((_, v)) = c.cells.get(n).filter(|x| !x.1.is_null()) {
                            o["value"] = v.clone();
                        }
                        if !c.options.is_empty() {
                            o["options"] = json!(c.options);
                        }
                        o
                    })
                    .collect();
                if !props.is_empty() {
                    self.props.insert(plain_id(r["id"].as_str().unwrap_or("")), Value::Array(props));
                }
            }
        }
        // (said once, by the table)
        self.copy.notes = kept;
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
    let mut w = Writer { copy, root, sections, props: HashMap::new(), progress };
    for (n, id) in top.iter().enumerate() {
        w.write(id, &[], n + 1)?;
    }
    Ok((w.copy.notes, databases))
}

#[cfg(test)]
mod tests {
    use super::*;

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
            json!({"id": id, "properties": props})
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
                "Doble": {"id": "do", "type": "formula", "formula": {}},
                "Clave": {"id": "cl", "type": "unique_id", "unique_id": {"prefix": "T"}},
            }}, "rows": [
                row(R1, "Pintar", json!({
                    "Avance": {"type": "number", "number": 0.07}, "Estado": {"type": "status", "status": {"name": "Hecho"}},
                    "Cuándo": {"type": "date", "date": {"start": "2026-05-06T10:30:00.000+02:00", "end": "2026-05-07"}},
                    "Quién": {"type": "people", "people": [{"id": ANA}]}, "Adjunto": {"type": "files", "files": file},
                    "Bloquea": {"type": "relation", "relation": [{"id": R2}]}, "Doble": {"type": "formula", "formula": {"type": "number", "number": 4}},
                    "Clave": {"type": "unique_id", "unique_id": {"prefix": "T", "number": 3}},
                })),
                row(R2, "Lijar", json!({"Estado": {"type": "status", "status": null}, "Doble": {"type": "formula", "formula": {"type": "number", "number": null}}})),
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
        for want in [("Clave", Text), ("Avance", Number), ("Cuándo", Date), ("Cuándo (fin)", Date), ("Quién", Text), ("Adjunto", Files), ("Bloquea", Relation), ("Doble", Number)] {
            assert!(names.contains(&want), "{want:?} {names:?}");
        }
        let cell = |r: usize, n: &str| db.rows[r].values[&db.properties.iter().find(|p| p.name == n).unwrap().id].clone();
        assert_eq!(db.row_page(&db.rows[0]), Some(of("Pintar").id));
        assert_eq!((cell(0, "Avance"), cell(0, "Cuándo"), cell(0, "Cuándo (fin)"), cell(0, "Clave"), cell(0, "Quién")), (json!(7), json!("2026-05-06T10:30"), json!("2026-05-07"), json!("T-3"), json!("Ana")));
        assert_eq!(cell(0, "Bloquea"), json!([db.rows[1].id]));
        assert!(cell(0, "Adjunto")[0].as_str().unwrap().starts_with("[notas.md](attachments/"), "{}", cell(0, "Adjunto"));
        assert_eq!(db.properties[1].options, ["Por hacer", "Hecho"]);
        assert_eq!(db.views.iter().map(|v| (v.name.as_str(), v.ty)).collect::<Vec<_>>(), [("Tablero", ViewType::Board), ("Reciente", ViewType::Timeline), ("Gráfico", ViewType::Chart)]);
        let c = &db.views[2].chart;
        let (est, ava) = (db.properties[1].id.clone(), db.properties.iter().find(|p| p.name == "Avance").unwrap());
        assert_eq!((c.kind, c.agg, c.order, c.theme, c.tall, c.labels, c.legend), (ChartKind::Donut, Agg::Sum, Order::High, Theme::Red, Tall::Large, false, true));
        assert_eq!((c.x.clone(), c.y.clone(), ava.unit.as_deref(), c.marks[0].value), (Some(est), Some(ava.id.clone()), Some("%"), 50.));
        let v = &db.views[0];
        assert_eq!(v.group_by.as_deref(), Some(db.properties[1].id.as_str()));
        assert!(v.sorts[0].desc && v.visible.len() == names.len() - 1);
        let f = v.filter.as_ref().unwrap();
        assert_eq!((f.conditions[0].value.clone(), f.groups[0].logical, f.groups[0].conditions[0].value.clone()), (Some(json!("Hecho")), Logic::Or, Some(json!(5))));
        assert!(db.views[1].filter.is_none() && db.views[1].timeline_end.is_some());
        let props = of("Pintar").extra["properties"].clone();
        let prop = |n: &str| props.as_array().unwrap().iter().find(|p| p["name"] == n).unwrap().clone();
        assert_eq!((prop("Estado")["type"].clone(), prop("Estado")["value"].clone(), prop("Bloquea")["value"].clone()), (json!("status"), json!("Hecho"), json!("Lijar")));
        assert_eq!(store.load_blocks(&of("Pintar").id).unwrap()[0].text, "Dentro");
        let notes: Vec<String> = report.approximations.lines();
        assert!(notes.iter().any(|n| n.contains("sin filtrar")) && notes.iter().any(|n| n.contains("formularios")), "{notes:?}");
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
        assert_eq!(rows, [vec![(4, "uno"), (8, "dos")], vec![(12, "tres")]]);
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
        assert_eq!((home.len(), there.len()), (2, 2));
        // The same text in both, together from now on; each shows its own views.
        assert_eq!(home[0].text, there[0].text);
        assert!(home[0].extra[folio_store::SYNC_GROUP].is_string() && home[0].extra[folio_store::SYNC_GROUP] == there[0].extra[folio_store::SYNC_GROUP]);
        assert!(!home[0].extra.contains_key(folio_core::database::PLACE) && !home[1].extra.contains_key(folio_store::SYNC_GROUP));
        let views = |b: &folio_core::Block| Database::parse_in(&b.text, folio_core::database::place_in(&b.extra)).unwrap().views;
        assert_eq!(views(&home[0]).iter().map(|v| v.name.clone()).collect::<Vec<_>>(), ["Tablero", "Reciente", "Gráfico"]);
        let own = views(&there[0]);
        assert_eq!(own.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["Pendientes", "Todas"]);
        // A whole group of states is each of them.
        let f = own[0].filter.as_ref().unwrap();
        assert_eq!(f.conditions.iter().map(|c| (c.op, c.value.clone().unwrap())).collect::<Vec<_>>(), [(FilterOp::NotEquals, json!("Hecho")), (FilterOp::NotEquals, json!("Descartado"))]);
        // Notion does not say it, but it was only what is of this project.
        let db = Database::parse(&there[0].text).unwrap();
        let col = db.properties.iter().find(|p| p.name == "Proyecto").unwrap();
        let c = &own[1].filter.as_ref().unwrap().conditions[0];
        assert_eq!((c.op, c.value.clone(), c.property_id.as_str()), (FilterOp::Contains, Some(json!(format!("[Obra](folio://open/{})", of("Obra")))), col.id.as_str()));
        // One with only a chart is the chart; of one with only a form, a link to the table.
        assert_eq!(views(&there[1]).iter().map(|v| (v.name.clone(), v.ty)).collect::<Vec<_>>(), [("Reparto".into(), ViewType::Chart)]);
        let last = store.load_blocks(&of("Obra")).unwrap().pop().unwrap();
        assert_eq!(last.text, format!("[Tareas](folio://open/{})", of("Casa")));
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
