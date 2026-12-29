//! Evernote notebooks (`.enex`) to a folder the Markdown importer reads, as [`crate::onenote`] does with OneNote.
//!
//! The format is Evernote's own: <http://xml.evernote.com/pub/evernote-export4.dtd> (the file: notes, tags, dates,
//! files, tasks) and <http://xml.evernote.com/pub/enml2.dtd> (a note's text, a kind of XHTML). What today's app adds
//! to it are `--en-…` properties in `style` (checklists, code, highlights, where the tasks go), which no DTD has.
//!
//! Notes are read one by one, so a file of several gigabytes needs only the memory of its largest note. A file does
//! not say which note a link goes to (there are no identifiers in it): it goes to the only note called as the link.
//! Nothing here touches the network.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use base64::Engine as _;
use folio_core::calendar::tz::builtin_offset;
use folio_core::calendar::{Wall, model::utc_ms};
use folio_core::{Highlight, Ink, Marks, Span};
use folio_i18n::tr;
use md5::{Digest, Md5};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use serde_json::{Map, Value, json};

use crate::import::Limits;
use crate::names::{encode_path, link_safe_name, split_ext};
use crate::{Progress, Tally};

pub fn is_evernote_file(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("enex"))
}

/// The import's sources with every Evernote file replaced by the folder it was written to. Keep it until the import
/// is committed: the pictures and files are copied from that folder.
pub struct Converted {
    pub sources: Vec<PathBuf>,
    /// Evernote notes written.
    pub notes: usize,
    _temp: Option<TempDir>,
}

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The `.enex` files of a folder that has nothing else to import: one per notebook, as Evernote exports several.
fn folder_of_notebooks(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| is_evernote_file(p) && p.is_file()).collect();
    files.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    files
}

pub fn convert_sources(sources: &[PathBuf], temp_dir: Option<&Path>, limits: &Limits, progress: &Progress, notes: &mut Tally, skipped: &mut Tally) -> Result<Converted> {
    let mut out = Converted { sources: Vec::with_capacity(sources.len()), notes: 0, _temp: None };
    let mut empty = 0;
    let all = sources.iter().flat_map(|s| {
        let inside = if s.is_dir() { folder_of_notebooks(s) } else { Vec::new() };
        if inside.is_empty() { vec![s.clone()] } else { inside }
    });
    let all: Vec<PathBuf> = all.collect();
    // Several notebooks: a folder for each, in the same import.
    let several = all.iter().filter(|p| is_evernote_file(p)).count() > 1;
    let mut shelf: Option<PathBuf> = None;
    for (i, src) in all.into_iter().enumerate() {
        if !(is_evernote_file(&src) && src.is_file()) {
            out.sources.push(src);
            continue;
        }
        let base = match &out._temp {
            Some(t) => t.0.clone(),
            None => {
                let d = temp_dir.map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir).join(format!("folio-evernote-{}", uuid::Uuid::new_v4().simple()));
                fs::create_dir_all(&d)?;
                out._temp = Some(TempDir(d.clone()));
                d
            }
        };
        let name = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let dest = if several { base.join("Evernote").join(format!("n{i:06}")) } else { base.join(i.to_string()).join(link_safe_name(&name)) };
        fs::create_dir_all(&dest)?;
        let t0 = web_time::Instant::now();
        let n = convert(BufReader::with_capacity(1 << 16, fs::File::open(&src)?), &dest, limits, progress, notes, skipped)?;
        folio_log::info("import: evernote converted", &[("notes", n.into()), ("ms", folio_log::since(t0))]);
        if n == 0 {
            skipped.add(&tr!("store-import-note-evernote-empty"), Some(&name));
            empty += 1;
            continue;
        }
        out.notes += n;
        if several {
            fs::write(dest.with_extension("md"), format!("---\ntitle: {}\norder: {i}\nfolio: {{\"isFolder\":true}}\n---\n", Value::String(name)))?;
            if shelf.is_none() {
                shelf = dest.parent().map(Path::to_path_buf);
                out.sources.extend(shelf.clone());
            }
            continue;
        }
        out.sources.push(dest);
    }
    if out.sources.is_empty() && empty > 0 {
        bail!("{}", tr!("store-import-err-evernote-empty"));
    }
    Ok(out)
}

// ------------------------------------------------------------------ the file

#[derive(Default)]
struct Note {
    title: String,
    content: String,
    created: Option<String>,
    updated: Option<String>,
    tags: Vec<String>,
    url: String,
    reminder: Option<i64>,
    reminder_done: bool,
    tasks: Vec<Task>,
    files: Vec<Attached>,
}

#[derive(Default)]
struct Task {
    title: String,
    done: bool,
    flag: bool,
    sort: String,
    group: String,
    due: Option<i64>,
    day_only: bool,
    zone: String,
    repeat: String,
    reminder: bool,
}

#[derive(Default)]
struct Attached {
    /// How the note names it: the MD5 of its bytes.
    hash: String,
    /// Where it was written, from the folder of the notes.
    path: String,
    mime: String,
    used: bool,
}

#[derive(Default)]
struct Incoming {
    data: Vec<u8>,
    mime: String,
    name: String,
}

/// `20070120T174209Z` (or `2007-01-20T17:42:09.000Z`) as milliseconds since 1970 (UTC).
pub(crate) fn when(s: &str) -> Option<i64> {
    let d: Vec<i64> = s.trim().bytes().filter(u8::is_ascii_digit).map(|b| i64::from(b - b'0')).collect();
    let n = |a: usize, b: usize| d.get(a..b).map(|x| x.iter().fold(0, |t, v| t * 10 + v));
    let (y, m, day) = (n(0, 4)?, n(4, 6)?, n(6, 8)?);
    let (hh, mm, ss) = (n(8, 10).unwrap_or(0), n(10, 12).unwrap_or(0), n(12, 14).unwrap_or(0));
    if !((1..=12).contains(&m) && (1..=31).contains(&day) && hh < 24 && mm < 60 && ss < 61) {
        return None;
    }
    Some(utc_ms(y, m, day, hh, mm) + ss * 1000)
}

/// An instant as the clock says it in `zone` (or in this computer's).
fn local(ms: i64, zone: &str) -> Wall {
    let wall = |ms: i64| Wall::new(ms.div_euclid(86_400_000), (ms.rem_euclid(86_400_000) / 60_000) as u32);
    let here = iana_time_zone::get_timezone().unwrap_or_default();
    let offset = |w: Wall| builtin_offset(zone, w).or_else(|| builtin_offset(&here, w)).unwrap_or(0);
    let guess = wall(ms + i64::from(offset(wall(ms))) * 1000);
    wall(ms + i64::from(offset(guess)) * 1000)
}

fn convert(file: impl BufRead, dir: &Path, limits: &Limits, progress: &Progress, notes: &mut Tally, skipped: &mut Tally) -> Result<usize> {
    let mut w = Writer { dir, limits, notes, skipped, count: 0, files: 0, titles: HashMap::new(), linked: Vec::new() };
    progress.stage(&tr!("store-import-stage-evernote"), 0);
    let mut r = Reader::from_reader(file);
    r.config_mut().check_end_names = false;
    let (mut buf, mut text) = (Vec::new(), String::new());
    let mut note: Option<Note> = None;
    let mut task: Option<Task> = None;
    let mut res: Option<Incoming> = None;
    let mut seen_root = false;
    loop {
        buf.clear();
        match r.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                text.clear();
                match e.name().as_ref() {
                    "en-export" => seen_root = true,
                    "note" => {
                        progress.check()?;
                        note = Some(Note::default());
                    }
                    "task" => task = Some(Task::default()),
                    "resource" => res = Some(Incoming::default()),
                    _ => {}
                }
            }
            Ok(Event::Text(t)) => text.push_str(&t),
            Ok(Event::CData(t)) => text.push_str(&t),
            Ok(Event::GeneralRef(e)) => text.push_str(&entity(&e)),
            Ok(Event::End(e)) => {
                let name = e.name();
                let name = name.as_ref();
                let Some(n) = note.as_mut() else { continue };
                if let Some(t) = task.as_mut() {
                    let v = text.trim();
                    match name {
                        "title" => t.title = v.to_string(),
                        "taskStatus" => t.done = v == "completed",
                        "taskFlag" => t.flag = v == "true",
                        "sortWeight" => t.sort = v.to_string(),
                        "taskGroupNoteLevelID" => t.group = v.to_string(),
                        "dueDate" => t.due = when(v),
                        "dueDateUIOption" => t.day_only = v == "date_only",
                        "timeZone" => t.zone = v.to_string(),
                        "recurrence" => t.repeat = v.strip_prefix("RRULE:").unwrap_or(v).to_string(),
                        "reminder" => t.reminder = true,
                        "task" => n.tasks.extend(task.take()),
                        _ => {}
                    }
                } else if let Some(f) = res.as_mut() {
                    match name {
                        "data" => {
                            text.retain(|c| !c.is_ascii_whitespace());
                            f.data = base64::engine::general_purpose::STANDARD.decode(&text).unwrap_or_default();
                        }
                        "mime" => f.mime = text.trim().to_ascii_lowercase(),
                        "file-name" => f.name = text.trim().to_string(),
                        "resource" => {
                            if let Some(f) = res.take() {
                                w.attach(n, f)?;
                            }
                        }
                        _ => {}
                    }
                } else {
                    let v = text.trim();
                    match name {
                        "title" => n.title = v.to_string(),
                        "content" => n.content = std::mem::take(&mut text),
                        "created" => n.created = when(v).map(crate::iso_from_ms),
                        "updated" => n.updated = when(v).map(crate::iso_from_ms),
                        "tag" if !v.is_empty() => n.tags.push(v.to_string()),
                        "source-url" => n.url = v.to_string(),
                        "reminder-time" => n.reminder = when(v),
                        "reminder-done-time" => n.reminder_done = true,
                        "note" => {
                            if let Some(n) = note.take() {
                                w.write(n)?;
                                progress.step();
                            }
                        }
                        _ => {}
                    }
                }
                text.clear();
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            // A file cut short (a full disk, a download that stopped): what came before is good.
            Err(e) => {
                folio_log::warn("evernote: file not read to its end", &[("at", r.buffer_position().into()), ("error", folio_log::text(&e.to_string()))]);
                w.skipped.add(&tr!("store-import-note-evernote-cut"), None);
                break;
            }
        }
    }
    if !seen_root {
        bail!("{}", tr!("store-import-err-evernote-not"));
    }
    if note.is_some() {
        w.skipped.add(&tr!("store-import-note-evernote-cut"), None);
    }
    w.links()?;
    Ok(w.count)
}

fn entity(name: &str) -> String {
    if let Some(n) = name.strip_prefix('#') {
        let c = match n.strip_prefix(['x', 'X']) {
            Some(h) => u32::from_str_radix(h, 16).ok(),
            None => n.parse().ok(),
        };
        return c.and_then(char::from_u32).map(String::from).unwrap_or_default();
    }
    quick_xml::escape::resolve_html5_entity(name).map(str::to_string).unwrap_or_else(|| format!("&{name};"))
}

struct Writer<'a> {
    dir: &'a Path,
    limits: &'a Limits,
    notes: &'a mut Tally,
    skipped: &'a mut Tally,
    count: usize,
    files: usize,
    /// The file of each title; none when several notes have it.
    titles: HashMap<String, Option<String>>,
    /// The notes with links to others.
    linked: Vec<PathBuf>,
}

/// A link to a note, until every title is known.
const TO_NOTE: &str = "folio-evernote:";

fn title_key(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

impl Writer<'_> {
    fn attach(&mut self, n: &mut Note, f: Incoming) -> Result<()> {
        let name = if f.name.is_empty() { tr!("store-import-evernote-file") } else { f.name.clone() };
        if f.data.is_empty() {
            self.skipped.add(&tr!("store-import-note-attachments-unreadable"), Some(&name));
            return Ok(());
        }
        if f.data.len() as u64 > self.limits.max_file_bytes {
            self.skipped.add(&tr!("store-import-note-attachments-too-big"), Some(&name));
            return Ok(());
        }
        let hash = Md5::digest(&f.data).iter().map(|b| format!("{b:02x}")).collect::<String>();
        // The same file twice in a note is one.
        if n.files.iter().any(|x| x.hash == hash) {
            return Ok(());
        }
        let name = if split_ext(&name).1.is_empty() { format!("{name}{}", extension(&f.mime)) } else { name };
        self.files += 1;
        if self.files + self.count > self.limits.max_files {
            bail!("{}", tr!("store-import-err-evernote-many", max = self.limits.max_files));
        }
        let folder = self.dir.join("_adjuntos").join(self.files.to_string());
        fs::create_dir_all(&folder)?;
        let name = link_safe_name(&name);
        fs::write(folder.join(&name), &f.data)?;
        n.files.push(Attached { hash, path: format!("_adjuntos/{}/{name}", self.files), mime: f.mime, used: false });
        Ok(())
    }

    fn write(&mut self, mut n: Note) -> Result<()> {
        self.count += 1;
        if self.files + self.count > self.limits.max_files {
            bail!("{}", tr!("store-import-err-evernote-many", max = self.limits.max_files));
        }
        let title = if n.title.is_empty() { tr!("common-untitled") } else { n.title.clone() };
        let file = format!("n{:06}.md", self.count);
        self.titles.entry(title_key(&title)).and_modify(|f| *f = None).or_insert_with(|| Some(file.clone()));

        let (nodes, whole) = tree(&n.content);
        if !whole {
            self.skipped.add(&tr!("store-import-note-evernote-text"), Some(&title));
        }
        let mut b = Body { out: String::new(), line: Vec::new(), todo: None, note: &mut n, linked: false, lost: Tally::default(), title: &title };
        b.reminder();
        b.walk(&nodes, &Ctx::default());
        b.flush(&Ctx::default());
        b.rest();
        let (body, linked, lost) = (b.out, b.linked, b.lost);
        self.notes.merge(lost);

        let mut fm = format!("---\ntitle: {}\norder: {}\n", Value::String(title.clone()), self.count);
        for (k, v) in [("created", &n.created), ("updated", &n.updated)] {
            if let Some(v) = v {
                fm.push_str(&format!("{k}: {}\n", Value::String(v.clone())));
            }
        }
        if !n.tags.is_empty() {
            fm.push_str(&format!("tags: {}\n", Value::from(n.tags.clone())));
        }
        if n.url.starts_with("http://") || n.url.starts_with("https://") {
            let p = json!({"properties": [{"id": "evernote-url", "name": tr!("store-import-evernote-source"), "type": "url", "value": n.url}]});
            fm.push_str(&format!("folio: {p}\n"));
        }
        let at = self.dir.join(&file);
        fs::write(&at, format!("{fm}---\n\n{body}"))?;
        if linked {
            self.linked.push(at);
        }
        Ok(())
    }

    /// The links between notes, now that every title is known.
    fn links(&mut self) -> Result<()> {
        for at in &self.linked {
            let text = fs::read_to_string(at)?;
            let mut out = String::with_capacity(text.len());
            let mut rest = text.as_str();
            while let Some(i) = rest.find(TO_NOTE) {
                out.push_str(&rest[..i]);
                let after = &rest[i + TO_NOTE.len()..];
                let end = after.find(';').unwrap_or(after.len());
                let (title, address) = after[..end].split_once('|').unwrap_or((&after[..end], ""));
                match self.titles.get(&crate::names::decode_percent(title)) {
                    Some(Some(f)) => out.push_str(f),
                    // (it still opens the note in Evernote)
                    _ => {
                        out.push_str(address);
                        self.notes.add(&tr!("store-import-note-evernote-links"), None);
                    }
                }
                rest = &after[(end + 1).min(after.len())..];
            }
            out.push_str(rest);
            fs::write(at, out)?;
        }
        Ok(())
    }
}

// ------------------------------------------------------------------ a note's text

enum Node {
    Text(String),
    Elem { name: String, attrs: Vec<(String, String)>, kids: Vec<Node> },
}

/// Deeper than this is not a note anybody wrote.
const DEEP: usize = 200;

/// The note's XML, and whether it was read to its end.
fn tree(xml: &str) -> (Vec<Node>, bool) {
    let mut r = Reader::from_str(xml);
    r.config_mut().check_end_names = false;
    let mut open: Vec<(String, Vec<(String, String)>, Vec<Node>)> = vec![(String::new(), Vec::new(), Vec::new())];
    let head = |e: &BytesStart| {
        let name = e.local_name().as_ref().to_ascii_lowercase();
        let attrs = e
            .attributes()
            .with_checks(false)
            .flatten()
            .map(|a| (a.key.as_ref().to_ascii_lowercase(), quick_xml::escape::unescape_with(&a.value, quick_xml::escape::resolve_html5_entity).map(|v| v.into_owned()).unwrap_or_else(|_| a.value.to_string())))
            .collect();
        (name, attrs)
    };
    let close = |open: &mut Vec<(String, Vec<(String, String)>, Vec<Node>)>| {
        if open.len() > 1
            && let Some((name, attrs, kids)) = open.pop()
            && let Some(up) = open.last_mut()
        {
            up.2.push(Node::Elem { name, attrs, kids });
        }
    };
    let text = |open: &mut Vec<(String, Vec<(String, String)>, Vec<Node>)>, s: &str| {
        let Some(up) = open.last_mut() else { return };
        match up.2.last_mut() {
            Some(Node::Text(t)) => t.push_str(s),
            _ => up.2.push(Node::Text(s.to_string())),
        }
    };
    let mut whole = true;
    // Elements past the limit: what they hold goes in the last one that fits.
    let mut over = 0;
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => {
                if open.len() > DEEP {
                    over += 1;
                    continue;
                }
                let (name, attrs) = head(&e);
                open.push((name, attrs, Vec::new()));
            }
            Ok(Event::Empty(e)) => {
                let (name, attrs) = head(&e);
                if let Some(up) = open.last_mut() {
                    up.2.push(Node::Elem { name, attrs, kids: Vec::new() });
                }
            }
            Ok(Event::End(_)) if over > 0 => over -= 1,
            Ok(Event::End(_)) => close(&mut open),
            Ok(Event::Text(t)) => text(&mut open, &t),
            Ok(Event::CData(t)) => text(&mut open, &t),
            Ok(Event::GeneralRef(e)) => text(&mut open, &entity(&e)),
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => {
                whole = false;
                break;
            }
        }
    }
    while open.len() > 1 {
        close(&mut open);
    }
    (open.pop().map(|o| o.2).unwrap_or_default(), whole)
}

/// The value of a property of a `style`.
fn css<'a>(attrs: &'a [(String, String)], prop: &str) -> Option<&'a str> {
    let style = attr(attrs, "style")?;
    style.split(';').filter_map(|p| p.split_once(':')).find(|(k, _)| k.trim().eq_ignore_ascii_case(prop)).map(|(_, v)| v.trim())
}

/// One of Evernote's own properties: `--en-name`, `-en-name` or `-evernote-name`, as each version wrote them.
fn own<'a>(attrs: &'a [(String, String)], prop: &str) -> Option<&'a str> {
    ["--en-", "-en-", "-evernote-"].iter().find_map(|p| css(attrs, &format!("{p}{prop}")))
}

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

#[derive(Clone, Default)]
struct Ctx {
    marks: Marks,
    link: Option<String>,
    /// The kind of block lines are here (nothing: a paragraph).
    kind: Option<&'static str>,
    checked: Option<bool>,
    depth: u32,
    /// Inside a list: how deep its items are.
    list: Option<u32>,
}

struct Body<'a> {
    out: String,
    /// The line being read.
    line: Vec<Span>,
    /// The checkbox of the line (`<en-todo/>`).
    todo: Option<bool>,
    note: &'a mut Note,
    linked: bool,
    lost: Tally,
    title: &'a str,
}

const BLOCKS: [&str; 19] = ["div", "p", "center", "address", "dl", "dt", "dd", "en-note", "body", "section", "article", "header", "footer", "main", "figure", "figcaption", "caption", "form", "fieldset"];

impl Body<'_> {
    fn block(&mut self, kind: &str, text: &str, depth: u32, checked: Option<bool>, extra: Map<String, Value>) {
        let mut o = Map::new();
        o.insert("type".into(), json!(kind));
        o.insert("text".into(), json!(text));
        if depth > 0 {
            o.insert("depth".into(), json!(depth.min(8)));
        }
        if let Some(c) = checked {
            o.insert("checked".into(), json!(c));
        }
        if !extra.is_empty() {
            o.insert("extra".into(), Value::Object(extra));
        }
        // `-->` cannot appear inside a comment: JSON escapes keep it out.
        let json = Value::Object(o).to_string().replace("-->", "--\\u003e");
        self.out.push_str(&format!("{}{json} /-->\n\n", crate::mdin::MARK_BLOCK));
    }

    /// Ends the line. Whether there was one.
    fn flush(&mut self, ctx: &Ctx) -> bool {
        let mut line = std::mem::take(&mut self.line);
        let todo = self.todo.take();
        if let Some(s) = line.first_mut() {
            s.text = s.text.trim_start().to_string();
        }
        if let Some(s) = line.last_mut() {
            s.text = s.text.trim_end().to_string();
        }
        line.retain(|s| !s.text.is_empty());
        if line.iter().all(|s| s.text.trim().is_empty()) && todo.is_none() {
            return false;
        }
        // (a heading is bold already)
        if matches!(ctx.kind, Some("h1" | "h2" | "h3")) && line.iter().all(|s| s.marks.bold || s.text.trim().is_empty()) {
            line.iter_mut().for_each(|s| s.marks.bold = false);
        }
        let (kind, checked) = match (todo, ctx.kind) {
            (Some(c), _) => ("todo", Some(c)),
            (None, Some(k)) => (k, ctx.checked),
            (None, None) => ("paragraph", None),
        };
        let text = crate::inline::to_folio(&line);
        self.block(kind, &text, ctx.depth, checked, Map::new());
        true
    }

    fn push(&mut self, text: &str, ctx: &Ctx) {
        // White space as a browser shows it; Evernote writes the spaces that count as `&nbsp;`.
        let mut s = String::with_capacity(text.len());
        let mut gap = self.line.last().is_none_or(|l| l.text.ends_with([' ', '\n']));
        for c in text.chars() {
            if matches!(c, ' ' | '\t' | '\n' | '\r') {
                if !gap {
                    s.push(' ');
                }
                gap = true;
            } else {
                s.push(if c == '\u{a0}' { ' ' } else { c });
                gap = false;
            }
        }
        self.add(&s, ctx);
    }

    fn add(&mut self, s: &str, ctx: &Ctx) {
        if s.is_empty() {
            return;
        }
        match self.line.last_mut() {
            Some(l) if l.marks == ctx.marks && l.link == ctx.link => l.text.push_str(s),
            _ => self.line.push(Span { text: s.to_string(), marks: ctx.marks, link: ctx.link.clone() }),
        }
    }

    fn walk(&mut self, nodes: &[Node], ctx: &Ctx) {
        for n in nodes {
            match n {
                Node::Text(t) => self.push(t, ctx),
                Node::Elem { name, attrs, kids } => self.elem(name, attrs, kids, ctx),
            }
        }
    }

    /// `kids` in lines of their own, of `ctx`'s kind.
    fn lines(&mut self, kids: &[Node], outer: &Ctx, ctx: &Ctx) {
        self.flush(outer);
        self.walk(kids, ctx);
        self.flush(ctx);
    }

    fn elem(&mut self, name: &str, attrs: &[(String, String)], kids: &[Node], ctx: &Ctx) {
        let mut c = ctx.clone();
        // What a style says of the letters.
        if let Some(w) = css(attrs, "font-weight") {
            c.marks.bold = w.eq_ignore_ascii_case("bold") || w.parse::<u32>().is_ok_and(|w| w >= 600);
        }
        if css(attrs, "font-style").is_some_and(|s| s.eq_ignore_ascii_case("italic")) {
            c.marks.italic = true;
        }
        if let Some(d) = css(attrs, "text-decoration").or_else(|| css(attrs, "text-decoration-line")) {
            c.marks.underline |= d.contains("underline");
            c.marks.strike |= d.contains("line-through");
        }
        if let Some(h) = own(attrs, "highlight") {
            c.marks.highlight = Some(Highlight::from_name(h));
        }
        if let Some((r, g, b)) = css(attrs, "color").or_else(|| attr(attrs, "color")).and_then(colour) {
            let own = r.max(g).max(b) - r.min(g).min(b) > 24;
            c.marks.ink = own.then(|| Ink::nearest(r as u8, g as u8, b as u8)).flatten();
        }
        match name {
            "b" | "strong" => c.marks.bold = true,
            "i" | "em" | "cite" | "dfn" | "var" => c.marks.italic = true,
            "u" | "ins" => c.marks.underline = true,
            "s" | "strike" | "del" => c.marks.strike = true,
            "code" | "tt" | "kbd" | "samp" => c.marks.code = true,
            _ => {}
        }
        // (a link is underlined already)
        c.marks.underline &= ctx.link.is_none();
        match name {
            "br" => {
                if let Some(l) = self.line.last_mut().filter(|l| l.text.ends_with(' ')) {
                    l.text.pop();
                }
                self.add("\n", ctx);
            }
            "a" => {
                let to = attr(attrs, "href").unwrap_or("").trim();
                let low = to.to_ascii_lowercase();
                if to_note(&low) {
                    let mut t = String::new();
                    words(kids, &mut t);
                    c.link = Some(format!("{TO_NOTE}{}|{};", encode_path(&title_key(&t)), to.replace([';', '(', ')', ' '], "")));
                    self.linked = true;
                } else if ["http://", "https://", "mailto:", "tel:"].iter().any(|s| low.starts_with(s)) {
                    c.link = Some(to.to_string());
                }
                c.marks.underline = false;
                self.walk(kids, &c);
            }
            "en-todo" => {
                if self.todo.is_some() || self.line.iter().any(|s| !s.text.trim().is_empty()) {
                    self.flush(ctx);
                }
                self.todo = Some(attr(attrs, "checked").is_some_and(|v| v.eq_ignore_ascii_case("true")));
                self.walk(kids, ctx);
            }
            "en-media" => {
                let hash = attr(attrs, "hash").unwrap_or("").to_ascii_lowercase();
                self.flush(ctx);
                match self.note.files.iter().position(|f| f.hash == hash) {
                    Some(i) => self.media(i, ctx.depth, attr(attrs, "alt")),
                    None => self.lost.add(&tr!("store-import-note-evernote-missing"), Some(self.title)),
                }
            }
            "img" => {
                let src = attr(attrs, "src").unwrap_or("").trim();
                if src.starts_with("http://") || src.starts_with("https://") {
                    self.flush(ctx);
                    self.block("image", src, ctx.depth, None, Map::new());
                }
            }
            "en-crypt" => {
                self.flush(ctx);
                let hint = attr(attrs, "hint").map(str::trim).filter(|h| !h.is_empty());
                let text = match hint {
                    Some(h) => tr!("store-import-evernote-secret-hint", hint = h),
                    None => tr!("store-import-evernote-secret"),
                };
                let mut extra = Map::new();
                extra.insert("icon".into(), json!("🔒"));
                self.block("callout", &crate::inline::to_folio(&[Span { text, marks: Marks::default(), link: None }]), ctx.depth, None, extra);
                self.lost.add(&tr!("store-import-note-evernote-secret"), Some(self.title));
            }
            "hr" => {
                self.flush(ctx);
                self.block("divider", "", ctx.depth, None, Map::new());
            }
            "pre" => self.code(attrs, kids, ctx),
            "div" if own(attrs, "codeblock") == Some("true") => self.code(attrs, kids, ctx),
            "div" if own(attrs, "task-group") == Some("true") => {
                self.flush(ctx);
                let id = own(attrs, "id").unwrap_or("").to_string();
                self.tasks(Some(&id), ctx.depth);
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                c.kind = Some(match name {
                    "h1" => "h1",
                    "h2" => "h2",
                    _ => "h3",
                });
                self.lines(kids, ctx, &c);
            }
            "blockquote" => {
                c.kind = c.kind.or(Some("quote"));
                self.lines(kids, ctx, &c);
            }
            "ul" | "ol" => {
                self.flush(ctx);
                let depth = ctx.list.map_or(ctx.depth, |d| d + 1);
                let todo = own(attrs, "todo") == Some("true");
                for k in kids {
                    let Node::Elem { name: n, attrs: a, kids: inner } = k else { continue };
                    let mut item = Ctx { list: Some(depth), depth, kind: None, checked: None, ..c.clone() };
                    if n != "li" {
                        // (a list directly in a list: under the item before it)
                        self.elem(n, a, inner, &item);
                        self.flush(&item);
                        continue;
                    }
                    item.kind = Some(if todo { "todo" } else if name == "ol" { "numbered" } else { "bullet" });
                    item.checked = todo.then(|| own(a, "checked") == Some("true"));
                    self.item(inner, &item);
                }
            }
            "li" => self.item(kids, &Ctx { kind: Some("bullet"), ..c }),
            "table" => self.table(kids, &c),
            "style" | "script" | "title" | "head" | "map" => {}
            n if BLOCKS.contains(&n) => self.lines(kids, ctx, &c),
            _ => self.walk(kids, &c),
        }
    }

    /// A list item: its first line is the item, the rest goes one level in.
    fn item(&mut self, kids: &[Node], ctx: &Ctx) {
        let from = self.out.len();
        let inside = Ctx { kind: None, checked: None, depth: ctx.depth + 1, ..ctx.clone() };
        for k in kids {
            let first = self.out.len() == from;
            match k {
                Node::Text(t) => self.push(t, if first { ctx } else { &inside }),
                Node::Elem { name, attrs, kids } => {
                    // A list inside belongs to this item, also when it has no text before.
                    if matches!(name.as_str(), "ul" | "ol") && !self.flush(if first { ctx } else { &inside }) && first {
                        self.block(ctx.kind.unwrap_or("bullet"), "", ctx.depth, ctx.checked, Map::new());
                    }
                    self.elem(name, attrs, kids, if self.out.len() == from { ctx } else { &inside });
                }
            }
        }
        let first = self.out.len() == from;
        self.flush(if first { ctx } else { &inside });
    }

    fn code(&mut self, attrs: &[(String, String)], kids: &[Node], ctx: &Ctx) {
        self.flush(ctx);
        let mut text = String::new();
        code_lines(kids, &mut text);
        let mut extra = Map::new();
        let low = own(attrs, "syntaxLanguage").unwrap_or("").to_ascii_lowercase();
        extra.insert("codeLanguage".into(), json!(crate::mdin::code_language(&low).unwrap_or("plaintext")));
        self.block("code", text.trim_matches('\n'), ctx.depth, None, extra);
    }

    fn table(&mut self, kids: &[Node], ctx: &Ctx) {
        self.flush(ctx);
        let mut rows: Vec<Vec<&[Node]>> = Vec::new();
        cells(kids, &mut rows);
        // A table that only gives shape to a clipped page is not one.
        if rows.iter().all(|r| r.len() < 2) {
            let plain = Ctx { kind: None, checked: None, ..ctx.clone() };
            for c in rows.into_iter().flatten() {
                self.lines(c, &plain, &plain);
            }
            return;
        }
        let before = std::mem::take(&mut self.out);
        let mut after = Vec::new();
        let mut table: Vec<Vec<String>> = Vec::new();
        for r in rows {
            let mut line = Vec::new();
            for c in r {
                // Read apart: its text goes in the cell; what a cell cannot hold, below the table.
                self.lines(c, &Ctx::default(), &Ctx { marks: ctx.marks, ..Ctx::default() });
                let mut texts: Vec<String> = Vec::new();
                for m in std::mem::take(&mut self.out).split("\n\n").filter(|m| !m.is_empty()) {
                    let json = m.trim_start_matches(crate::mdin::MARK_BLOCK).trim_end_matches("/-->");
                    let v: Value = serde_json::from_str(json.trim()).unwrap_or_default();
                    let text = v["text"].as_str().unwrap_or("");
                    match v["type"].as_str().unwrap_or("") {
                        "image" | "file" | "audio" | "video" | "table" | "task" => after.push(m.to_string()),
                        "divider" => {}
                        "todo" => texts.push(format!("{} {text}", if v["checked"] == json!(true) { "☑" } else { "☐" })),
                        _ => texts.push(text.to_string()),
                    }
                }
                line.push(texts.join("\n"));
            }
            table.push(line);
        }
        self.out = before;
        self.block("table", &crate::table::encode(&table), ctx.depth, None, Map::new());
        if !after.is_empty() {
            self.lost.add(&tr!("store-import-note-evernote-cells"), Some(self.title));
        }
        for m in after {
            self.out.push_str(&m);
            self.out.push_str("\n\n");
        }
    }

    fn media(&mut self, i: usize, depth: u32, alt: Option<&str>) {
        let f = &mut self.note.files[i];
        f.used = true;
        let kind = match f.mime.split('/').next() {
            Some("image") if f.mime != "image/svg+xml" => "image",
            Some("audio") => "audio",
            Some("video") => "video",
            _ => "file",
        };
        let path = f.path.clone();
        let mut extra = Map::new();
        if let Some(a) = alt.map(str::trim).filter(|a| !a.is_empty() && kind == "image") {
            extra.insert("alt".into(), json!(a));
        }
        self.block(kind, &path, depth, None, extra);
    }

    /// The tasks of a group, in their order (all that are left, without one).
    fn tasks(&mut self, group: Option<&str>, depth: u32) {
        let (mut mine, left): (Vec<Task>, Vec<Task>) = std::mem::take(&mut self.note.tasks).into_iter().partition(|t| group.is_none_or(|g| t.group == g));
        self.note.tasks = left;
        mine.sort_by(|a, b| a.sort.cmp(&b.sort));
        for t in mine {
            let mut o = Map::new();
            o.insert("v".into(), json!(4));
            o.insert("title".into(), json!(t.title));
            o.insert("status".into(), json!(if t.done { "done" } else { "todo" }));
            if t.flag {
                o.insert("priority".into(), json!("high"));
            }
            if let Some(due) = t.due {
                o.insert("dueDate".into(), json!(stamp(due, &t.zone, t.day_only)));
                if !t.repeat.is_empty() {
                    o.insert("recurringRule".into(), json!(t.repeat));
                }
                if t.reminder {
                    o.insert("reminderEnabled".into(), json!(true));
                }
            }
            self.block("task", &Value::Object(o).to_string(), depth, None, Map::new());
        }
    }

    /// The reminder of a note is a task of its own, called as the note.
    fn reminder(&mut self) {
        let Some(at) = self.note.reminder else { return };
        let o = json!({"v": 4, "title": self.title, "status": if self.note.reminder_done { "done" } else { "todo" }, "dueDate": stamp(at, "", false), "reminderEnabled": true});
        self.block("task", &o.to_string(), 0, None, Map::new());
        self.lost.add(&tr!("store-import-note-evernote-reminders"), Some(self.title));
    }

    /// Tasks and files the text does not place.
    fn rest(&mut self) {
        self.tasks(None, 0);
        for i in 0..self.note.files.len() {
            if !self.note.files[i].used {
                self.media(i, 0, None);
            }
        }
    }
}

/// An instant as a task's date.
pub(crate) fn stamp(ms: i64, zone: &str, day_only: bool) -> String {
    let w = local(ms, zone);
    let day = folio_core::calendar::date::iso(w.day);
    if day_only { day } else { format!("{day}T{:02}:{:02}", w.min / 60, w.min % 60) }
}

/// A piece of simple XHTML (Google Keep's formatted text) as the importer reads it: block after block.
pub(crate) fn html_markers(html: &str) -> String {
    let (nodes, _) = tree(&html.replace("<br>", "<br/>"));
    let mut n = Note::default();
    let mut b = Body { out: String::new(), line: Vec::new(), todo: None, note: &mut n, linked: false, lost: Tally::default(), title: "" };
    b.walk(&nodes, &Ctx::default());
    b.flush(&Ctx::default());
    b.out
}

/// A link of Evernote to a note, in the app or on its web.
fn to_note(low: &str) -> bool {
    low.starts_with("evernote:///view/") || ["https://www.evernote.com/", "https://evernote.com/", "https://share.evernote.com/"].iter().any(|h| low.strip_prefix(h).is_some_and(|p| p.starts_with("shard/") && p.contains("/nl/")))
}

fn words(nodes: &[Node], out: &mut String) {
    for n in nodes {
        match n {
            Node::Text(t) => out.push_str(&t.replace('\u{a0}', " ")),
            Node::Elem { kids, .. } => words(kids, out),
        }
    }
}

fn code_lines(nodes: &[Node], out: &mut String) {
    for n in nodes {
        match n {
            Node::Text(t) => out.push_str(&t.replace('\u{a0}', " ")),
            Node::Elem { name, kids, .. } if name == "div" || name == "p" => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                let from = out.len();
                code_lines(kids, out);
                // (an empty line is `<div><br/></div>`)
                if !(out.len() > from && out.ends_with('\n')) {
                    out.push('\n');
                }
            }
            Node::Elem { name, .. } if name == "br" => out.push('\n'),
            Node::Elem { kids, .. } => code_lines(kids, out),
        }
    }
}

/// The cells of a table, by row (not those of a table inside).
fn cells<'a>(nodes: &'a [Node], rows: &mut Vec<Vec<&'a [Node]>>) {
    for n in nodes {
        let Node::Elem { name, kids, .. } = n else { continue };
        match name.as_str() {
            "tr" => {
                rows.push(Vec::new());
                cells(kids, rows);
            }
            "td" | "th" => match rows.last_mut() {
                Some(r) => r.push(kids),
                None => rows.push(vec![kids]),
            },
            "table" | "colgroup" | "col" | "caption" => {}
            _ => cells(kids, rows),
        }
    }
}

/// `rgb(1, 2, 3)` or `#010203`.
fn colour(v: &str) -> Option<(i32, i32, i32)> {
    let v = v.trim();
    if let Some(h) = v.strip_prefix('#') {
        let n = |i: usize| i32::from_str_radix(h.get(i..i + 2)?, 16).ok();
        return Some((n(0)?, n(2)?, n(4)?));
    }
    let inner = v.split_once('(')?.1;
    let mut p = inner.split([',', ')', ' ']).filter(|s| !s.is_empty()).map(|s| s.parse::<i32>().ok());
    Some((p.next()??.clamp(0, 255), p.next()??.clamp(0, 255), p.next()??.clamp(0, 255)))
}

fn extension(mime: &str) -> &'static str {
    match mime {
        "image/png" => ".png",
        "image/jpeg" => ".jpg",
        "image/gif" => ".gif",
        "image/webp" => ".webp",
        "image/svg+xml" => ".svg",
        "audio/wav" | "audio/x-wav" => ".wav",
        "audio/mpeg" => ".mp3",
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" => ".m4a",
        "audio/amr" => ".amr",
        "video/mp4" => ".mp4",
        "application/pdf" => ".pdf",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (kind, text, depth, checked) of what a note's text becomes.
    fn read(enml: &str) -> Vec<(String, String, u64, Value)> {
        let (nodes, whole) = tree(&format!("<?xml version=\"1.0\"?><!DOCTYPE en-note SYSTEM \"http://xml.evernote.com/pub/enml2.dtd\"><en-note>{enml}</en-note>"));
        assert!(whole);
        let mut n = Note::default();
        let mut b = Body { out: String::new(), line: Vec::new(), todo: None, note: &mut n, linked: false, lost: Tally::default(), title: "x" };
        b.walk(&nodes, &Ctx::default());
        b.out
            .split("\n\n")
            .filter(|m| !m.is_empty())
            .map(|m| serde_json::from_str::<Value>(m.trim_start_matches(crate::mdin::MARK_BLOCK).trim_end_matches("/-->").trim()).unwrap())
            .map(|v| (v["type"].as_str().unwrap().into(), v["text"].as_str().unwrap().into(), v["depth"].as_u64().unwrap_or(0), v["checked"].clone()))
            .collect()
    }

    fn short(enml: &str) -> Vec<String> {
        read(enml).into_iter().map(|(k, t, d, c)| format!("{}{k}{}: {t}", ">".repeat(d as usize), c.as_bool().map_or("", |c| if c { "+" } else { "-" }))).collect()
    }

    #[test]
    fn lines_and_letters() {
        assert_eq!(
            short("<div>Uno&nbsp;<b>dos</b> <i>tres</i>\n  cuatro</div><div><br/></div>suelto<br/>otra<div>a &lt; b &amp; ñ</div><h1><b>T</b></h1><hr/><blockquote><div>cita</div></blockquote>"),
            ["paragraph: Uno **dos** *tres* cuatro", "paragraph: suelto\notra", "paragraph: a < b & ñ", "h1: T", "divider: ", "quote: cita"]
        );
        assert_eq!(short(r#"<div><span style="font-weight: bold;">n</span> <span style="--en-highlight:green;background-color: #adffcb;">v</span> <a href="https://a.es"><u>w</u></a> <a href="javascript:x">j</a></div>"#), ["paragraph: **n** =={green}v== [w](https://a.es) j"]);
        assert_eq!(short(r#"<div><span style="color: rgb(224, 62, 62);">r</span> <span style="color:rgb(20,20,20)">n</span> <font color="\#1A73E8">a</font></div>"#.replace('\\', "").as_str()), ["paragraph: ~={red}r=~ n ~={blue}a=~"]);
    }

    #[test]
    fn lists_and_checkboxes() {
        assert_eq!(
            short(r#"<ul><li><div>a</div></li><ul><li><div>b</div></li></ul><li>c<ol><li>d</li></ol></li></ul><ul style="--en-todo:true;"><li style="--en-checked:true;"><div>hecho</div></li><li style="--en-checked:false;"><div>falta</div><div>más</div></li></ul><div><en-todo checked="true"/>viejo</div><div><en-todo/>uno <en-todo/>dos</div>"#),
            ["bullet: a", ">bullet: b", "bullet: c", ">numbered: d", "todo+: hecho", "todo-: falta", ">paragraph: más", "todo+: viejo", "todo-: uno", "todo-: dos"]
        );
    }

    #[test]
    fn code_and_tables() {
        assert_eq!(short(r#"<div style="box-sizing: border-box; -en-codeblock: true;"><div>if a {</div><div>&nbsp;&nbsp;b --&gt; c</div><div><br/></div><div>}</div></div><pre>x
 y</pre>"#), ["code: if a {\n  b --> c\n\n}", "code: x\n y"]);
        let t = read("<table><colgroup><col/></colgroup><tbody><tr><td><div>A</div></td><td><b>B</b></td></tr><tr><td><div>1</div><div>2</div></td><td><ul><li>x</li></ul></td></tr></tbody></table>");
        assert_eq!(t.len(), 1);
        assert_eq!(crate::table::parse(&t[0].1), [["A", "**B**"], ["1\n2", "x"]]);
        assert_eq!(short("<table><tr><td><h2>Web</h2><div>texto</div></td></tr></table>"), ["h2: Web", "paragraph: texto"]);
    }

    #[test]
    fn broken_or_endless_text_is_read_as_far_as_it_goes() {
        let (n, whole) = tree("<en-note><div>uno</div><div>dos");
        let mut t = String::new();
        words(&n, &mut t);
        assert_eq!((t.as_str(), whole), ("unodos", true));
        let deep = format!("{}x{}", "<div>".repeat(5000), "</div>".repeat(5000));
        let (n, _) = tree(&deep);
        let mut t = String::new();
        words(&n, &mut t);
        assert_eq!(t, "x");
    }

    #[test]
    fn hours_of_a_place() {
        let ms = when("20260701T083000Z").unwrap();
        assert_eq!(stamp(ms, "Europe/Madrid", false), "2026-07-01T10:30");
        assert_eq!(stamp(when("20260114T230000Z").unwrap(), "Europe/Madrid", true), "2026-01-15");
        assert_eq!(when("20261301T000000Z"), None);
        assert_eq!(when(""), None);
    }
}
