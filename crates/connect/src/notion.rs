//! Notion, to bring a whole workspace: what its API says, kept on disk as it comes, for `folio_interop::notion_api`
//! to make a notebook of. <https://developers.notion.com/reference/intro>
//!
//! It is read once, in an order that can be cut anywhere: each page and each database is a file written when all of
//! it (its files too) is there, and going on again starts from the beginning and passes over those. The addresses of
//! files last an hour: they are fetched after what they are in is read and, if they are too old by then (the rows of a
//! big table), asked for again. The permission goes to the API alone, never to where the files are.
//!
//! Blocking: on a background thread. The log gets counts and status codes, never a title, an address or the token.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use folio_interop::notion_api::{BOOK, FILES, file_key, plain_id, title_of};
use folio_interop::notion_text::{id_of, kept as notions, mentions, name_in, svg_png};
use serde_json::{Map, Value, json};
use web_time::{Duration, Instant};
use zeroize::Zeroizing;

use crate::Error;
use crate::http::Http;

#[path = "notion_blocks.rs"]
mod blocks;

pub const API: &str = "https://api.notion.com";
/// The version of the API this was written for.
const VERSION: &str = "2026-12-01";
/// A query of a data source gives no more rows than these.
const MOST_ROWS: usize = 10_000;
/// Parts of a page asked for apart, at most.
const MOST_PARTS: usize = 2_000;

/// Why it stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// The user said so.
    Asked,
    /// Notion does not take the permission (any more).
    Refused,
    /// No answer; only while there is nothing to wait for (the first questions).
    Offline,
    /// The disk.
    Disk(String),
    /// Anything else Notion said.
    Said(Error),
}

type Got<T> = std::result::Result<T, Stop>;

/// What the screen shows while it goes on.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Seen {
    pub pages: usize,
    pub databases: usize,
    pub files: usize,
    /// What is left, that is known of.
    pub left: usize,
    /// What it is on.
    pub title: String,
    /// Waiting for the network.
    pub offline: bool,
    /// Pages and databases the permission does not reach.
    pub closed: usize,
    /// Seconds spent asking, without the waits for the network.
    pub secs: f64,
    /// Read in this go (what was already there does not say how fast it goes).
    pub fresh: usize,
}

impl Seen {
    /// Minutes left, once it can be told.
    pub fn minutes(&self) -> Option<usize> {
        (self.fresh >= 10 && self.secs > 3. && self.left > 0).then(|| ((self.secs / self.fresh as f64 * self.left as f64) / 60.).ceil() as usize)
    }
}

/// A run, seen from the screen.
#[derive(Default)]
pub struct Run {
    pub stop: AtomicBool,
    seen: Mutex<Seen>,
}

impl Run {
    pub fn seen(&self) -> Seen {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn see(&self, f: impl FnOnce(&mut Seen)) {
        f(&mut self.seen.lock().unwrap_or_else(|e| e.into_inner()));
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Sleep, unless told to stop.
    fn wait(&self, secs: f64) -> Got<()> {
        let from = Instant::now();
        while from.elapsed().as_secs_f64() < secs {
            if self.stopped() {
                return Err(Stop::Asked);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if self.stopped() { Err(Stop::Asked) } else { Ok(()) }
    }
}

/// A page or a database nobody else in the list holds.
#[derive(Debug, Clone, PartialEq)]
pub struct Top {
    pub id: String,
    pub title: String,
    /// An emoji.
    pub icon: Option<String>,
    pub database: bool,
    /// The pages under it that the search knows of, with itself.
    pub pages: usize,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Inventory {
    pub top: Vec<Top>,
    pub pages: usize,
    pub databases: usize,
}

/// What to bring.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// The name of the workspace: the notebook's.
    pub space: String,
    pub top: Vec<(String, bool)>,
    /// Everything there is.
    pub all: bool,
    pub sections: bool,
}

pub struct Notion {
    api: Http,
    /// Without the permission.
    files: ureq::Agent,
}

fn hex(v: &Value) -> Option<String> {
    v.as_str().map(plain_id).filter(|s| s.len() == 32 && s.bytes().all(|c| c.is_ascii_hexdigit()))
}

/// With dashes, as its addresses want it.
fn dashed(id: &str) -> String {
    if id.len() != 32 {
        return id.to_string();
    }
    format!("{}-{}-{}-{}-{}", &id[..8], &id[8..12], &id[12..16], &id[16..20], &id[20..])
}

/// A picture somewhere else on the web: it is brought too, before its address goes stale.
fn elsewhere(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url) else { return false };
    let Some(url::Host::Domain(host)) = u.host() else { return false };
    let host = host.to_ascii_lowercase();
    let own = cfg!(test) || !(host == "localhost" || !host.contains('.') || [".local", ".internal", ".lan", ".home.arpa", ".localhost"].iter().any(|e| host.ends_with(e)));
    u.scheme().starts_with("http") && own && !notions(url)
}

/// The addresses in an answer that are files of Notion, with their name when it says it.
fn files_in(v: &Value, out: &mut Vec<(String, Option<String>)>) {
    match v {
        Value::Object(o) => {
            if let Some(u) = o.get("file").and_then(|f| f.get("url")).and_then(Value::as_str)
                && u.starts_with("http")
            {
                out.push((u.to_string(), o.get("name").and_then(Value::as_str).filter(|n| !n.starts_with("http")).map(str::to_string)));
            }
            o.values().for_each(|x| files_in(x, out));
        }
        Value::Array(a) => a.iter().for_each(|x| files_in(x, out)),
        _ => {}
    }
}

/// The pictures of a page or a database object.
fn looks(o: &Value) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    files_in(&json!([o["icon"], o["cover"], o["icon"]["custom_emoji"]]), &mut out);
    if let Some(u) = o["icon"]["custom_emoji"]["url"].as_str().filter(|u| notions(u)) {
        out.push((u.to_string(), None));
    }
    out
}

fn disk(e: std::io::Error) -> Stop {
    Stop::Disk(e.to_string())
}

fn save(path: &Path, v: &Value) -> Got<()> {
    let tmp = path.with_extension("part");
    let write = || -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            fs::create_dir_all(d)?;
        }
        fs::write(&tmp, v.to_string())?;
        fs::rename(&tmp, path)
    };
    write().map_err(disk)
}

fn load(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

impl Notion {
    pub fn new(base: &str, token: &str) -> Self {
        let bearer = Zeroizing::new(format!("Bearer {}", token.trim()));
        let agent = ureq::Agent::config_builder().http_status_as_error(false).timeout_connect(Some(Duration::from_secs(20))).timeout_recv_response(Some(Duration::from_secs(60))).max_redirects(10).user_agent("Folio").build();
        Self { api: Http::new("notion", base.trim_end_matches('/'), vec![("Authorization", bearer), ("Notion-Version", Zeroizing::new(VERSION.into()))]), files: agent.into() }
    }

    /// One question. A busy or a broken Notion is asked again; without a network, `patient` waits for it.
    fn ask(&self, run: &Run, patient: bool, method: &str, path: &str, query: &[(&str, &str)], body: Option<&Value>) -> Got<Value> {
        let mut broken = 0;
        let mut out = 0;
        loop {
            if run.stopped() {
                return Err(Stop::Asked);
            }
            match self.api.send(method, path, query, body) {
                Ok(a) => {
                    if out > 0 {
                        run.see(|s| s.offline = false);
                    }
                    return Ok(a.body);
                }
                Err(Error::Busy(secs)) => run.wait(secs.clamp(1, 3600) as f64)?,
                Err(Error::Network) if patient => {
                    run.see(|s| s.offline = true);
                    out += 1;
                    run.wait(f64::from(out.min(12)) * 5.)?;
                }
                Err(Error::Network) => return Err(Stop::Offline),
                Err(Error::Refused(500.., _) | Error::Odd(_)) if broken < 5 => {
                    broken += 1;
                    run.wait(f64::from(1 << broken))?;
                }
                Err(e) => return Err(Stop::Said(e)),
            }
        }
    }

    fn get(&self, run: &Run, path: &str, query: &[(&str, &str)]) -> Got<Value> {
        self.ask(run, true, "GET", path, query, None)
    }

    /// Something that may not be for this permission: `None`, unless the permission itself is not good any more.
    fn may<T>(&self, run: &Run, r: Got<T>) -> Got<Option<T>> {
        match r {
            Ok(v) => Ok(Some(v)),
            Err(Stop::Said(Error::Key)) => match self.get(run, "/v1/users/me", &[]) {
                Ok(_) => Ok(None),
                Err(Stop::Said(Error::Key)) => Err(Stop::Refused),
                Err(e) => Err(e),
            },
            Err(Stop::Said(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Everything of a list that comes in parts.
    fn whole(&self, run: &Run, method: &str, path: &str, query: &[(&str, &str)], body: Option<&Value>, mut each: impl FnMut(Vec<Value>) -> Got<()>) -> Got<()> {
        let mut cursor: Option<String> = None;
        loop {
            let mut q = query.to_vec();
            let mut b = body.cloned();
            match &mut b {
                Some(b) => {
                    b["page_size"] = json!(100);
                    if let Some(c) = &cursor {
                        b["start_cursor"] = json!(c);
                    }
                }
                None => {
                    q.push(("page_size", "100"));
                    q.extend(cursor.as_deref().map(|c| ("start_cursor", c)));
                }
            }
            let mut v = self.ask(run, true, method, path, &q, b.as_ref())?;
            let next = v["next_cursor"].as_str().map(str::to_string).filter(|_| v["has_more"] == true);
            each(match v["results"].take() {
                Value::Array(a) => a,
                _ => Vec::new(),
            })?;
            if next.is_none() || next == cursor {
                return Ok(());
            }
            cursor = next;
        }
    }

    /// Whether Notion takes the permission: the name of the workspace.
    pub fn who(&self, run: &Run) -> Got<String> {
        match self.ask(run, false, "GET", "/v1/users/me", &[], None) {
            Ok(v) => Ok(v["bot"]["workspace_name"].as_str().filter(|n| !n.trim().is_empty()).unwrap_or("Notion").to_string()),
            Err(Stop::Said(Error::Key | Error::Refused(400, _))) => Err(Stop::Refused),
            Err(e) => Err(e),
        }
    }

    /// What there is, for the user to choose. `found`: how much of it so far.
    pub fn inventory(&self, run: &Run, found: &dyn Fn(usize)) -> Got<Inventory> {
        // id → (title, icon, database, parent)
        let mut all: HashMap<String, (String, Option<String>, bool, Option<String>)> = HashMap::new();
        let mut order = Vec::new();
        let emoji = |o: &Value| o["icon"]["emoji"].as_str().map(str::to_string);
        for kind in ["page", "data_source"] {
            let body = json!({"filter": {"property": "object", "value": kind}});
            self.whole(run, "POST", "/v1/search", &[], Some(&body), |v| {
                for o in v.iter().filter(|o| o["in_trash"] != true && o["archived"] != true) {
                    let (id, parent) = if kind == "page" {
                        let p = &o["parent"];
                        (hex(&o["id"]), hex(&p["page_id"]).or_else(|| hex(&p["database_id"])).or_else(|| hex(&p["block_id"])).or_else(|| hex(&p["data_source_id"])))
                    } else {
                        (hex(&o["parent"]["database_id"]), hex(&o["database_parent"]["page_id"]).or_else(|| hex(&o["database_parent"]["block_id"])))
                    };
                    let Some(id) = id else { continue };
                    if !all.contains_key(&id) {
                        all.insert(id.clone(), (title_of(o), emoji(o), kind != "page", parent));
                        order.push(id);
                    }
                }
                found(all.len());
                Ok(())
            })?;
        }
        // A page inside a column or a toggle says the block: the page is some blocks up.
        let blocks: Vec<(String, String)> = all.iter().filter_map(|(id, i)| Some((id.clone(), i.3.clone().filter(|p| !all.contains_key(p))?))).collect();
        let mut known: HashMap<String, Option<String>> = HashMap::new();
        for (id, block) in blocks {
            let mut path = Vec::new();
            let mut at = Some(block);
            let mut to = None;
            while let Some(b) = at.take().filter(|_| path.len() < 12) {
                if all.contains_key(&b) {
                    to = Some(b);
                    break;
                }
                if let Some(k) = known.get(&b) {
                    to = k.clone();
                    break;
                }
                path.push(b.clone());
                let got = self.get(run, &format!("/v1/blocks/{}", dashed(&b)), &[]);
                let Some(v) = self.may(run, got)? else { break };
                at = hex(&v["parent"]["page_id"]).or_else(|| hex(&v["parent"]["block_id"]));
            }
            known.extend(path.into_iter().map(|b| (b, to.clone())));
            if let Some(i) = all.get_mut(&id) {
                i.3 = to;
            }
        }
        let top_of = |id: &String| {
            let (mut at, mut n) = (id.clone(), 0);
            while let Some(p) = all.get(&at).and_then(|i| i.3.clone()).filter(|p| all.contains_key(p) && n < 200) {
                at = p;
                n += 1;
            }
            at
        };
        let mut count: HashMap<String, usize> = HashMap::new();
        for id in all.keys() {
            *count.entry(top_of(id)).or_default() += 1;
        }
        let mut top: Vec<Top> = order
            .iter()
            .filter(|id| top_of(id) == **id)
            .map(|id| {
                let i = &all[id];
                Top { id: id.clone(), title: i.0.clone(), icon: i.1.clone(), database: i.2, pages: count[id] }
            })
            .collect();
        top.sort_by_key(|t| (t.title.is_empty(), t.title.to_lowercase()));
        let databases = all.values().filter(|i| i.2).count();
        folio_log::info("notion: inventory", &[("pages", (all.len() - databases).into()), ("databases", databases.into()), ("top", top.len().into())]);
        Ok(Inventory { top, pages: all.len() - databases, databases })
    }
}

// ------------------------------------------------------------------ the copy

/// Note what is to be brought in `dir`, to begin or to go on later.
pub fn begin(dir: &Path, c: &Choice) -> Got<()> {
    let top: Vec<Value> = c.top.iter().map(|(id, db)| json!({"id": id, "database": db})).collect();
    save(&dir.join("job.json"), &json!({"space": c.space, "top": top, "all": c.all, "sections": c.sections}))
}

/// What a copy left halfway was bringing.
pub fn left(dir: &Path) -> Option<Choice> {
    let j = load(&dir.join("job.json"))?;
    let top = j["top"].as_array()?.iter().filter_map(|t| Some((hex(&t["id"])?, t["database"] == true))).collect();
    Some(Choice { space: j["space"].as_str()?.to_string(), top, all: j["all"] == true, sections: j["sections"] == true })
}

struct Copy<'a> {
    notion: &'a Notion,
    run: &'a Run,
    dir: PathBuf,
    /// Files by address: also in `files.jsonl`, a line each.
    files: HashMap<String, String>,
    log: fs::File,
    numbers: usize,
    people: HashMap<String, String>,
    /// People by id: `{"name", "email"}`.
    met: Map<String, Value>,
    /// People to be written down.
    news: bool,
    /// Pictures of elsewhere that stay as an address.
    away: HashSet<String>,
    /// Whether it may ask for these at all.
    comments: bool,
    users: bool,
    /// The properties of the data sources that came.
    schemas: HashMap<String, Value>,
    /// Other data sources: their database and their properties, if they can be read.
    others: HashMap<String, Option<(String, Value)>>,
    queue: VecDeque<(String, bool)>,
    queued: HashSet<String>,
    closed: Vec<String>,
}

/// Bring what `begin` noted. When it ends, the folder is what `folio_interop::notion_api::import` reads.
pub fn copy(notion: &Notion, dir: &Path, run: &Run) -> Got<()> {
    let choice = left(dir).ok_or_else(|| Stop::Disk("job.json".into()))?;
    let started = Instant::now();
    let list = dir.join("files.jsonl");
    let mut files = HashMap::new();
    let mut numbers = 0;
    for l in fs::read_to_string(&list).unwrap_or_default().lines() {
        // (a line cut short is of a file that is fetched again)
        if let Ok(v) = serde_json::from_str::<Value>(l)
            && let (Some(k), Some(p)) = (v[0].as_str(), v[1].as_str())
        {
            numbers = numbers.max(p.split('/').nth(1).and_then(|n| n.parse().ok()).unwrap_or(0));
            files.insert(k.to_string(), p.to_string());
        }
    }
    fs::create_dir_all(dir.join(BOOK).join(FILES)).map_err(disk)?;
    let mut log = fs::OpenOptions::new().create(true).append(true).open(&list).map_err(disk)?;
    log.write_all(b"\n").map_err(disk)?;
    let people = load(&dir.join("people.json")).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    let met = load(&dir.join("users.json")).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    run.see(|s| *s = Seen { files: files.len(), ..Seen::default() });
    let mut c = Copy { notion, run, dir: dir.to_path_buf(), files, log, numbers, people, met, news: false, away: HashSet::new(), comments: true, users: true, schemas: HashMap::new(), others: HashMap::new(), queue: VecDeque::new(), queued: HashSet::new(), closed: Vec::new() };
    for (id, db) in &choice.top {
        c.push(id.clone(), *db);
    }
    let r = c.all(&choice, started);
    folio_log::info(
        "notion: copy",
        &[("whole", r.is_ok().into()), ("pages", run.seen().pages.into()), ("databases", run.seen().databases.into()), ("files", c.files.len().into()), ("closed", c.closed.len().into()), ("ms", folio_log::since(started))],
    );
    r
}

/// Where the address of a file was read: asked again, it gives a new one.
enum From {
    /// A page as an object: its properties, its icon and its cover.
    Page(String),
    /// What a page says.
    Text(String),
    Comments(String),
    Database(String),
}

impl Copy<'_> {
    fn push(&mut self, id: String, database: bool) {
        if self.queued.insert(id.clone()) {
            self.queue.push_back((id, database));
        }
    }

    fn all(&mut self, choice: &Choice, started: Instant) -> Got<()> {
        self.drain(started)?;
        // What the search knows and no page mentioned.
        if choice.all {
            for kind in ["page", "data_source"] {
                let mut more = Vec::new();
                self.notion.whole(self.run, "POST", "/v1/search", &[], Some(&json!({"filter": {"property": "object", "value": kind}})), |v| {
                    for o in v.iter().filter(|o| o["in_trash"] != true && o["archived"] != true) {
                        // (a row comes with its table, which has to be read first)
                        let table = hex(&o["parent"]["database_id"]);
                        more.extend(if kind == "page" { table.map(|t| (t, true)).or_else(|| Some((hex(&o["id"])?, false))) } else { table.map(|t| (t, true)) });
                    }
                    Ok(())
                })?;
                for (id, db) in more {
                    self.push(id, db);
                }
            }
            self.drain(started)?;
        }
        let map = |m: &HashMap<String, String>| Value::Object(m.iter().map(|(k, v)| (k.clone(), json!(v))).collect::<Map<_, _>>());
        self.me()?;
        self.relations()?;
        self.keep_people()?;
        save(&self.dir.join("files.json"), &map(&self.files))?;
        let top: Vec<&String> = choice.top.iter().map(|t| &t.0).collect();
        save(&self.dir.join("space.json"), &json!({"name": choice.space, "top": top, "closed": self.closed}))
    }

    fn drain(&mut self, started: Instant) -> Got<()> {
        while let Some((id, database)) = self.queue.pop_front() {
            if self.run.stopped() {
                return Err(Stop::Asked);
            }
            let path = self.dir.join(if database { "db" } else { "pages" }).join(format!("{id}.json"));
            let had = load(&path);
            let fresh = had.is_none();
            let got = match had {
                Some(v) => Some(v),
                None if database => self.database(&id)?,
                None => self.page(&id)?,
            };
            match got {
                Some(v) => {
                    if fresh {
                        // (before it: what is there is not asked again)
                        self.keep_people()?;
                        save(&path, &v)?;
                    }
                    self.inside(&v, database);
                    // (a linked one is not one more)
                    let linked = v["of"].is_array();
                    self.run.see(|s| match database {
                        true => s.databases += usize::from(!linked),
                        false => s.pages += 1,
                    });
                }
                None => {
                    self.closed.push(id);
                    self.run.see(|s| s.closed += 1);
                }
            }
            let left = self.queue.len();
            self.run.see(|s| {
                s.left = left;
                s.fresh += usize::from(fresh);
                if !s.offline {
                    s.secs = started.elapsed().as_secs_f64();
                }
            });
        }
        Ok(())
    }

    /// What a page or a database holds, to be read too.
    fn inside(&mut self, v: &Value, database: bool) {
        if database {
            for s in v["sources"].as_array().into_iter().flatten().map(|s| &s["source"]) {
                if let Some(id) = hex(&s["id"]) {
                    self.schemas.insert(id, s["properties"].clone());
                }
            }
            for r in v["sources"].as_array().into_iter().flatten().flat_map(|s| s["rows"].as_array().into_iter().flatten()) {
                if let Some(id) = hex(&r["id"]) {
                    self.push(id, false);
                }
            }
            // A linked one shows what is in others.
            for id in v["of"].as_array().into_iter().flatten().filter_map(hex) {
                self.push(id, true);
            }
            return;
        }
        let m = mentions(v["markdown"].as_str().unwrap_or(""));
        for id in m.pages.iter().filter_map(|u| id_of(u)) {
            self.push(id, false);
        }
        for id in m.databases.iter().filter_map(|(u, _)| id_of(u)) {
            self.push(id, true);
        }
    }

    // -------------------------------------------------------------- a page

    fn page(&mut self, id: &str) -> Got<Option<Value>> {
        let path = format!("/v1/pages/{}", dashed(id));
        let Some(page) = self.may(self.notion.get(self.run, &path, &[]))? else { return Ok(None) };
        let title = title_of(&page);
        self.run.see(|s| s.title = title);
        self.fetch_all(looks(&page), &From::Page(id.into()))?;
        self.cover(&page)?;
        self.people_of(&page)?;
        let markdown = self.text(id)?;
        let m = mentions(&markdown);
        self.fetch_all(m.files.into_iter().filter(|u| notions(u)).map(|u| (u, None)).collect(), &From::Text(id.into()))?;
        for u in m.pictures.iter().filter(|u| elsewhere(u)) {
            self.picture(u)?;
        }
        for p in m.people.iter().filter_map(|u| id_of(u)) {
            self.person(&p)?;
        }
        let comments = json!(self.said(id)?);
        let mut files = Vec::new();
        files_in(&comments, &mut files);
        self.fetch_all(files, &From::Comments(id.into()))?;
        self.people_of(&comments)?;
        Ok(Some(json!({"page": page, "markdown": markdown, "comments": comments})))
    }

    /// The comments of a page.
    fn said(&mut self, id: &str) -> Got<Vec<Value>> {
        let mut comments = Vec::new();
        if self.comments {
            let id = dashed(id);
            let got = self.notion.whole(self.run, "GET", "/v1/comments", &[("block_id", &id)], None, |v| {
                comments.extend(v);
                Ok(())
            });
            // (a permission without them)
            let key = got == Err(Stop::Said(Error::Key));
            if self.may(got)?.is_none() && key {
                self.comments = false;
            }
        }
        Ok(comments)
    }

    /// What a page says, with what its Markdown leaves out.
    fn text(&mut self, id: &str) -> Got<String> {
        let text = self.markdown(&format!("/v1/pages/{}", dashed(id)))?.unwrap_or_default();
        self.resolved(id, text)
    }

    fn may<T>(&self, r: Got<T>) -> Got<Option<T>> {
        self.notion.may(self.run, r)
    }

    /// The text of a page, with the parts of a long one that Notion left for later.
    fn markdown(&self, path: &str) -> Got<Option<String>> {
        let query = [("markdown_version", "v2"), ("include_transcript", "true")];
        let Some(v) = self.may(self.notion.get(self.run, &format!("{path}/markdown"), &query))? else { return Ok(None) };
        let mut text = v["markdown"].as_str().unwrap_or("").to_string();
        let mut left = v["truncated"] == true;
        let mut tried: HashSet<String> = HashSet::new();
        while left {
            left = false;
            for (url, tag) in mentions(&text).unknown {
                // (the block, after `#`)
                let Some(block) = url.rsplit_once('#').and_then(|(_, b)| id_of(b)).or_else(|| id_of(&url)) else { continue };
                if tried.len() >= MOST_PARTS || !tried.insert(block.clone()) {
                    continue;
                }
                let got = self.notion.get(self.run, &format!("/v1/pages/{}/markdown", dashed(&block)), &query);
                if let Some(part) = self.may(got)?.and_then(|p| p["markdown"].as_str().map(str::to_string)) {
                    text = put_in(&text, &tag, &part);
                    left = true;
                }
            }
        }
        Ok(Some(text))
    }

    fn person(&mut self, id: &str) -> Got<()> {
        if !self.users || self.people.contains_key(id) {
            return Ok(());
        }
        let got = self.notion.get(self.run, &format!("/v1/users/{}", dashed(id)), &[]);
        let key = matches!(got, Err(Stop::Said(Error::Key)));
        let u = self.may(got)?;
        self.users &= !key;
        match u {
            Some(u) => self.meet(id, &u),
            None => {
                self.people.insert(id.to_string(), String::new());
            }
        }
        self.news = true;
        Ok(())
    }

    /// Someone as Notion says them.
    fn meet(&mut self, id: &str, u: &Value) {
        let name = u["name"].as_str().unwrap_or("");
        self.people.insert(id.to_string(), name.to_string());
        self.met.insert(id.to_string(), json!({"name": name, "email": u["person"]["email"]}));
        self.news = true;
    }

    /// Everyone in an answer.
    fn people_of(&mut self, v: &Value) -> Got<()> {
        let mut found = Vec::new();
        users_in(v, &mut found);
        for u in found {
            let Some(id) = hex(&u["id"]) else { continue };
            if self.met.contains_key(&id) {
                continue;
            }
            if u["name"].is_string() { self.meet(&id, u) } else { self.person(&id)? }
        }
        Ok(())
    }

    fn keep_people(&mut self) -> Got<()> {
        if self.news || !self.dir.join("users.json").exists() {
            save(&self.dir.join("people.json"), &json!(self.people))?;
            save(&self.dir.join("users.json"), &Value::Object(self.met.clone()))?;
            self.news = false;
        }
        Ok(())
    }

    /// Whose the permission is.
    /// <https://developers.notion.com/reference/get-self>
    fn me(&mut self) -> Got<()> {
        let Some(v) = self.may(self.notion.get(self.run, "/v1/users/me", &[]))? else { return Ok(()) };
        let u = if v["bot"]["owner"]["user"].is_object() { &v["bot"]["owner"]["user"] } else { &v };
        // (a permission of the workspace is of nobody)
        let Some(id) = hex(&u["id"]).filter(|_| !u["bot"].is_object() && u["type"] != "bot") else { return Ok(()) };
        self.people_of(&json!([{"object": "user", "id": u["id"], "name": u["name"], "person": u["person"]}]))?;
        let known = self.met.get(&id).cloned().unwrap_or_default();
        let or = |v: &Value, k: &str| if v.is_string() { v.clone() } else { known[k].clone() };
        save(&self.dir.join("me.json"), &json!({"id": id, "name": or(&u["name"], "name"), "email": or(&u["person"]["email"], "email")}))
    }

    // -------------------------------------------------------------- a database

    fn database(&mut self, id: &str) -> Got<Option<Value>> {
        let Some(db) = self.may(self.notion.get(self.run, &format!("/v1/databases/{}", dashed(id)), &[]))? else { return Ok(None) };
        let title = title_of(&db);
        self.run.see(|s| s.title = title);
        self.fetch_all(looks(&db), &From::Database(id.into()))?;
        self.cover(&db)?;
        self.people_of(&db)?;
        let mut sources = Vec::new();
        for ds in db["data_sources"].as_array().into_iter().flatten().filter_map(|s| hex(&s["id"])) {
            let path = format!("/v1/data_sources/{}", dashed(&ds));
            let Some(source) = self.may(self.notion.get(self.run, &path, &[]))? else { continue };
            let rows = self.rows(&path, &source)?;
            sources.push(json!({"source": source, "rows": rows}));
        }
        let mut names = Vec::new();
        let dashed_id = dashed(id);
        let got = self.notion.whole(self.run, "GET", "/v1/views", &[("database_id", &dashed_id)], None, |v| {
            names.extend(v.iter().filter_map(|v| hex(&v["id"])));
            Ok(())
        });
        self.may(got)?;
        let mut views = Vec::new();
        let mut n = 0;
        while let Some(v) = names.get(n).cloned() {
            n += 1;
            let Some(v) = self.may(self.notion.get(self.run, &format!("/v1/views/{}", dashed(&v)), &[]))? else { continue };
            // (the list may not say those inside of a dashboard)
            for w in v["configuration"]["rows"].as_array().into_iter().flatten().flat_map(|r| r["widgets"].as_array()).flatten().filter_map(|w| hex(&w["view_id"])) {
                if !names.contains(&w) {
                    names.push(w);
                }
            }
            views.push(v);
        }
        if !sources.is_empty() {
            return Ok(Some(json!({"database": db, "sources": sources, "views": views})));
        }
        // Linked: only views, of databases that are elsewhere.
        let mut of: Vec<String> = Vec::new();
        for ds in views.iter().filter_map(|v| hex(&v["data_source_id"])) {
            of.extend(self.home(&ds)?.filter(|h| !of.contains(h)));
        }
        Ok((!of.is_empty()).then(|| json!({"database": db, "sources": [], "views": views, "of": of})))
    }

    /// A data source of somewhere else: the database it is in and its properties.
    fn other(&mut self, ds: &str) -> Got<Option<(String, Value)>> {
        if let Some(h) = self.others.get(ds) {
            return Ok(h.clone());
        }
        let got = self.may(self.notion.get(self.run, &format!("/v1/data_sources/{}", dashed(ds)), &[]))?;
        let other = got.and_then(|s| Some((hex(&s["parent"]["database_id"])?, s["properties"].clone())));
        self.others.insert(ds.to_string(), other.clone());
        Ok(other)
    }

    fn home(&mut self, ds: &str) -> Got<Option<String>> {
        Ok(self.other(ds)?.map(|o| o.0))
    }

    /// The data sources that a relation or a rollup of what came reaches, and are not here.
    fn relations(&mut self) -> Got<()> {
        // By data source, the properties to look at; `None`: all.
        let mut left: Vec<(String, Option<String>)> = self.schemas.keys().map(|k| (k.clone(), None)).collect();
        left.sort();
        let mut seen: HashSet<(String, Option<String>)> = HashSet::new();
        let mut out = Map::new();
        while let Some((ds, only)) = left.pop() {
            if !seen.insert((ds.clone(), only.clone())) {
                continue;
            }
            if self.run.stopped() {
                return Err(Stop::Asked);
            }
            let props = match self.schemas.get(&ds) {
                Some(p) => p.clone(),
                None => {
                    let Some((home, props)) = self.other(&ds)? else { continue };
                    out.insert(ds, json!(home));
                    props
                }
            };
            let to = |p: &Value| hex(&p["relation"]["data_source_id"]);
            for (name, p) in props.as_object().into_iter().flatten() {
                if only.as_ref().is_some_and(|o| o != name) {
                    continue;
                }
                // (`Some("")`: only that it is there)
                left.extend(to(p).map(|d| (d, Some(String::new()))));
                let by = p["rollup"]["relation_property_name"].as_str().and_then(|n| to(&props[n]));
                left.extend(by.map(|d| (d, Some(p["rollup"]["rollup_property_name"].as_str().unwrap_or("").to_string()))));
            }
        }
        save(&self.dir.join("relations.json"), &Value::Object(out))
    }

    /// Every row of a data source. After ten thousand, Notion wants them asked for by when they were made.
    /// It gives only their title unless each property is asked for (since its version 2026-12-01).
    fn rows(&mut self, path: &str, source: &Value) -> Got<Vec<Value>> {
        // (they go in the address, that cannot be of any length; encoded already)
        let mut props: Vec<String> = source["properties"].as_object().into_iter().flatten().filter_map(|(_, p)| p["id"].as_str()).map(folio_interop::names::decode_percent).collect();
        props.sort();
        let parts: Vec<Vec<(&str, &str)>> = match props.is_empty() {
            true => vec![Vec::new()],
            false => props.chunks(60).map(|c| c.iter().map(|p| ("filter_properties", p.as_str())).collect()).collect(),
        };
        let mut rows: Vec<Value> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut body = json!({});
        loop {
            let (before, mut asked, mut last) = (rows.len(), 0, None);
            let mut new = Vec::new();
            let got = self.notion.whole(self.run, "POST", &format!("{path}/query"), &parts[0], Some(&body), |v| {
                asked += v.len();
                last = v.last().and_then(|r| r["created_time"].as_str().map(str::to_string)).or(last.take());
                new.extend(v.into_iter().filter(|r| r["object"] != "data_source" && r["in_trash"] != true));
                Ok(())
            });
            self.may(got)?;
            // The rest of the properties of a table that has very many.
            for part in &parts[1..] {
                let at: HashMap<String, usize> = new.iter().enumerate().filter_map(|(n, r)| Some((r["id"].as_str()?.to_string(), n))).collect();
                let got = self.notion.whole(self.run, "POST", &format!("{path}/query"), part, Some(&body), |v| {
                    for mut r in v {
                        let Some(to) = r["id"].as_str().and_then(|id| at.get(id)).and_then(|n| new[*n]["properties"].as_object_mut()) else { continue };
                        to.extend(r["properties"].as_object_mut().map(std::mem::take).unwrap_or_default());
                    }
                    Ok(())
                });
                self.may(got)?;
            }
            for mut r in new {
                let Some(id) = hex(&r["id"]).filter(|i| seen.insert(i.clone())) else { continue };
                self.complete(&id, &mut r)?;
                rows.push(r);
            }
            if asked < MOST_ROWS || (rows.len() == before && body["filter"].is_object()) {
                return Ok(rows);
            }
            let sorted = body["sorts"].is_array();
            body = json!({"sorts": [{"timestamp": "created_time", "direction": "ascending"}]});
            if let Some(l) = last.filter(|_| sorted) {
                body["filter"] = json!({"timestamp": "created_time", "created_time": {"on_or_after": l}});
            }
        }
    }

    /// A row with its files, all it is related to, and the names of its people.
    fn complete(&mut self, id: &str, row: &mut Value) -> Got<()> {
        let mut files = Vec::new();
        files_in(&row["properties"], &mut files);
        files.extend(looks(row));
        self.fetch_all(files, &From::Page(id.into()))?;
        let mut more = Vec::new();
        for (name, p) in row["properties"].as_object().into_iter().flatten() {
            let ty = p["type"].as_str().unwrap_or("");
            // (of people it does not say that there are more)
            if ty == "relation" && p["has_more"] == true || ty == "people" && p[ty].as_array().is_some_and(|a| a.len() >= 25) {
                more.push((name.clone(), ty.to_string(), p["id"].as_str().unwrap_or("").to_string()));
            }
        }
        for (name, ty, prop) in more {
            let mut all = Vec::new();
            let got = self.notion.whole(self.run, "GET", &format!("/v1/pages/{}/properties/{prop}", dashed(id)), &[], None, |v| {
                all.extend(v.into_iter().map(|x| x[ty.as_str()].clone()).filter(Value::is_object));
                Ok(())
            });
            if self.may(got)?.is_some() {
                row["properties"][name.as_str()][ty.as_str()] = Value::Array(all);
            }
        }
        self.people_of(row)
    }

    // -------------------------------------------------------------- files

    /// Files of Notion. One it refuses is asked for with a new address, that comes `from` where the other did.
    fn fetch_all(&mut self, files: Vec<(String, Option<String>)>, from: &From) -> Got<()> {
        let mut fresh: Option<(Instant, HashMap<String, String>)> = None;
        for (mut url, name) in files {
            let key = file_key(&url).to_string();
            if self.files.contains_key(&key) {
                continue;
            }
            if let Some(u) = fresh.as_ref().and_then(|f| f.1.get(&key)) {
                url = u.clone();
            }
            for _ in 0..3 {
                if self.fetch(&url, &key, name.clone())? {
                    break;
                }
                if fresh.as_ref().is_none_or(|f| f.0.elapsed() > Duration::from_secs(30 * 60)) {
                    fresh = Some((Instant::now(), self.again(from)?));
                }
                match fresh.as_ref().and_then(|f| f.1.get(&key)).filter(|u| **u != url) {
                    Some(u) => url = u.clone(),
                    None => {
                        folio_log::warn("notion: a file could not be had", &[]);
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    /// The addresses of the files of something, as they are now, by their key.
    fn again(&mut self, from: &From) -> Got<HashMap<String, String>> {
        let mut out = Vec::new();
        match from {
            From::Page(id) | From::Database(id) => {
                let what = if matches!(from, From::Page(_)) { "pages" } else { "databases" };
                if let Some(v) = self.may(self.notion.get(self.run, &format!("/v1/{what}/{}", dashed(id)), &[]))? {
                    files_in(&v, &mut out);
                    out.extend(looks(&v));
                }
            }
            From::Text(id) => out.extend(mentions(&self.text(id)?).files.into_iter().map(|u| (u, None))),
            From::Comments(id) => files_in(&json!(self.said(id)?), &mut out),
        }
        Ok(out.into_iter().map(|(u, _)| (file_key(&u).to_string(), u)).collect())
    }

    /// A cover from somewhere else.
    fn cover(&mut self, o: &Value) -> Got<()> {
        match o["cover"]["external"]["url"].as_str().filter(|u| elsewhere(u)) {
            Some(u) => self.picture(u),
            None => Ok(()),
        }
    }

    /// A picture of another place. If it is not there any more its page will say so; if it is and cannot be brought
    /// (a place that lets nobody in now, a kind Folio does not show) it stays as an address.
    fn picture(&mut self, url: &str) -> Got<()> {
        const MOST: u64 = 50 << 20;
        if self.files.contains_key(url) || self.away.contains(url) {
            return Ok(());
        }
        self.numbers += 1;
        let here = self.dir.join(BOOK).join(FILES).join(self.numbers.to_string());
        let path = here.join("picture");
        // Many places do not answer a program they do not know. (Tests have no https.)
        let mut ways = vec![(url.to_string(), false), (url.to_string(), true)];
        if let Some(rest) = url.strip_prefix("http://").filter(|_| !cfg!(test)) {
            ways.insert(0, (format!("https://{rest}"), false));
            ways.remove(1);
        }
        let mut found = None;
        let mut gone = false;
        for (n, (u, browser)) in ways.iter().enumerate() {
            let got = self.download(u, &path, Some((MOST, *browser)))?;
            gone = false;
            match got {
                Down::Here => {
                    let b = fs::read(&path).map_err(disk)?;
                    if let Some(ext) = picture_ext(&b) {
                        found = Some(ext);
                    } else if is_svg(&b) {
                        if let Some(png) = svg_png(&b) {
                            fs::write(&path, png).map_err(disk)?;
                            found = Some("png");
                        }
                        break;
                    } else {
                        // (a page that says that there is no picture)
                        gone = is_html(&b);
                    }
                    if found.is_some() || !gone {
                        break;
                    }
                }
                Down::Refused(s) => gone = matches!(s, 404 | 410),
                // With the network down it waits here.
                Down::Offline if n == 0 => {
                    let r = self.notion.get(self.run, "/v1/users/me", &[]);
                    self.may(r)?;
                }
                Down::Broken if n == 0 => self.run.wait(2.)?,
                Down::Broken | Down::Offline => {}
            }
        }
        let rel = match found {
            Some(ext) => {
                let from_url = name_in(url);
                let stem = from_url.rsplit_once('.').map_or(from_url.as_str(), |s| s.0);
                let short: String = stem.chars().take(60).collect();
                let name = folio_interop::names::link_safe_name(&format!("{}.{ext}", if short.trim().is_empty() { "image" } else { short.trim() }));
                fs::rename(&path, here.join(&name)).map_err(disk)?;
                self.run.see(|s| s.files += 1);
                format!("{FILES}/{}/{name}", self.numbers)
            }
            None => {
                let _ = fs::remove_dir_all(&here);
                if !gone {
                    self.away.insert(url.to_string());
                    return Ok(());
                }
                String::new()
            }
        };
        self.log.write_all(format!("{}\n", json!([url, rel])).as_bytes()).map_err(disk)?;
        self.files.insert(url.to_string(), rel);
        Ok(())
    }

    /// A file of Notion: whether it came.
    fn fetch(&mut self, url: &str, key: &str, name: Option<String>) -> Got<bool> {
        let name = folio_interop::names::link_safe_name(&name.unwrap_or_else(|| name_in(url)));
        self.numbers += 1;
        let rel = format!("{FILES}/{}/{name}", self.numbers);
        let path = self.dir.join(BOOK).join(&rel);
        let mut out = 0;
        let mut broken = 0;
        loop {
            if self.run.stopped() {
                return Err(Stop::Asked);
            }
            match self.download(url, &path, None)? {
                Down::Here => break,
                Down::Refused(_) => return Ok(false),
                Down::Broken if broken < 4 => {
                    broken += 1;
                    self.run.wait(f64::from(1 << broken))?;
                }
                Down::Broken => return Ok(false),
                Down::Offline if out < 60 => {
                    self.run.see(|s| s.offline = true);
                    out += 1;
                    self.run.wait(f64::from(out.min(12)) * 5.)?;
                }
                Down::Offline => return Ok(false),
            }
        }
        self.run.see(|s| {
            s.offline = false;
            s.files += 1;
        });
        self.log.write_all(format!("{}\n", json!([key, rel])).as_bytes()).map_err(disk)?;
        self.files.insert(key.to_string(), rel);
        Ok(true)
    }

    /// `other`: for what is not of Notion, its bytes at most and whether to ask as any browser would (the same for
    /// everyone: nothing in it is of who asks).
    fn download(&self, url: &str, path: &Path, other: Option<(u64, bool)>) -> Got<Down> {
        // (with what it may have in a name encoded)
        let url = url::Url::parse(url).map(String::from).unwrap_or_else(|_| url.to_string());
        let mut ask = self.notion.files.get(&url);
        if let Some((_, browser)) = other {
            ask = ask.header("Accept", "image/png,image/jpeg,image/webp,image/gif,image/svg+xml;q=0.9,image/*;q=0.8,*/*;q=0.5");
            if browser {
                ask = ask.header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0").header("Accept-Language", "en");
            }
        }
        let mut r = match ask.call() {
            Ok(r) => r,
            // (no wait makes these good)
            Err(ureq::Error::BadUri(_) | ureq::Error::Http(_) | ureq::Error::TooManyRedirects | ureq::Error::RedirectFailed) => return Ok(Down::Refused(0)),
            Err(_) => return Ok(Down::Offline),
        };
        match r.status().as_u16() {
            200..=299 => {}
            s => {
                folio_log::warn("notion: a file was refused", &[("status", s.into()), ("elsewhere", other.is_some().into())]);
                return Ok(if s >= 500 || s == 429 || s == 408 { Down::Broken } else { Down::Refused(s) });
            }
        }
        if let Some(d) = path.parent() {
            fs::create_dir_all(d).map_err(disk)?;
        }
        let part = path.with_extension("part");
        let mut to = fs::File::create(&part).map_err(disk)?;
        let mut from = r.body_mut().with_config().limit(other.map_or(4 << 30, |o| o.0)).reader();
        let mut buf = vec![0; 1 << 16];
        loop {
            if self.run.stopped() {
                return Err(Stop::Asked);
            }
            match from.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => to.write_all(&buf[..n]).map_err(disk)?,
                Err(_) => return Ok(Down::Broken),
            }
        }
        drop(to);
        fs::rename(&part, path).map_err(disk)?;
        Ok(Down::Here)
    }
}

/// Everyone in an answer: who made it, who is in a property, who is mentioned.
fn users_in<'v>(v: &'v Value, out: &mut Vec<&'v Value>) {
    match v {
        Value::Object(o) => {
            if o.get("object").is_some_and(|k| k == "user") {
                return out.push(v);
            }
            for (k, x) in o {
                match (k.as_str(), x) {
                    ("created_by" | "last_edited_by" | "user", Value::Object(u)) if u.contains_key("id") && !u.contains_key("type") => out.push(x),
                    ("people", Value::Array(a)) => out.extend(a),
                    _ => users_in(x, out),
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| users_in(x, out)),
        _ => {}
    }
}

/// The first letters of a file, if it is one of letters.
fn letters(b: &[u8]) -> String {
    let b = b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(b);
    String::from_utf8_lossy(&b[..b.len().min(4096)]).trim_start().to_ascii_lowercase()
}

fn is_html(b: &[u8]) -> bool {
    let s = letters(b);
    ["<!doctype html", "<html", "<head", "<body", "<script", "<meta"].iter().any(|t| s.starts_with(t)) || s.starts_with("<!--") && s.contains("<html")
}

fn is_svg(b: &[u8]) -> bool {
    let s = letters(b);
    s.starts_with('<') && s.contains("<svg") && !is_html(b)
}

/// What kind of picture these bytes are, of those Folio shows.
fn picture_ext(b: &[u8]) -> Option<&'static str> {
    Some(match b {
        [0x89, b'P', b'N', b'G', ..] => "png",
        [0xff, 0xd8, 0xff, ..] => "jpg",
        [b'G', b'I', b'F', b'8', ..] => "gif",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
        [b'B', b'M', ..] => "bmp",
        _ => return None,
    })
}

enum Down {
    Here,
    /// Not there, or not for us: the status.
    Refused(u16),
    /// It may be good a little later.
    Broken,
    Offline,
}

/// A part of a page in the place of its tag, as far to the right as it was.
fn put_in(text: &str, tag: &str, part: &str) -> String {
    let Some(i) = text.find(tag) else { return text.to_string() };
    let line = text[..i].rfind('\n').map_or(0, |p| p + 1);
    let margin: String = text[line..i].chars().take_while(|c| c.is_whitespace()).collect();
    let part = part.trim_matches('\n').replace('\n', &format!("\n{margin}"));
    format!("{}{part}{}", &text[..i], &text[i + tag.len()..])
}

#[cfg(test)]
#[path = "notion_tests.rs"]
mod tests;
