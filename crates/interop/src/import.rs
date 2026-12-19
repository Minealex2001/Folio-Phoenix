//! Import Markdown files, folders (an Obsidian vault, a Folio export) and ZIPs (including Notion's
//! "Markdown & CSV" export) as new pages.
//!
//! Two steps: [`prepare`] reads and parses everything without touching the notebook (ZIPs are
//! extracted to a temporary folder that is removed afterwards); [`commit`] copies the referenced
//! files into the notebook's attachments and inserts every page in ONE transaction, so a failure
//! or a cancel leaves no page behind. (Attachment blobs copied before a cancel stay unreferenced
//! until the store's garbage collection removes them.)
//!
//! Imported content is untrusted: links are only followed inside the import folder (no `..`
//! escapes, no absolute paths, no symbolic links), nothing is fetched from the network (remote
//! pictures stay as links), unsafe link schemes are dropped, raw HTML is kept as text.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use folio_core::Block;
use folio_store::{NewPage, Store};
use serde_json::{Map, Value};

use crate::mdin::{Resolver, Target};
use crate::names::decode_percent;
use crate::zipx::component;
use crate::{Progress, Tally, frontmatter};

#[derive(Debug, Clone)]
pub struct Limits {
    /// Files in a ZIP (all levels) or a folder.
    pub max_files: usize,
    /// Bytes decompressed from ZIPs, in total.
    pub max_total_bytes: u64,
    /// One file (attachment or ZIP entry).
    pub max_file_bytes: u64,
    /// One Markdown or CSV file.
    pub max_text_bytes: u64,
    /// Folder depth.
    pub max_depth: usize,
    /// ZIPs inside ZIPs (1 = no nesting).
    pub max_zip_nesting: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_files: 100_000,
            max_total_bytes: 20 * 1024 * 1024 * 1024,
            max_file_bytes: 4 * 1024 * 1024 * 1024,
            max_text_bytes: 32 * 1024 * 1024,
            max_depth: 48,
            max_zip_nesting: 2,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ImportOptions {
    /// Files (`.md`, `.markdown`, `.txt`, `.csv`, `.zip`) and folders.
    pub sources: Vec<PathBuf>,
    /// Put everything under one new page with this title (import into an existing notebook).
    pub wrapper_title: Option<String>,
    /// Parent of the new pages (an existing page), or the root.
    pub parent: Option<String>,
    pub limits: Limits,
    /// Where ZIPs are extracted (a new subfolder is made and removed). Default: the system temp.
    pub temp_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub struct ImportReport {
    pub pages: usize,
    pub blocks: usize,
    pub attachments: usize,
    /// Notion databases imported as a page with a table.
    pub databases: usize,
    pub notion: bool,
    /// Pages read from OneNote (see `onenote`).
    pub onenote: usize,
    /// The page to open afterwards (the wrapper, or the first imported page).
    pub first_page: Option<String>,
    pub approximations: Tally,
    pub skipped: Tally,
    pub elapsed: Duration,
}

/// Parsed and ready to insert.
pub struct Prepared {
    pages: Vec<NewPage>,
    /// Files to copy, by placeholder number.
    assets: Vec<PathBuf>,
    report: ImportReport,
    _temp: Option<TempDir>,
    _onenote: crate::onenote::Converted,
    t0: Instant,
}

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const PENDING: &str = "folio-pending-asset:";

// ------------------------------------------------------------------ scanning

#[derive(Clone, Copy, PartialEq, Eq)]
enum FileKind {
    Md,
    Csv,
    Other,
}

fn kind_of(name: &str) -> FileKind {
    let l = name.to_ascii_lowercase();
    if l.ends_with(".md") || l.ends_with(".markdown") || l.ends_with(".txt") {
        FileKind::Md
    } else if l.ends_with(".csv") {
        FileKind::Csv
    } else {
        FileKind::Other
    }
}

struct Source {
    root: PathBuf,
    root_canon: PathBuf,
    /// Relative paths (components) of the Markdown and CSV files, and of every folder.
    files: Vec<(Vec<String>, FileKind)>,
    dirs: Vec<Vec<String>>,
    /// Only these files (a single file was given) instead of the whole folder.
    single: bool,
}

fn scan(root: &Path, limits: &Limits, notes: &mut Tally) -> Result<Source> {
    let root_canon = fs::canonicalize(root)?;
    let mut src = Source { root: root.to_path_buf(), root_canon, files: Vec::new(), dirs: Vec::new(), single: false };
    let mut stack: Vec<Vec<String>> = vec![Vec::new()];
    let mut count = 0usize;
    while let Some(rel) = stack.pop() {
        if rel.len() > limits.max_depth {
            notes.add("Carpetas demasiado anidadas (no importadas)", rel.last().map(String::as_str));
            continue;
        }
        let mut dir = root.to_path_buf();
        dir.extend(&rel);
        let mut entries: Vec<_> = fs::read_dir(&dir)?.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let ft = e.file_type()?;
            if ft.is_symlink() {
                notes.add("Enlaces simbólicos no seguidos", Some(&name));
                continue;
            }
            count += 1;
            if count > limits.max_files {
                bail!("la carpeta tiene demasiados archivos (más de {})", limits.max_files);
            }
            let mut r = rel.clone();
            r.push(name.clone());
            if ft.is_dir() {
                src.dirs.push(r.clone());
                stack.push(r);
            } else if ft.is_file() {
                src.files.push((r, kind_of(&name)));
            }
        }
    }
    Ok(src)
}

/// `Title 0123456789abcdef0123456789abcdef` → `Title` (Notion's file and folder names).
fn strip_notion_id(stem: &str) -> (&str, bool) {
    let b = stem.as_bytes();
    if b.len() > 33 && b[b.len() - 33] == b' ' && b[b.len() - 32..].iter().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) {
        return (&stem[..stem.len() - 33], true);
    }
    (stem, false)
}

fn stem_of(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if i > 0 => &name[..i],
        _ => name,
    }
}

fn key(src: usize, parts: &[String]) -> String {
    format!("{src}/{}", parts.join("/").to_lowercase())
}

// ------------------------------------------------------------------ planning

enum Body {
    Md(String),
    Csv(Vec<Vec<String>>),
    Folder,
}

struct Plan {
    id: String,
    parent: Option<usize>,
    title: String,
    emoji: Option<String>,
    extra: Map<String, Value>,
    order: Option<i64>,
    src: usize,
    dir: Vec<String>,
    body: Body,
    has_fm_title: bool,
    /// A Notion file (`Title <id>.md`).
    notion: bool,
}

#[derive(Default)]
struct Index {
    by_path: HashMap<String, usize>,
    by_stem: HashMap<String, usize>,
    by_name: HashMap<String, (usize, Vec<String>)>,
    old_ids: HashMap<String, String>,
}

/// The tags of a front-matter value: a list (items as text) or a string of tags separated by
/// commas or spaces (Obsidian accepts both).
fn fm_tags(v: &Value) -> Vec<String> {
    match v {
        Value::Array(a) => a.iter().flat_map(fm_tags).collect(),
        Value::String(s) => s.split([',', ' ', '\t', '\n']).map(str::to_string).filter(|t| !t.trim().is_empty()).collect(),
        Value::Number(n) => vec![n.to_string()],
        Value::Bool(b) => vec![b.to_string()],
        _ => Vec::new(),
    }
}

/// Minimal RFC 4180 reader (quotes, doubled quotes, newlines inside quotes, BOM).
fn csv(text: &str) -> Vec<Vec<String>> {
    let t = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut q = false;
    let mut it = t.chars().peekable();
    while let Some(c) = it.next() {
        match (q, c) {
            (true, '"') if it.peek() == Some(&'"') => {
                it.next();
                cell.push('"');
            }
            (true, '"') => q = false,
            (true, c) => cell.push(c),
            (false, '"') if cell.is_empty() => q = true,
            (false, ',') => row.push(std::mem::take(&mut cell)),
            (false, '\r') => {}
            (false, '\n') => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            (false, c) => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

struct Planner<'a> {
    plans: Vec<Plan>,
    index: Index,
    limits: &'a Limits,
    report: &'a mut ImportReport,
}

impl Planner<'_> {
    fn read_text(&mut self, abs: &Path, name: &str) -> Option<String> {
        match crate::zipx::read_limited(abs, self.limits.max_text_bytes) {
            Ok(b) => Some(String::from_utf8_lossy(&b).into_owned()),
            Err(_) => {
                self.report.skipped.add("Archivos de texto demasiado grandes o ilegibles", Some(name));
                None
            }
        }
    }

    fn add_md(&mut self, s: usize, src: &Source, rel: &[String], parent: Option<usize>) -> Option<usize> {
        let name = rel.last()?.clone();
        let mut abs = src.root.clone();
        abs.extend(rel);
        let text = self.read_text(&abs, &name)?;
        let (fm, body) = frontmatter::split(&text);
        let (stem, notion) = strip_notion_id(stem_of(&name));
        self.report.notion |= notion;
        let fm_title = fm.get("title").and_then(Value::as_str).map(str::to_string);
        let mut extra = match fm.get("folio") {
            Some(Value::Object(m)) => m.clone(),
            _ => Map::new(),
        };
        if let Some(c) = fm.get("created").and_then(Value::as_str) {
            extra.insert("createdAt".into(), Value::String(c.to_string()));
        }
        if let Some(u) = fm.get("updated").and_then(Value::as_str) {
            extra.insert("updatedAt".into(), Value::String(u.to_string()));
        }
        // Tags (Obsidian's `tags`/`tag`, a list or a "a, b" / "a b" string) are the page's tags,
        // after the ones a Folio export carries in `folio`.
        let mut tags: Vec<String> = extra.get("tags").and_then(Value::as_array).map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).collect()).unwrap_or_default();
        for (k, v) in &fm {
            if k.eq_ignore_ascii_case("tags") || k.eq_ignore_ascii_case("tag") {
                tags.extend(fm_tags(v));
            }
        }
        let mut seen: Vec<String> = Vec::new();
        for t in tags {
            let t = t.trim().trim_start_matches('#').trim().to_string();
            if !t.is_empty() && !seen.contains(&t) {
                seen.push(t);
            }
        }
        if !seen.is_empty() {
            extra.insert("tags".into(), Value::Array(seen.into_iter().map(Value::String).collect()));
        }
        let other: Map<String, Value> = fm
            .iter()
            .filter(|(k, _)| !matches!(k.as_str(), "title" | "id" | "emoji" | "created" | "updated" | "order" | "folio"))
            .filter(|(k, _)| !k.eq_ignore_ascii_case("tags") && !k.eq_ignore_ascii_case("tag"))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if !other.is_empty() {
            extra.insert("frontMatter".into(), Value::Object(other));
        }
        let ix = self.plans.len();
        let id = uuid::Uuid::new_v4().to_string();
        if let Some(old) = fm.get("id").and_then(Value::as_str) {
            self.index.old_ids.insert(old.to_string(), id.clone());
        }
        self.plans.push(Plan {
            id,
            parent,
            title: fm_title.clone().unwrap_or_else(|| stem.to_string()),
            emoji: fm.get("emoji").and_then(Value::as_str).map(str::to_string),
            extra,
            order: fm.get("order").and_then(Value::as_i64),
            src: s,
            dir: rel[..rel.len() - 1].to_vec(),
            body: Body::Md(body.to_string()),
            has_fm_title: fm_title.is_some(),
            notion,
        });
        self.index.by_path.insert(key(s, rel), ix);
        self.index.by_stem.entry(stem.to_lowercase()).or_insert(ix);
        self.index.by_stem.entry(stem_of(&name).to_lowercase()).or_insert(ix);
        Some(ix)
    }

    fn add_simple(&mut self, s: usize, title: &str, dir: Vec<String>, body: Body, parent: Option<usize>) -> usize {
        let ix = self.plans.len();
        self.plans.push(Plan {
            id: uuid::Uuid::new_v4().to_string(),
            parent,
            title: title.to_string(),
            emoji: None,
            extra: Map::new(),
            order: None,
            src: s,
            dir,
            body,
            has_fm_title: true,
            notion: false,
        });
        ix
    }

    /// Pages for the folder `dir` of source `s`, under `parent`.
    fn folder(&mut self, s: usize, src: &Source, dir: &[String], parent: Option<usize>, progress: &Progress) -> Result<()> {
        progress.check()?;
        let depth = dir.len() + 1;
        let here = |p: &Vec<String>| p.len() == depth && p[..dir.len()] == *dir;
        let mds: Vec<Vec<String>> = src.files.iter().filter(|(p, k)| *k == FileKind::Md && here(p)).map(|(p, _)| p.clone()).collect();
        let csvs: Vec<Vec<String>> = src.files.iter().filter(|(p, k)| *k == FileKind::Csv && here(p)).map(|(p, _)| p.clone()).collect();
        let subdirs: Vec<Vec<String>> = src.dirs.iter().filter(|p| here(p)).cloned().collect();
        let mut used_dirs: Vec<String> = Vec::new();
        let has_pages = |d: &Vec<String>| src.files.iter().any(|(p, k)| *k != FileKind::Other && p.len() > d.len() && p[..d.len()] == d[..]);
        let pair = |stem: &str| subdirs.iter().find(|d| d.last().is_some_and(|n| n.eq_ignore_ascii_case(stem))).cloned();
        for rel in mds {
            if let Some(ix) = self.add_md(s, src, &rel, parent) {
                progress.step();
                if let Some(d) = pair(stem_of(rel.last().unwrap())) {
                    used_dirs.push(d.last().unwrap().to_lowercase());
                    self.folder(s, src, &d, Some(ix), progress)?;
                }
            }
        }
        // Notion databases: `Name <id>.csv` (+ `Name <id>_all.csv`, every row) and folder `Name <id>/`.
        let mut seen = Vec::new();
        for rel in &csvs {
            let name = rel.last().unwrap();
            let base = stem_of(name).strip_suffix("_all").unwrap_or(stem_of(name)).to_string();
            if seen.contains(&base.to_lowercase()) {
                continue;
            }
            seen.push(base.to_lowercase());
            let all = csvs.iter().find(|r| stem_of(r.last().unwrap()).eq_ignore_ascii_case(&format!("{base}_all"))).unwrap_or(rel).clone();
            let mut abs = src.root.clone();
            abs.extend(&all);
            let Some(text) = self.read_text(&abs, name) else { continue };
            let (title, notion) = strip_notion_id(&base);
            self.report.notion |= notion;
            let ix = self.add_simple(s, title, all[..all.len() - 1].to_vec(), Body::Csv(csv(&text)), parent);
            for r in csvs.iter().filter(|r| stem_of(r.last().unwrap()).to_lowercase().starts_with(&base.to_lowercase())) {
                self.index.by_path.insert(key(s, r), ix);
            }
            self.report.databases += 1;
            progress.step();
            if let Some(d) = pair(&base) {
                used_dirs.push(d.last().unwrap().to_lowercase());
                self.folder(s, src, &d, Some(ix), progress)?;
            }
        }
        for d in subdirs {
            let n = d.last().unwrap().to_lowercase();
            if used_dirs.contains(&n) || !has_pages(&d) {
                continue;
            }
            let (title, notion) = strip_notion_id(d.last().unwrap());
            self.report.notion |= notion;
            let ix = self.add_simple(s, title, d.clone(), Body::Folder, parent);
            self.folder(s, src, &d, Some(ix), progress)?;
        }
        Ok(())
    }
}

// ------------------------------------------------------------------ Notion row properties

/// The property block of Notion pages (see `notion_props`) becomes the page's `properties`. Rows
/// of a database (the CSV is the parent) take their types and options from the CSV; other Notion
/// pages with a block, from the blocks of their siblings.
fn notion_properties(plans: &mut [Plan], notes: &mut Tally) {
    use crate::notion_props::{Schema, take_block};
    let header_of = |plans: &[Plan], i: usize| -> Option<Vec<String>> {
        match &plans[plans[i].parent?].body {
            Body::Csv(rows) => rows.first().cloned(),
            _ => None,
        }
    };
    // Parent → (page, its properties), in plan order.
    let mut groups: Vec<(Option<usize>, Vec<(usize, Vec<(String, String)>)>)> = Vec::new();
    for i in 0..plans.len() {
        if !plans[i].notion || plans[i].has_fm_title || plans[i].extra.contains_key("properties") {
            continue;
        }
        let header = header_of(plans, i);
        let Body::Md(text) = &plans[i].body else { continue };
        let Some((props, body)) = take_block(text, header.as_deref()) else { continue };
        plans[i].body = Body::Md(body);
        let parent = plans[i].parent;
        match groups.iter_mut().find(|g| g.0 == parent) {
            Some(g) => g.1.push((i, props)),
            None => groups.push((parent, vec![(i, props)])),
        }
    }
    for (parent, pages) in groups {
        // The pages' order of the properties: the longest list, then what others add.
        let mut order: Vec<String> = Vec::new();
        let mut by_len: Vec<&Vec<(String, String)>> = pages.iter().map(|p| &p.1).collect();
        by_len.sort_by_key(|p| std::cmp::Reverse(p.len()));
        for p in by_len {
            for (k, _) in p {
                if !order.iter().any(|o| o.eq_ignore_ascii_case(k)) {
                    order.push(k.clone());
                }
            }
        }
        let csv = parent.and_then(|p| match &plans[p].body {
            Body::Csv(rows) if !rows.is_empty() => Some(rows.clone()),
            _ => None,
        });
        let (header, rows) = match csv {
            Some(mut rows) => {
                let header = rows.remove(0);
                (header, rows)
            }
            None => {
                let header: Vec<String> = std::iter::once(String::new()).chain(order.iter().cloned()).collect();
                let rows = pages
                    .iter()
                    .map(|(i, props)| {
                        std::iter::once(plans[*i].title.clone())
                            .chain(order.iter().map(|k| props.iter().find(|(pk, _)| pk.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone()).unwrap_or_default()))
                            .collect()
                    })
                    .collect();
                (header, rows)
            }
        };
        let prefix = format!("notion-{}-", parent.map(|p| plans[p].id.split('-').next().unwrap_or("").to_string()).unwrap_or_else(|| "raiz".into()));
        let mut schema = Schema::build(&header, &rows, &order, &prefix);
        for (_, props) in &pages {
            schema.add_values(props);
        }
        for (i, props) in &pages {
            let v = schema.properties(props, &plans[*i].title, notes);
            plans[*i].extra.insert("properties".into(), v);
        }
        notes.add("Propiedades de filas de Notion: tipo deducido de los valores (fórmulas y rollups quedan como su resultado)", parent.map(|p| plans[p].title.as_str()));
    }
}

// ------------------------------------------------------------------ links

struct Assets {
    list: Vec<PathBuf>,
    by_path: HashMap<PathBuf, usize>,
}

struct Links<'a> {
    s: usize,
    src: &'a Source,
    dir: &'a [String],
    index: &'a Index,
    plans: &'a [(String, String)],
    assets: &'a mut Assets,
}

impl Links<'_> {
    fn page(&self, ix: usize) -> Target {
        Target::Page(self.plans[ix].0.clone())
    }

    /// A file inside the source folder (no symbolic link, no escape), as an asset placeholder.
    fn asset(&mut self, parts: &[String]) -> Option<Target> {
        let mut abs = self.src.root.clone();
        abs.extend(parts);
        let meta = fs::symlink_metadata(&abs).ok()?;
        if !meta.is_file() {
            return None;
        }
        let canon = fs::canonicalize(&abs).ok()?;
        if !canon.starts_with(&self.src.root_canon) {
            return None;
        }
        let n = match self.assets.by_path.get(&canon) {
            Some(&n) => n,
            None => {
                self.assets.list.push(canon.clone());
                self.assets.by_path.insert(canon, self.assets.list.len() - 1);
                self.assets.list.len() - 1
            }
        };
        Some(Target::Asset { address: format!("{PENDING}{n};"), hash: Some(format!("pending:{n}")) })
    }

    fn lookup(&mut self, parts: Vec<String>) -> Option<Target> {
        let sanitized: Vec<String> = parts.iter().map(|c| component(c)).collect();
        for p in [&parts, &sanitized] {
            if let Some(&ix) = self.index.by_path.get(&key(self.s, p)) {
                return Some(self.page(ix));
            }
            let mut with_md = p.clone();
            if let Some(last) = with_md.last_mut() {
                last.push_str(".md");
                if let Some(&ix) = self.index.by_path.get(&key(self.s, &with_md)) {
                    return Some(self.page(ix));
                }
            }
            if let Some(t) = self.asset(p) {
                return Some(t);
            }
        }
        None
    }
}

impl Resolver for Links<'_> {
    fn resolve(&mut self, dest: &str, wiki: bool) -> Target {
        let d = dest.trim();
        if wiki {
            let target = d.split('#').next().unwrap_or("").split('^').next().unwrap_or("").trim();
            if target.is_empty() {
                return Target::Url(d.to_string());
            }
            let parts: Vec<String> = target.split('/').map(str::to_string).collect();
            if parts.iter().any(|p| p == "..") {
                return Target::Drop;
            }
            if let Some(t) = self.lookup(parts.clone()) {
                return t;
            }
            let last = parts.last().unwrap().to_lowercase();
            if let Some(&ix) = self.index.by_stem.get(&last).or_else(|| self.index.by_stem.get(stem_of(&last))) {
                return self.page(ix);
            }
            if let Some((_, p)) = self.index.by_name.get(&last).filter(|(s, _)| *s == self.s).cloned() {
                if let Some(t) = self.asset(&p) {
                    return t;
                }
            }
            return Target::Drop;
        }
        let lower = d.to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:") || d.starts_with('#') {
            return Target::Url(d.to_string());
        }
        if let Some(old) = d.strip_prefix("folio://open/") {
            return match self.index.old_ids.get(&decode_percent(old)) {
                Some(new) => Target::Page(new.clone()),
                None => Target::Url(d.to_string()),
            };
        }
        let scheme = d.find(':').is_some_and(|i| d[..i].chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) && i > 1);
        if scheme || d.starts_with(['/', '\\']) || d.get(1..2) == Some(":") || d.is_empty() {
            return Target::Drop;
        }
        let path = d.split(['?', '#']).next().unwrap_or("");
        let path = decode_percent(path);
        let mut parts: Vec<String> = self.dir.to_vec();
        for c in path.split(['/', '\\']) {
            match c {
                "" | "." => {}
                ".." => {
                    if parts.pop().is_none() {
                        return Target::Drop;
                    }
                }
                c => parts.push(c.to_string()),
            }
        }
        self.lookup(parts).unwrap_or(Target::Drop)
    }
}

// ------------------------------------------------------------------ prepare / commit

/// Read and parse everything. Does not touch any notebook.
pub fn prepare(opts: &ImportOptions, progress: &Progress) -> Result<Prepared> {
    let t0 = Instant::now();
    folio_log::info(
        "import: reading files",
        &[("sources", opts.sources.len().into()), ("zips", opts.sources.iter().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"))).count().into()), ("dirs", opts.sources.iter().filter(|p| p.is_dir()).count().into())],
    );
    let r = prepare_inner(opts, progress);
    match &r {
        Ok(p) => folio_log::info("import: files read", &[("pages", p.pages.len().into()), ("attachments", p.assets.len().into()), ("notion", p.report.notion.into()), ("ms", folio_log::since(t0))]),
        Err(e) if e.is::<crate::Cancelled>() => folio_log::info("import: cancelled while reading", &[("ms", folio_log::since(t0))]),
        Err(e) => folio_log::error("import: could not read files", &[("sources", opts.sources.len().into()), ("error", folio_log::err(e)), ("ms", folio_log::since(t0))]),
    }
    r
}

fn prepare_inner(opts: &ImportOptions, progress: &Progress) -> Result<Prepared> {
    let t0 = Instant::now();
    let mut report = ImportReport::default();
    if opts.sources.is_empty() {
        bail!("no hay nada que importar");
    }
    let mut temp: Option<TempDir> = None;
    let mut sources: Vec<Source> = Vec::new();
    let mut stats = crate::zipx::Stats { entries: 0, bytes: 0 };
    // OneNote notebooks are first written as folders of Markdown pages, then read like any folder.
    let onenote = crate::onenote::convert_sources(&opts.sources, opts.temp_dir.as_deref(), &opts.limits, progress, &mut report.approximations, &mut report.skipped)?;
    report.onenote = onenote.pages;
    for p in &onenote.sources {
        progress.check()?;
        let meta = fs::metadata(p)?;
        if meta.is_dir() {
            sources.push(scan(p, &opts.limits, &mut report.skipped)?);
        } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
            let base = match &temp {
                Some(t) => t.0.clone(),
                None => {
                    let d = opts.temp_dir.clone().unwrap_or_else(std::env::temp_dir).join(format!("folio-import-{}", uuid::Uuid::new_v4().simple()));
                    fs::create_dir_all(&d)?;
                    temp = Some(TempDir(d.clone()));
                    d
                }
            };
            let dest = base.join(sources.len().to_string());
            fs::create_dir(&dest)?;
            crate::zipx::extract(p, &dest, &opts.limits, progress, &mut report.skipped, 0, &mut stats)?;
            // A ZIP holding one folder (a zipped vault or Folio export): that folder is the root.
            let mut root = dest.clone();
            let top: Vec<_> = fs::read_dir(&dest)?.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).collect();
            if let [only] = top.as_slice()
                && only.file_type()?.is_dir()
            {
                root = only.path();
            }
            sources.push(scan(&root, &opts.limits, &mut report.skipped)?);
        } else {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let k = kind_of(&name);
            if k == FileKind::Other {
                report.skipped.add("Archivos que no son Markdown, CSV ni ZIP", Some(&name));
                continue;
            }
            let root = p.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
            sources.push(Source { root_canon: fs::canonicalize(&root)?, root, files: vec![(vec![name], k)], dirs: Vec::new(), single: true });
        }
    }
    let total: usize = sources.iter().map(|s| s.files.iter().filter(|f| f.1 != FileKind::Other).count()).sum();
    if total == 0 {
        bail!("no se encontró ninguna nota (archivos .md, .markdown, .txt o .csv)");
    }
    progress.stage("Leyendo notas", total);
    let mut pl = Planner { plans: Vec::new(), index: Index::default(), limits: &opts.limits, report: &mut report };
    let wrapper = opts.wrapper_title.as_ref().map(|t| pl.add_simple(usize::MAX, t, Vec::new(), Body::Folder, None));
    for (s, src) in sources.iter().enumerate() {
        for (p, k) in &src.files {
            if *k == FileKind::Other {
                pl.index.by_name.entry(p.last().unwrap().to_lowercase()).or_insert((s, p.clone()));
            }
        }
        if src.single {
            let rel = src.files[0].0.clone();
            match src.files[0].1 {
                FileKind::Md => {
                    pl.add_md(s, src, &rel, wrapper);
                }
                _ => {
                    let mut abs = src.root.clone();
                    abs.extend(&rel);
                    if let Some(t) = pl.read_text(&abs, &rel[0]) {
                        let title = strip_notion_id(stem_of(&rel[0])).0.to_string();
                        pl.add_simple(s, &title, Vec::new(), Body::Csv(csv(&t)), wrapper);
                        pl.report.databases += 1;
                    }
                }
            }
        } else {
            pl.folder(s, src, &[], wrapper, progress)?;
        }
    }
    let Planner { mut plans, index, .. } = pl;
    notion_properties(&mut plans, &mut report.approximations);

    // Sibling order: `order` from the front matter, then the title.
    let mut order: Vec<usize> = (0..plans.len()).collect();
    order.sort_by(|&a, &b| {
        (plans[a].order.is_none(), plans[a].order, plans[a].title.to_lowercase()).cmp(&(plans[b].order.is_none(), plans[b].order, plans[b].title.to_lowercase()))
    });
    // Parents first: depth-first from the roots in that order.
    let mut kids: HashMap<Option<usize>, Vec<usize>> = HashMap::new();
    for &i in &order {
        kids.entry(plans[i].parent).or_default().push(i);
    }
    let mut seq = Vec::with_capacity(plans.len());
    let mut stack: Vec<usize> = kids.get(&None).cloned().unwrap_or_default().into_iter().rev().collect();
    while let Some(i) = stack.pop() {
        seq.push(i);
        if let Some(k) = kids.get(&Some(i)) {
            stack.extend(k.iter().rev());
        }
    }

    progress.stage("Convirtiendo", plans.len());
    let ids: Vec<(String, String)> = plans.iter().map(|p| (p.id.clone(), p.title.clone())).collect();
    let mut assets = Assets { list: Vec::new(), by_path: HashMap::new() };
    let mut pages: Vec<NewPage> = Vec::with_capacity(plans.len());
    for &i in &seq {
        progress.check()?;
        let p = &mut plans[i];
        let (mut blocks, refs) = match std::mem::replace(&mut p.body, Body::Folder) {
            Body::Md(text) => {
                let src = &sources[p.src];
                let mut links = Links { s: p.src, src, dir: &p.dir, index: &index, plans: &ids, assets: &mut assets };
                let parsed = crate::mdin::parse(&text, &mut links);
                report.approximations.merge(parsed.notes);
                let mut blocks = parsed.blocks;
                let mut refs = parsed.refs;
                // Notion (and many notes) start with the title as a heading.
                if !p.has_fm_title && blocks.first().is_some_and(|b| b.kind == "h1" && crate::inline::plain(&b.text).trim() == p.title.trim()) {
                    blocks.remove(0);
                    refs = refs.into_iter().filter(|r| r.1 > 0).map(|(h, ix)| (h, ix - 1)).collect();
                }
                (blocks, refs)
            }
            Body::Csv(rows) => {
                // A Notion database becomes a database block; the row pages stay as its subpages.
                let mut rows = rows.into_iter();
                let header = rows.next().unwrap_or_default();
                // The name of each row links to its page when Notion exported one (the old
                // database format has no key for it: the link lives in the name's text).
                let children: HashMap<String, String> =
                    kids.get(&Some(i)).into_iter().flatten().map(|&k| (ids[k].1.trim().to_lowercase(), ids[k].0.clone())).collect();
                let records: Vec<Vec<String>> = rows
                    .map(|mut row| {
                        if let Some(first) = row.first_mut()
                            && let Some(id) = children.get(&first.trim().to_lowercase())
                        {
                            let span = folio_core::Span { text: first.trim().to_string(), marks: folio_core::Marks::default(), link: Some(format!("folio://open/{id}")) };
                            *first = crate::inline::to_folio(&[span]);
                        }
                        row
                    })
                    .collect();
                let db = folio_core::database::Database::from_records(&header, &records);
                let block = Block { id: String::new(), kind: "database".into(), text: db.encode(), depth: 0, checked: None, extra: Map::new() };
                report.approximations.add("Bases de datos de Notion: tipos de propiedad deducidos del CSV, sin las vistas ni los filtros originales; las páginas de cada fila quedan como subpáginas", Some(&p.title));
                (vec![block], Vec::new())
            }
            Body::Folder => (Vec::new(), Vec::new()),
        };
        for b in &mut blocks {
            b.id.clear();
        }
        let p = &plans[i];
        let parent = p.parent.map(|pi| plans[pi].id.clone()).or_else(|| opts.parent.clone());
        pages.push(NewPage { id: p.id.clone(), parent, title: p.title.clone(), emoji: p.emoji.clone(), extra: p.extra.clone(), blocks, attachment_refs: refs });
        progress.step();
    }
    // Files in the import that no note links to.
    let used: std::collections::HashSet<&PathBuf> = assets.list.iter().collect();
    for src in &sources {
        for (p, k) in &src.files {
            if *k == FileKind::Other && !src.single {
                let mut abs = src.root.clone();
                abs.extend(p);
                if fs::canonicalize(&abs).map(|c| !used.contains(&c)).unwrap_or(true) {
                    report.skipped.add("Archivos que ninguna nota enlaza (no importados)", p.last().map(String::as_str));
                }
            }
        }
    }
    report.first_page = pages.first().map(|p| p.id.clone());
    Ok(Prepared { pages, assets: assets.list, report, _temp: temp, _onenote: onenote, t0 })
}

/// Replace the asset placeholders of `s` (`folio-pending-asset:N;`) with their addresses.
fn patch(s: &str, addr: &[Option<String>]) -> String {
    if !s.contains(PENDING) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find(PENDING) {
        out.push_str(&rest[..i]);
        let after = &rest[i + PENDING.len()..];
        let end = after.find(';').unwrap_or(after.len());
        let n: Option<usize> = after[..end].parse().ok();
        out.push_str(n.and_then(|n| addr.get(n).cloned().flatten()).as_deref().unwrap_or(""));
        rest = &after[(end + 1).min(after.len())..];
    }
    out.push_str(rest);
    out
}

/// Copy the files and insert the pages (one transaction).
pub fn commit(store: &mut Store, prep: Prepared, limits: &Limits, progress: &Progress) -> Result<ImportReport> {
    let t0 = Instant::now();
    let r = commit_inner(store, prep, limits, progress);
    match &r {
        Ok(rep) => {
            folio_log::info(
                "import: import finished",
                &[("pages", rep.pages.into()), ("blocks", rep.blocks.into()), ("attachments", rep.attachments.into()), ("databases", rep.databases.into()), ("notion", rep.notion.into()), ("save_ms", folio_log::since(t0)), ("ms_total", folio_log::ms(rep.elapsed))],
            );
            crate::log_tally("import: approximated in conversion", &rep.approximations);
            crate::log_tally("import: skipped", &rep.skipped);
        }
        Err(e) if e.is::<crate::Cancelled>() => folio_log::info("import: cancelled while saving", &[("ms", folio_log::since(t0))]),
        Err(e) => folio_log::error("import: failed while saving", &[("error", folio_log::err(e)), ("ms", folio_log::since(t0))]),
    }
    r
}

fn commit_inner(store: &mut Store, mut prep: Prepared, limits: &Limits, progress: &Progress) -> Result<ImportReport> {
    let mut report = std::mem::take(&mut prep.report);
    progress.stage("Copiando adjuntos", prep.assets.len());
    let mut addr: Vec<Option<String>> = Vec::with_capacity(prep.assets.len());
    let mut hashes: Vec<Option<String>> = Vec::with_capacity(prep.assets.len());
    for p in &prep.assets {
        progress.check()?;
        let size = fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if size > limits.max_file_bytes {
            folio_log::warn("import: attachment too large, skipped", &[("bytes", size.into()), ("limit", limits.max_file_bytes.into())]);
            report.skipped.add("Adjuntos demasiado grandes", Some(&name));
            addr.push(None);
            hashes.push(None);
        } else {
            match store.add_attachment_file(p) {
                Ok(info) => {
                    addr.push(Some(info.v1_relative_path()));
                    hashes.push(Some(info.hash));
                    report.attachments += 1;
                }
                Err(e) => {
                    folio_log::warn("import: could not save an attachment", &[("bytes", size.into()), ("error", folio_log::err(&e))]);
                    report.skipped.add("Adjuntos que no se pudieron leer", Some(&name));
                    addr.push(None);
                    hashes.push(None);
                }
            }
        }
        progress.step();
    }
    for page in &mut prep.pages {
        for b in &mut page.blocks {
            b.text = patch(&b.text, &addr);
            let ex = serde_json::to_string(&b.extra)?;
            if ex.contains(PENDING) {
                b.extra = serde_json::from_str(&patch(&ex, &addr))?;
            }
        }
        page.attachment_refs = std::mem::take(&mut page.attachment_refs)
            .into_iter()
            .filter_map(|(h, ix)| {
                let n: usize = h.strip_prefix("pending:")?.parse().ok()?;
                Some((hashes.get(n)?.clone()?, ix))
            })
            .collect();
    }
    progress.stage("Guardando", prep.pages.len());
    progress.check()?;
    let blocks = store.insert_pages(&prep.pages, &|| progress.is_cancelled()).map_err(|e| if progress.is_cancelled() { anyhow::anyhow!(crate::Cancelled) } else { e })?;
    report.pages = prep.pages.len();
    report.blocks = blocks;
    report.elapsed = prep.t0.elapsed();
    Ok(report)
}

/// [`prepare`] then [`commit`].
pub fn import(store: &mut Store, opts: &ImportOptions, progress: &Progress) -> Result<ImportReport> {
    let prep = prepare(opts, progress)?;
    commit(store, prep, &opts.limits, progress)
}
