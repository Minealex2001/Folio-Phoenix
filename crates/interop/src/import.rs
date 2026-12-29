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

use folio_i18n::tr;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use web_time::{Duration, Instant};

use anyhow::{Result, bail};
use folio_core::Block;
use folio_store::{NewPage, Store};
use serde_json::{Map, Value};

use crate::mdin::{Embed, Resolver, Target};
use crate::obsidian::{self, Fragment, Vault};
use crate::names::decode_percent;
use crate::zipx::component;
use crate::notion_spaces::{fit_sections, is_bare_id, is_notion, teamspaces_in, title_key, wrapper_title};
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
    /// Put what each ZIP or folder brings under a new folder (import into an existing notebook): this title for
    /// the first, `Importado · <name>` for the others ([`crate::wrapper_title`]); loose files share one. In a
    /// notebook with sections the folder is a section. Notion teamspaces imported as sections are not wrapped.
    pub wrapper_title: Option<String>,
    /// Parent of the new pages (an existing page), or the root.
    pub parent: Option<String>,
    pub limits: Limits,
    /// Where ZIPs are extracted (a new subfolder is made and removed). Default: the system temp.
    pub temp_dir: Option<PathBuf>,
    /// The Notion teamspaces to import, by name as [`crate::notion_teamspaces`] gives them; `None`: all of them.
    pub teamspaces: Option<Vec<String>>,
    /// Notion teamspaces bring their pages to the top (or into the wrapper) instead of becoming one section
    /// each («one notebook per teamspace» imports each one alone this way).
    pub teamspaces_flat: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ImportReport {
    pub pages: usize,
    pub blocks: usize,
    pub attachments: usize,
    /// Notion databases imported as a page with a table.
    pub databases: usize,
    /// Sections made (Notion teamspaces, the wrapper or «Páginas» in a notebook with sections).
    pub sections: usize,
    pub notion: bool,
    /// Pages read from OneNote (see `onenote`).
    pub onenote: usize,
    /// Notes read from Evernote (see `evernote`).
    pub evernote: usize,
    /// Notes of Google Keep, boards of Trello and Word documents read (see `keep`, `trello` and `word`).
    pub keep: usize,
    pub trello: usize,
    pub word: usize,
    /// A vault (a `.obsidian` folder was found).
    pub obsidian: bool,
    /// Pages made from JSON Canvas files (`.canvas`, Obsidian's canvases).
    pub canvases: usize,
    /// Lines for the summary about the vault itself (template and daily-note folders).
    pub vault_notes: Vec<String>,
    /// The page to open afterwards (the wrapper, or the first imported page).
    pub first_page: Option<String>,
    pub approximations: Tally,
    pub skipped: Tally,
    pub elapsed: Duration,
}

/// Parsed and ready to insert.
pub struct Prepared {
    pub(crate) pages: Vec<NewPage>,
    /// Files to copy, by placeholder number.
    assets: Vec<PathBuf>,
    report: ImportReport,
    /// The wrapper folders (they become sections in a notebook with sections).
    pub(crate) wrappers: Vec<String>,
    /// Front-matter `id` of a Folio export → the new page's id.
    pub(crate) old_ids: HashMap<String, String>,
    /// The pages go under an existing page (no section rules apply).
    pub(crate) under_parent: bool,
    _unpacked: Unpacked,
    _onenote: crate::onenote::Converted,
    _evernote: crate::evernote::Converted,
    _others: crate::others::Converted,
    _inline: Option<TempDir>,
    fixups: Vec<Fixup>,
    /// Blocks (page, index) with links to a block or a heading still as placeholders, and the `^id` marks
    /// they may point at: (page, lower-case id) → block index.
    link_fixups: Vec<(String, usize)>,
    anchors: HashMap<(String, String), usize>,
    t0: Instant,
}

/// The sources ready to read: each ZIP extracted to a temporary folder (its single top folder, if it has
/// one, is the root), folders and files as given. The temporary folder goes when this is dropped.
pub struct Unpacked {
    pub roots: Vec<PathBuf>,
    /// The source each root came from.
    origins: Vec<PathBuf>,
    notes: Tally,
    _temp: Option<TempDir>,
}

pub(crate) struct TempDir(pub(crate) PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A page embed of one block: the block's id exists only after the insert, so its text is set then.
struct Fixup {
    page: String,
    block: usize,
    target_page: String,
    target_block: usize,
    /// The embed's JSON without `blockId`.
    json: Map<String, Value>,
}

const PENDING: &str = "folio-pending-asset:";

// ------------------------------------------------------------------ scanning

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileKind {
    /// Markdown, plain text or a web page (`htmlin.rs`).
    Md,
    Csv,
    /// A JSON Canvas file (`.canvas`): a page with a canvas block.
    Canvas,
    Other,
}

pub(crate) fn kind_of(name: &str) -> FileKind {
    let l = name.to_ascii_lowercase();
    if l.ends_with(".md") || l.ends_with(".markdown") || l.ends_with(".txt") || crate::htmlin::is_html(&l) {
        FileKind::Md
    } else if l.ends_with(".csv") {
        FileKind::Csv
    } else if l.ends_with(".canvas") {
        FileKind::Canvas
    } else {
        FileKind::Other
    }
}

pub(crate) struct Source {
    root: PathBuf,
    root_canon: PathBuf,
    /// Relative paths (components) of the Markdown and CSV files, and of every folder.
    pub(crate) files: Vec<(Vec<String>, FileKind)>,
    dirs: Vec<Vec<String>>,
    /// Only these files (a single file was given) instead of the whole folder.
    single: bool,
    /// A `.obsidian` folder: this is an Obsidian vault.
    obsidian: Option<Vault>,
    /// Written by [`crate::notion_api`]: everything under `files/` is a file, whatever its name.
    from_api: bool,
}

pub(crate) fn scan(root: &Path, limits: &Limits, notes: &mut Tally) -> Result<Source> {
    let root_canon = fs::canonicalize(root)?;
    let mut src = Source { root: root.to_path_buf(), root_canon, files: Vec::new(), dirs: Vec::new(), single: false, obsidian: None, from_api: false };
    let mut stack: Vec<Vec<String>> = vec![Vec::new()];
    let mut count = 0usize;
    while let Some(rel) = stack.pop() {
        if rel.len() > limits.max_depth {
            notes.add(&tr!("store-import-note-nested-folders"), rel.last().map(String::as_str));
            continue;
        }
        let mut dir = root.to_path_buf();
        dir.extend(&rel);
        let mut entries: Vec<_> = fs::read_dir(&dir)?.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().into_owned();
            let ft = e.file_type()?;
            if rel.is_empty() && name == ".obsidian" && ft.is_dir() {
                src.obsidian = Some(Vault::read(&e.path(), limits.max_text_bytes));
                continue;
            }
            if name.starts_with('.') {
                continue;
            }
            if ft.is_symlink() {
                notes.add(&tr!("store-import-note-symlinks"), Some(&name));
                continue;
            }
            count += 1;
            if count > limits.max_files {
                bail!("{}", tr!("store-import-err-folder-many", max = limits.max_files));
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
    settle(&mut src.files, src.obsidian.is_some());
    if root.join(crate::notion_api::MARK).is_file() {
        src.from_api = true;
        for (p, k) in src.files.iter_mut().filter(|(p, _)| p[0] == crate::notion_api::FILES) {
            debug_assert!(!p.is_empty());
            *k = FileKind::Other;
        }
    }
    Ok(src)
}

/// Among notes, a web page is a file they link to (an attachment of Notion or Obsidian), not a note; unless it is
/// Notion's own HTML export, where only its pages are notes.
pub(crate) fn settle(files: &mut [(Vec<String>, FileKind)], vault: bool) {
    let web = |p: &[String]| p.last().is_some_and(|n| crate::htmlin::is_html(n));
    let page = |p: &[String]| p.last().is_some_and(|n| crate::notion_html::is_page(n));
    let notion = !vault && files.iter().any(|(p, _)| page(p)) && !files.iter().any(|(p, k)| *k == FileKind::Md && !web(p));
    // A Word document is a page of its own among documents, and a file they link to among notes.
    let word = |p: &[String]| p.last().is_some_and(|n| crate::word::is_word(n));
    let md = |p: &[String]| p.last().is_some_and(|n| n.to_lowercase().ends_with(".md") || n.to_lowercase().ends_with(".markdown"));
    let documents = !notion && !vault && !files.iter().any(|(p, _)| md(p) || page(p));
    if notion || vault || files.iter().any(|(p, k)| *k != FileKind::Other && !web(p)) {
        for (p, k) in files.iter_mut() {
            if web(p) && !(notion && page(p)) {
                *k = FileKind::Other;
            }
        }
    }
    if documents {
        // (`~$x.docx`: what Word leaves while a document is open)
        for (_, k) in files.iter_mut().filter(|(p, _)| word(p) && !p.last().is_some_and(|n| n.starts_with("~$"))) {
            *k = FileKind::Md;
        }
    }
}

/// A page of the import by its name alone (a web page may be a file next to the notes).
fn note_name(name: &str) -> bool {
    kind_of(name) != FileKind::Other && (!crate::htmlin::is_html(name) || crate::notion_html::is_page(name))
}

/// `Title 0123456789abcdef0123456789abcdef` → `Title` (Notion's file and folder names).
pub(crate) fn strip_notion_id(stem: &str) -> (&str, bool) {
    let b = stem.as_bytes();
    if b.len() > 33 && b[b.len() - 33] == b' ' && b[b.len() - 32..].iter().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) {
        return (&stem[..stem.len() - 33], true);
    }
    (stem, false)
}

/// The id in the name of a Notion file.
fn notion_id(stem: &str) -> Option<String> {
    strip_notion_id(stem).1.then(|| stem[stem.len() - 32..].to_string())
}

/// The title of a Notion page: its first heading. The file's name has it cut short and without the characters a
/// name cannot have (`/`, `:`, `?`…).
fn notion_title(body: &str) -> Option<String> {
    let first = body.lines().map(str::trim_end).find(|l| !l.trim().is_empty())?;
    let block = crate::markdown_to_blocks(first).into_iter().next().filter(|b| b.kind == "h1")?;
    let t = crate::inline::plain(&block.text).trim().to_string();
    (!t.is_empty()).then_some(t)
}

pub(crate) fn stem_of(name: &str) -> &str {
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
    /// A `.canvas` file's JSON.
    Canvas(String),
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
    /// A Notion file (`Title <id>.md`), and that id.
    notion: bool,
    notion_id: Option<String>,
    /// Front-matter values of an Obsidian note that become page properties.
    fm_props: Vec<(String, String)>,
    /// The properties of a page of Notion's HTML export: name, type and value.
    html_props: Vec<crate::notion_html::Prop>,
}

#[derive(Default)]
struct Index {
    by_path: HashMap<String, usize>,
    by_stem: HashMap<String, usize>,
    by_name: HashMap<String, (usize, Vec<String>)>,
    old_ids: HashMap<String, String>,
    /// The pages and databases of a Notion export by their id.
    by_notion_id: HashMap<String, usize>,
    /// Pictures that were inside web pages, as files of `inline_dir`.
    inline: Vec<PathBuf>,
    inline_dir: Option<TempDir>,
    /// Pictures of people in Notion's HTML export (folder and name): nobody misses them.
    faces: std::collections::HashSet<String>,
}

fn folder_and_name(p: &[String]) -> String {
    p[p.len().saturating_sub(2)..].join("/")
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
    /// Folders (source, path) not read as part of their parent folder: teamspaces read on their own or not chosen.
    skip: Vec<(usize, Vec<String>)>,
    /// Folders whose content belongs to the folder around them (teamspaces imported without sections).
    transparent: Vec<(usize, Vec<String>)>,
    /// Notes already added as the page of their folder (a note named like its folder).
    done: std::collections::HashSet<String>,
    /// Where temporary files go.
    temp: Option<&'a Path>,
}

impl Planner<'_> {
    fn read_text(&mut self, abs: &Path, name: &str) -> Option<String> {
        match crate::zipx::read_limited(abs, self.limits.max_text_bytes) {
            Ok(b) if crate::htmlin::is_html(name) => Some(crate::htmlin::decode(&b)),
            Ok(b) => Some(String::from_utf8_lossy(&b).into_owned()),
            Err(_) => {
                self.report.skipped.add(&tr!("store-import-note-text-too-big"), Some(name));
                None
            }
        }
    }

    fn save_pictures(&mut self, pictures: Vec<(&'static str, Vec<u8>)>, first: usize) -> std::io::Result<Vec<PathBuf>> {
        let dir = self.inline_dir()?;
        crate::htmlin::save(pictures, &dir, first)
    }

    fn inline_dir(&mut self) -> std::io::Result<PathBuf> {
        if self.index.inline_dir.is_none() {
            let d = self.temp.map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir).join(format!("folio-import-{}", uuid::Uuid::new_v4().simple()));
            fs::create_dir_all(&d)?;
            self.index.inline_dir = Some(TempDir(d));
        }
        Ok(self.index.inline_dir.as_ref().map(|d| d.0.clone()).unwrap_or_default())
    }

    /// A Word document, with its pictures already in their place.
    fn read_word(&mut self, abs: &Path, name: &str) -> Option<crate::word::Doc> {
        let first = self.index.inline.len();
        let read = fs::File::open(abs).map_err(anyhow::Error::from).and_then(|f| crate::word::read(std::io::BufReader::new(f), first, self.limits.max_text_bytes, self.limits.max_file_bytes));
        let mut d = match read {
            Ok(d) => d,
            Err(e) => {
                folio_log::warn("import: word document not read", &[("error", folio_log::err(&e))]);
                self.report.skipped.add(&tr!("store-import-note-word-unreadable"), Some(name));
                return None;
            }
        };
        let saved = self.inline_dir().and_then(|dir| {
            let mut all = Vec::new();
            for (i, (n, b)) in std::mem::take(&mut d.files).into_iter().enumerate() {
                let at = dir.join(format!("w{}", first + i));
                fs::create_dir_all(&at)?;
                let at = at.join(crate::names::link_safe_name(&n));
                if !b.is_empty() {
                    fs::write(&at, b)?;
                }
                all.push(at);
            }
            Ok(all)
        });
        match saved {
            Ok(v) => self.index.inline.extend(v),
            Err(e) => folio_log::warn("import: could not keep the pictures of a document", &[("error", folio_log::err(&e))]),
        }
        self.report.word += 1;
        self.report.approximations.merge(std::mem::take(&mut d.notes));
        Some(d)
    }

    fn add_md(&mut self, s: usize, src: &Source, rel: &[String], parent: Option<usize>) -> Option<usize> {
        let name = rel.last()?.clone();
        let mut abs = src.root.clone();
        abs.extend(rel);
        let mut word = None;
        let mut text = if crate::word::is_word(&name) {
            let mut d = self.read_word(&abs, &name)?;
            let body = std::mem::take(&mut d.body);
            word = Some(d);
            body
        } else {
            self.read_text(&abs, &name)?
        };
        let is_word = word.is_some();
        let mut html_title = word.as_mut().and_then(|w| w.title.take());
        let mut page = None;
        if crate::notion_html::is_page(&name) {
            let mut p = crate::notion_html::read(&text);
            html_title = Some(std::mem::take(&mut p.title)).filter(|t| !t.is_empty());
            text = std::mem::take(&mut p.body);
            self.report.approximations.merge(std::mem::take(&mut p.notes));
            self.index.faces.extend(p.faces.iter().map(|f| folder_and_name(&decode_percent(f).split('/').map(str::to_string).collect::<Vec<_>>())));
            page = Some(p);
        } else if crate::htmlin::is_html(&name) {
            let page = crate::htmlin::read(&text);
            html_title = page.title;
            text = page.markdown;
            // (their numbers in this page, after those of the pages before it)
            let first = self.index.inline.len();
            for n in (0..page.pictures.len()).rev() {
                text = text.replace(&format!("({}{n})", crate::htmlin::INLINE), &format!("({}{})", crate::htmlin::INLINE, first + n));
            }
            if !page.pictures.is_empty() {
                match self.save_pictures(page.pictures, first) {
                    Ok(v) => self.index.inline.extend(v),
                    Err(e) => folio_log::warn("import: could not keep the pictures of a web page", &[("error", folio_log::err(&e))]),
                }
            }
        }
        let (fm, body) = if html_title.is_some() || is_word || crate::htmlin::is_html(&name) { (Default::default(), text.as_str()) } else { frontmatter::split(&text) };
        let vault = src.obsidian.is_some();
        let mut inline_tags = Vec::new();
        // Excalidraw (`X.excalidraw.md`): its JSON is not readable without the plugin; the page shows the
        // picture the plugin exports next to it, or says there is none.
        let excalidraw = vault && name.to_lowercase().ends_with(".excalidraw.md");
        let drawing;
        let body = if excalidraw {
            let pic = obsidian::excalidraw_pictures(&name).into_iter().find(|p| abs.with_file_name(p).is_file());
            drawing = match pic {
                Some(p) => format!("![[{p}]]\n"),
                None => {
                    self.report.approximations.add(&tr!("store-import-note-excalidraw"), Some(stem_of(&name).trim_end_matches(".excalidraw")));
                    format!("{}\n", tr!("store-import-excalidraw-warning"))
                }
            };
            drawing.as_str()
        } else {
            body
        };
        let body = if vault {
            let pre = obsidian::preprocess(body);
            for _ in 0..pre.comments {
                self.report.approximations.add(&tr!("store-import-note-obsidian-comments"), None);
            }
            inline_tags = pre.tags;
            std::borrow::Cow::Owned(pre.text)
        } else if fm.get("id").is_some() {
            // A Folio export: its `^id` marks become the blocks' anchors again (links and embeds to a block).
            std::borrow::Cow::Owned(obsidian::mark_block_ids(body))
        } else {
            std::borrow::Cow::Borrowed(body)
        };
        let (stem, notion) = strip_notion_id(stem_of(&name));
        self.report.notion |= notion;
        let fm_title = html_title.or_else(|| fm.get("title").and_then(Value::as_str).map(str::to_string));
        let mut extra = match fm.get("folio") {
            Some(Value::Object(m)) => m.clone(),
            _ => Map::new(),
        };
        for (k, v) in word.map(|w| [("createdAt", w.created), ("updatedAt", w.updated)]).into_iter().flatten() {
            extra.extend(v.map(|v| (k.to_string(), Value::String(v))));
        }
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
        tags.extend(inline_tags);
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
        let fm_title = fm_title.or_else(|| Some(notion_title(&body)?).filter(|_| notion));
        let mut fm = fm;
        if excalidraw {
            // The plugin's own marker, not a property of the note.
            fm.remove("excalidraw-plugin");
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
        let mut emoji = fm.get("emoji").and_then(Value::as_str).map(str::to_string);
        let mut html_props = Vec::new();
        let from_html = page.is_some();
        if let Some(p) = page {
            // (addresses of pictures: `page_pictures` puts them in their place)
            emoji = p.icon;
            html_props = p.props;
            if !p.description.is_empty() {
                extra.insert("description".into(), Value::String(p.description));
            }
            if let Some(c) = p.cover {
                extra.insert("cover".into(), serde_json::json!({"kind": "image", "value": c}));
            }
        }
        let fm_props = if vault && !extra.contains_key("properties") { obsidian::fm_props(&fm) } else { Vec::new() };
        let ix = self.plans.len();
        let id = uuid::Uuid::new_v4().to_string();
        if let Some(old) = fm.get("id").and_then(Value::as_str) {
            self.index.old_ids.insert(old.to_string(), id.clone());
        }
        self.plans.push(Plan {
            id,
            parent,
            title: fm_title.clone().unwrap_or_else(|| if excalidraw { stem.trim_end_matches(".excalidraw").to_string() } else { stem.to_string() }),
            emoji,
            extra,
            order: fm.get("order").and_then(Value::as_i64),
            src: s,
            dir: rel[..rel.len() - 1].to_vec(),
            body: Body::Md(body.into_owned()),
            // (a web page says its title twice, as `<title>` and as its first heading)
            has_fm_title: from_html || (fm_title.is_some() && !notion && !crate::htmlin::is_html(&name)),
            notion,
            notion_id: notion_id(stem_of(&name)),
            fm_props,
            html_props,
        });
        self.index.by_path.insert(key(s, rel), ix);
        if let Some(n) = notion_id(stem_of(&name)) {
            self.index.by_notion_id.insert(n, ix);
        }
        self.index.by_stem.entry(stem.to_lowercase()).or_insert(ix);
        self.index.by_stem.entry(stem_of(&name).to_lowercase()).or_insert(ix);
        Some(ix)
    }

    fn add_simple(&mut self, s: usize, title: &str, dir: Vec<String>, body: Body, parent: Option<usize>) -> usize {
        let ix = self.plans.len();
        let mut extra = Map::new();
        if matches!(body, Body::Folder) {
            extra.insert("isFolder".into(), Value::Bool(true));
        }
        self.plans.push(Plan {
            id: uuid::Uuid::new_v4().to_string(),
            parent,
            title: title.to_string(),
            emoji: None,
            extra,
            order: None,
            src: s,
            dir,
            body,
            has_fm_title: true,
            notion: false,
            notion_id: None,
            fm_props: Vec::new(),
            html_props: Vec::new(),
        });
        ix
    }

    /// A page for the `.canvas` file `rel`. A canvas a Folio export wrote next to its page (the page's
    /// Markdown already carries the canvas whole) is not read again, unless it is in a vault or was
    /// chosen on its own.
    fn add_canvas(&mut self, s: usize, src: &Source, rel: &[String], parent: Option<usize>) -> Option<usize> {
        let name = rel.last()?.clone();
        let mut abs = src.root.clone();
        abs.extend(rel);
        let text = self.read_text(&abs, &name)?;
        if src.obsidian.is_none() && !src.single && crate::jsoncanvas::is_folio_export(&text) {
            return None;
        }
        let stem = stem_of(&name).to_string();
        let ix = self.add_simple(s, &stem, rel[..rel.len() - 1].to_vec(), Body::Canvas(text), parent);
        self.index.by_path.insert(key(s, rel), ix);
        // `[[Tablero.canvas]]` from anywhere in the vault.
        self.index.by_stem.entry(name.to_lowercase()).or_insert(ix);
        Some(ix)
    }

    /// A section at the top (a Notion teamspace).
    fn add_section(&mut self, s: usize, title: &str, dir: Vec<String>) -> usize {
        let ix = self.add_simple(s, title, dir, Body::Folder, None);
        let extra = &mut self.plans[ix].extra;
        extra.remove("isFolder");
        extra.insert("isSection".into(), Value::Bool(true));
        self.report.sections += 1;
        ix
    }

    /// Pages for the folder `dir` of source `s`, under `parent`.
    fn folder(&mut self, s: usize, src: &Source, dir: &[String], parent: Option<usize>, progress: &Progress) -> Result<()> {
        progress.check()?;
        let depth = dir.len() + 1;
        let here = |p: &Vec<String>| p.len() == depth && p[..dir.len()] == *dir;
        let mds: Vec<Vec<String>> = src.files.iter().filter(|(p, k)| *k == FileKind::Md && here(p) && !self.done.contains(&key(s, p))).map(|(p, _)| p.clone()).collect();
        let csvs: Vec<Vec<String>> = src.files.iter().filter(|(p, k)| *k == FileKind::Csv && here(p)).map(|(p, _)| p.clone()).collect();
        let canvases: Vec<Vec<String>> = src.files.iter().filter(|(p, k)| *k == FileKind::Canvas && here(p)).map(|(p, _)| p.clone()).collect();
        let mut subdirs: Vec<Vec<String>> = Vec::new();
        let mut through: Vec<Vec<String>> = Vec::new();
        for d in src.dirs.iter().filter(|p| here(p)) {
            let k = (s, d.clone());
            if self.skip.contains(&k) {
                continue;
            }
            if is_bare_id(d.last().unwrap()) || self.transparent.contains(&k) {
                through.push(d.clone());
            } else {
                subdirs.push(d.clone());
            }
        }
        let mut used_dirs: Vec<String> = Vec::new();
        let has_pages = |d: &Vec<String>| src.files.iter().any(|(p, k)| *k != FileKind::Other && p.len() > d.len() && p[..d.len()] == d[..]);
        // How many pages and databases here share each title: newer Notion exports name a subpage folder by the
        // title alone, which only tells its page apart when the title is not shared.
        let mut shared: HashMap<String, usize> = HashMap::new();
        for r in &mds {
            *shared.entry(title_key(r.last().unwrap(), FileKind::Md).0).or_default() += 1;
        }
        let mut bases: Vec<String> = csvs
            .iter()
            .map(|r| {
                let st = stem_of(r.last().unwrap());
                st.strip_suffix("_all").unwrap_or(st).to_lowercase()
            })
            .collect();
        bases.sort();
        bases.dedup();
        // A database shares its title with a page that has not taken the folder (a page's links point into
        // its subpage folder): the folder holds the database's rows, so only other databases count.
        let mut shared_db: HashMap<String, usize> = HashMap::new();
        for b in &bases {
            *shared.entry(strip_notion_id(b).0.to_string()).or_default() += 1;
            *shared_db.entry(strip_notion_id(b).0.to_string()).or_default() += 1;
        }
        let named = |n: &str, used: &[String]| subdirs.iter().find(|d| d.last().is_some_and(|x| x.eq_ignore_ascii_case(n)) && !used.contains(&d.last().unwrap().to_lowercase())).cloned();
        // The subpage folder of `stem` (a file's stem, Notion id included): named like it, or like its title
        // when no other page here has that title.
        let pair = |stem: &str, used: &[String], shared: &HashMap<String, usize>| {
            named(stem, used).or_else(|| {
                let (t, id) = strip_notion_id(stem);
                // Of pages with the same title: `Title 1ab8-8110`, the ends of the id.
                if id {
                    let n = &stem[stem.len() - 32..];
                    if let Some(d) = named(&format!("{t} {}-{}", &n[..4], &n[28..]), used) {
                        return Some(d);
                    }
                }
                // (Notion does not write some signs, «’», the same in a folder and in a file)
                let letters = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
                let alike = || {
                    let t = letters(t);
                    let mut same = subdirs.iter().filter(|d| !t.is_empty() && d.last().is_some_and(|x| letters(x) == t && !used.contains(&x.to_lowercase()) && !shared.contains_key(&x.to_lowercase())));
                    same.next().filter(|_| same.next().is_none()).cloned()
                };
                (id && shared.get(&t.to_lowercase()) == Some(&1)).then(|| named(t, used).or_else(alike)).flatten()
            })
        };
        for rel in mds {
            if let Some(ix) = self.add_md(s, src, &rel, parent) {
                progress.step();
                let stem = stem_of(rel.last().unwrap());
                // A title shared by several pages: the folder goes with the page whose links point into it.
                let d = pair(stem, &used_dirs, &shared).or_else(|| {
                    let (t, id) = strip_notion_id(stem);
                    let Body::Md(text) = &self.plans[ix].body else { return None };
                    let d = named(t, &used_dirs).filter(|_| id)?;
                    decode_percent(text).contains(&format!("{}/", d.last().unwrap())).then_some(d)
                });
                if let Some(d) = d {
                    used_dirs.push(d.last().unwrap().to_lowercase());
                    self.folder(s, src, &d, Some(ix), progress)?;
                }
            }
        }
        // Notion databases: `Name <id>.csv` and/or `Name <id>_all.csv` (every row), and a folder of row pages
        // named `Name <id>/` or, in newer exports, `Name/`.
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
            if let Some(n) = notion_id(&base) {
                self.index.by_notion_id.insert(n.clone(), ix);
                self.plans[ix].notion_id = Some(n);
            }
            self.report.databases += 1;
            progress.step();
            if let Some(d) = pair(&base, &used_dirs, &shared_db) {
                used_dirs.push(d.last().unwrap().to_lowercase());
                self.folder(s, src, &d, Some(ix), progress)?;
            }
        }
        for rel in canvases {
            if self.add_canvas(s, src, &rel, parent).is_some() {
                progress.step();
            }
        }
        for d in subdirs {
            let n = d.last().unwrap().to_lowercase();
            if used_dirs.contains(&n) || !has_pages(&d) {
                continue;
            }
            let (title, notion) = strip_notion_id(d.last().unwrap());
            self.report.notion |= notion;
            if src.obsidian.is_some() {
                // Folder note: `Name/Name.md` is the page of the folder `Name` (the plugin of that name, and
                // what many vaults do); the rest of the folder goes under it.
                let note = src.files.iter().find(|(p, k)| *k == FileKind::Md && p.len() == d.len() + 1 && p[..d.len()] == d[..] && stem_of(p.last().unwrap()).eq_ignore_ascii_case(d.last().unwrap())).map(|(p, _)| p.clone());
                if let Some(note) = note
                    && let Some(ix) = self.add_md(s, src, &note, parent)
                {
                    progress.step();
                    self.done.insert(key(s, &note));
                    self.folder(s, src, &d, Some(ix), progress)?;
                    continue;
                }
            }
            let ix = self.add_simple(s, title, d.clone(), Body::Folder, parent);
            if src.obsidian.is_some() {
                self.plans[ix].extra.insert("isFolder".into(), Value::Bool(true));
            }
            self.folder(s, src, &d, Some(ix), progress)?;
        }
        for d in through {
            self.folder(s, src, &d, parent, progress)?;
        }
        Ok(())
    }
}

// ------------------------------------------------------------------ Notion row properties

/// What is known of a Notion database besides its CSV.
#[derive(Default)]
struct RowsOf {
    /// The page of each row.
    pages: Vec<Option<usize>>,
    /// What its numbers are of, by the name of the column.
    units: Vec<(String, String)>,
    /// What the relations of others call it.
    group: String,
    types: crate::notion_props::Types,
}

/// The property block of Notion pages (see `notion_props`) becomes the page's `properties`. Rows
/// of a database (the CSV is the parent) take their types and options from the CSV; other Notion
/// pages with a block, from the blocks of their siblings. The CSVs are left ready to be read as
/// databases (see `notion_rows`); returned: what is known of each, by its place in `plans`.
fn notion_properties(plans: &mut [Plan], notes: &mut Tally) -> HashMap<usize, RowsOf> {
    use crate::notion_props::{Schema, Types, take_block, type_of};
    use crate::notion_rows::{Edits, RowPage, file_items, pages_of_rows};
    use folio_store::related::{ROW_OF, row_of};
    let header_of = |plans: &[Plan], i: usize| -> Option<Vec<String>> {
        match &plans[plans[i].parent?].body {
            Body::Csv(rows) => rows.first().cloned(),
            _ => None,
        }
    };
    let mut lines: HashMap<usize, Vec<(String, String)>> = HashMap::new();
    // The types the pages say, by the page (or database) they are in.
    let mut told: HashMap<Option<usize>, Types> = HashMap::new();
    for i in 0..plans.len() {
        let props = std::mem::take(&mut plans[i].html_props);
        if !props.is_empty() {
            let types = told.entry(plans[i].parent).or_default();
            for (name, ty, _) in &props {
                if let Some(t) = type_of(ty) {
                    types.insert(name.to_lowercase(), t);
                }
            }
            lines.insert(i, props.into_iter().filter(|p| !p.2.is_empty()).map(|(name, _, value)| (name, value)).collect());
            continue;
        }
        if !plans[i].notion || plans[i].has_fm_title || plans[i].extra.contains_key("properties") {
            continue;
        }
        let header = header_of(plans, i);
        let Body::Md(text) = &plans[i].body else { continue };
        let Some((props, body)) = take_block(text, header.as_deref()) else { continue };
        plans[i].body = Body::Md(body);
        lines.insert(i, props);
    }
    // The databases: the page of each row (with what the export wrote), then the columns.
    let mut kids: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, p) in plans.iter().enumerate() {
        if let Some(parent) = p.parent {
            kids.entry(parent).or_default().push(i);
        }
    }
    let mut tables: HashMap<usize, RowsOf> = HashMap::new();
    for i in 0..plans.len() {
        let Body::Csv(table) = &mut plans[i].body else { continue };
        if table.is_empty() {
            continue;
        }
        let mut rows = std::mem::take(table);
        let mut header = rows.remove(0);
        let mine: Vec<RowPage> = kids.get(&i).into_iter().flatten().map(|&k| RowPage { ix: k, title: &plans[k].title, props: lines.get(&k) }).collect();
        let pages = pages_of_rows(&header, &rows, &mine);
        // The pages in the order of the rows.
        for (n, k) in pages.iter().enumerate().filter_map(|(n, k)| Some((n, (*k)?))) {
            plans[k].order.get_or_insert(n as i64);
        }
        let types = told.get(&Some(i)).cloned().unwrap_or_default();
        let e = Edits::of(false, &header, &rows, &types, notes);
        e.table(&mut header, &mut rows);
        tables.insert(i, RowsOf { pages, units: e.units(), group: folio_store::new_sync_group(), types });
        rows.insert(0, header);
        plans[i].body = Body::Csv(rows);
    }
    // Parent → (page, its properties), in plan order.
    let mut groups: Vec<(Option<usize>, Vec<(usize, Vec<(String, String)>)>)> = Vec::new();
    let mut at: HashMap<Option<usize>, usize> = HashMap::new();
    for i in 0..plans.len() {
        let Some(props) = lines.remove(&i) else { continue };
        let parent = plans[i].parent;
        let g = *at.entry(parent).or_insert_with(|| {
            groups.push((parent, Vec::new()));
            groups.len() - 1
        });
        groups[g].1.push((i, props));
    }
    let order_of = |pages: &[(usize, Vec<(String, String)>)]| {
        // The pages' order of the properties: the longest list, then what others add.
        let mut order: Vec<String> = Vec::new();
        let mut by_len: Vec<&Vec<(String, String)>> = pages.iter().map(|p| &p.1).collect();
        by_len.sort_by_key(|p| std::cmp::Reverse(p.len()));
        for p in by_len {
            for (n, (k, _)) in p.iter().enumerate() {
                if !order.iter().any(|o| o.eq_ignore_ascii_case(k)) {
                    // (after the one it follows in its page)
                    let after = n.checked_sub(1).and_then(|n| order.iter().position(|o| o.eq_ignore_ascii_case(&p[n].0)));
                    order.insert(after.map_or(order.len(), |a| a + 1), k.clone());
                }
            }
        }
        order
    };
    let table_of = |plans: &[Plan], pages: &[(usize, Vec<(String, String)>)], order: &[String]| -> (Vec<String>, Vec<Vec<String>>) {
        let header: Vec<String> = std::iter::once(String::new()).chain(order.iter().cloned()).collect();
        let value = |props: &[(String, String)], k: &str| props.iter().find(|(pk, _)| pk.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone()).unwrap_or_default();
        let rows = pages.iter().map(|(i, props)| std::iter::once(plans[*i].title.clone()).chain(order.iter().map(|k| value(props, k))).collect()).collect();
        (header, rows)
    };
    let untold = Types::new();
    for t in tables.values() {
        for (n, k) in t.pages.iter().enumerate().filter_map(|(n, k)| Some((n, (*k)?))) {
            // The page of a row shows the row itself.
            plans[k].extra.insert(ROW_OF.into(), row_of(&t.group, &format!("r_{}", n + 1)));
        }
    }
    for (parent, mut pages) in groups {
        pages.retain(|(i, _)| !plans[*i].extra.contains_key(ROW_OF));
        if pages.is_empty() {
            continue;
        }
        let types = told.get(&parent).unwrap_or(&untold);
        let e = {
            let (header, rows) = table_of(plans, &pages, &order_of(&pages));
            Edits::of(true, &header, &rows, types, notes)
        };
        for (_, props) in &mut pages {
            e.props(props);
        }
        let order = order_of(&pages);
        // No table to hold the files of these pages: they go at the end of each page.
        for (i, props) in &pages {
            let files: Vec<&str> = props.iter().filter_map(|(_, v)| file_items(v)).flatten().collect();
            if let (Body::Md(text), false) = (&mut plans[*i].body, files.is_empty()) {
                for f in files {
                    let name = decode_percent(f.rsplit('/').next().unwrap_or(f)).replace(['[', ']'], " ");
                    text.push_str(&format!("\n\n[{name}]({f})"));
                }
                text.push('\n');
            }
        }
        let (header, rows) = table_of(plans, &pages, &order);
        let prefix = format!("notion-{}-", parent.map(|p| plans[p].id.split('-').next().unwrap_or("").to_string()).unwrap_or_else(|| "raiz".into()));
        let mut schema = Schema::build(&header, &rows, &order, &prefix, types);
        for (_, props) in &pages {
            schema.add_values(props);
        }
        for (i, props) in &pages {
            let v = schema.properties(props, &plans[*i].title, notes);
            plans[*i].extra.insert("properties".into(), v);
        }
        notes.add(&tr!("store-import-note-notion-row-props"), parent.map(|p| plans[p].title.as_str()));
    }
    tables
}

/// The subpages of a Notion page in the order the page shows them: Notion writes a link to each in its place.
fn notion_order(plans: &mut [Plan]) {
    let mut places: Vec<(usize, i64)> = Vec::new();
    let mut texts: HashMap<usize, HashMap<String, i64>> = HashMap::new();
    for (i, p) in plans.iter().enumerate() {
        let (Some(id), Some(parent), None) = (&p.notion_id, p.parent, p.order) else { continue };
        let Body::Md(text) = &plans[parent].body else { continue };
        // Every id in the parent's text, once: where it first is.
        let ids = texts.entry(parent).or_insert_with(|| {
            let mut ids = HashMap::new();
            let b = text.as_bytes();
            let mut run = 0;
            for (at, c) in b.iter().chain(b" ").enumerate() {
                if c.is_ascii_hexdigit() && !c.is_ascii_uppercase() {
                    run += 1;
                } else {
                    // (`Title%20<id>`: the `20` before it is part of the run)
                    if run >= 32 {
                        ids.entry(text[at - 32..at].to_string()).or_insert(at as i64);
                    }
                    run = 0;
                }
            }
            ids
        });
        if let Some(&at) = ids.get(id) {
            places.push((i, at));
        }
    }
    for (i, at) in places {
        plans[i].order = Some(at);
    }
}

/// Videos and songs Notion showed in the page come as a link alone in a line, its text the address.
fn show_players(blocks: &mut [Block]) {
    for b in blocks.iter_mut().filter(|b| b.kind == "paragraph") {
        let spans = folio_core::parse_inline(b.text.trim());
        if let [one] = spans.as_slice()
            && let Some(url) = &one.link
            && one.text.trim() == url.as_str()
            && crate::notion_rows::plays_inside(url)
        {
            b.extra.insert("url".into(), Value::String(url.clone()));
            b.kind = "embed".into();
            b.text = String::new();
        }
    }
}

/// Front-matter properties of an Obsidian vault: one schema for all the notes (Obsidian gives a property
/// name one type in the whole vault, <https://obsidian.md/help/Editing+and+formatting/Properties>), types
/// deduced from the values the way Notion rows are.
fn obsidian_properties(plans: &mut [Plan], notes: &mut Tally) {
    use crate::notion_props::Schema;
    let pages: Vec<usize> = (0..plans.len()).filter(|&i| !plans[i].fm_props.is_empty()).collect();
    if pages.is_empty() {
        return;
    }
    let mut order: Vec<String> = Vec::new();
    let mut by_len = pages.clone();
    by_len.sort_by_key(|&i| std::cmp::Reverse(plans[i].fm_props.len()));
    for i in by_len {
        for (k, _) in &plans[i].fm_props {
            if !order.iter().any(|o| o.eq_ignore_ascii_case(k)) {
                order.push(k.clone());
            }
        }
    }
    let header: Vec<String> = std::iter::once(String::new()).chain(order.iter().cloned()).collect();
    let rows: Vec<Vec<String>> = pages
        .iter()
        .map(|&i| std::iter::once(plans[i].title.clone()).chain(order.iter().map(|k| plans[i].fm_props.iter().find(|(pk, _)| pk.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone()).unwrap_or_default())).collect())
        .collect();
    let schema = Schema::build(&header, &rows, &order, "obsidian-", &Default::default());
    for &i in &pages {
        let v = schema.properties(&plans[i].fm_props, &plans[i].title, notes);
        plans[i].extra.insert("properties".into(), v);
    }
    notes.add(&tr!("store-import-note-obsidian-props"), None);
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
    /// A Notion export: a link to a page that is not imported says so in the summary.
    notion: bool,
    vault: Option<&'a Vault>,
}

fn absent() -> &'static str {
    folio_i18n::tr_static!("store-import-note-notion-absent")
}
fn not_chosen() -> &'static str {
    folio_i18n::tr_static!("store-import-note-notion-not-chosen")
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
        Some(self.keep(canon))
    }

    fn keep(&mut self, canon: PathBuf) -> Target {
        let n = match self.assets.by_path.get(&canon) {
            Some(&n) => n,
            None => {
                self.assets.list.push(canon.clone());
                self.assets.by_path.insert(canon, self.assets.list.len() - 1);
                self.assets.list.len() - 1
            }
        };
        Target::Asset { address: format!("{PENDING}{n};"), hash: Some(format!("pending:{n}")) }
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
            // A Notion page that is not imported is not a file to attach, nor is a canvas that was
            // not imported (a Folio export's: the page carries it).
            if (self.notion || p.last().is_some_and(|n| kind_of(n) == FileKind::Canvas)) && p.last().is_some_and(|n| note_name(n)) {
                continue;
            }
            if let Some(t) = self.asset(p) {
                return Some(t);
            }
        }
        None
    }

    /// Why a link to `parts` (a page file of a Notion export) leads nowhere.
    fn missing(&self, parts: &[String], outside: bool) -> Target {
        if !self.notion || parts.last().is_none_or(|n| !note_name(n)) {
            return Target::Drop;
        }
        let mut abs = self.src.root.clone();
        abs.extend(parts.iter().map(|c| component(c)));
        Target::Missing(if !outside && abs.is_file() { not_chosen() } else { absent() })
    }
}

impl Resolver for Links<'_> {
    /// A link to a page keeps the part it points at (`Note#^id`, `Note#Heading`) as a placeholder that
    /// [`commit`] turns into a link to the block.
    fn resolve(&mut self, dest: &str, wiki: bool) -> Target {
        // A web address of Notion to a page that came in the export: that page (its fragment is a block of Notion).
        if self.notion
            && let Some(&ix) = crate::notion_rows::page_in_url(dest.trim()).and_then(|id| self.index.by_notion_id.get(&id))
        {
            return self.page(ix);
        }
        match self.resolve_page(dest, wiki) {
            Target::Page(id) if !dest.trim().to_ascii_lowercase().starts_with("folio://") => Target::Page(format!("{id}{}", obsidian::pending_fragment(dest, wiki))),
            // (a database linked as `Name <id>.csv` when the export only has `Name <id>_all.csv`)
            Target::Missing(why) if self.notion => match self.by_file_id(dest) {
                Some(ix) => self.page(ix),
                None => Target::Missing(why),
            },
            t => t,
        }
    }

    fn embed(&mut self, dest: &str) -> Option<Embed> {
        self.embed_page(dest)
    }
}

impl Links<'_> {
    /// The page a relation points at: by its path or, wherever it is, by the Notion id in its name.
    fn relation(&mut self, path: &str) -> Option<String> {
        if let Target::Page(id) = self.resolve_page(path, false) {
            return Some(id);
        }
        self.by_file_id(path).map(|ix| self.plans[ix].0.clone())
    }

    /// The page or database whose Notion id is in the name of a file, wherever it is.
    fn by_file_id(&self, path: &str) -> Option<usize> {
        let path = decode_percent(path);
        let id = notion_id(stem_of(path.rsplit('/').next()?).trim_end_matches("_all"))?;
        self.index.by_notion_id.get(&id).copied()
    }

    /// A file of a database cell: where its path says or, as Notion writes some from another folder, the only
    /// file of the export whose path ends like it.
    fn cell_file(&mut self, path: &str) -> Option<(String, Option<String>)> {
        if let Target::Asset { address, hash } = self.resolve_page(path, false) {
            return Some((address, hash));
        }
        let parts: Vec<String> = decode_percent(path).split('/').filter(|c| !matches!(*c, "" | "." | "..")).map(component).collect();
        for cut in 0..parts.len() {
            let mut found = self.src.files.iter().filter(|(p, k)| *k == FileKind::Other && p.ends_with(&parts[cut..])).map(|(p, _)| p.clone());
            match (found.next(), found.next()) {
                (Some(p), None) => {
                    let Some(Target::Asset { address, hash }) = self.asset(&p) else { return None };
                    return Some((address, hash));
                }
                (Some(_), Some(_)) => return None,
                _ => {}
            }
        }
        None
    }

    fn resolve_page(&mut self, dest: &str, wiki: bool) -> Target {
        let d = dest.trim();
        if wiki {
            let d = d.split('|').next().unwrap_or(d);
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
            // `gato.jpg` is not the note `gato`.
            let by_stem = self.index.by_stem.get(&last).or_else(|| if kind_of(&last) == FileKind::Md { self.index.by_stem.get(stem_of(&last)) } else { None });
            if let Some(&ix) = by_stem {
                return self.page(ix);
            }
            // The vault's attachment folder (app.json) before looking anywhere.
            if let Some(v) = self.vault {
                for mut d in v.attachment_dirs(self.dir) {
                    d.push(parts.last().unwrap().clone());
                    if let Some(t) = self.asset(&d) {
                        return t;
                    }
                }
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
            // (a link to a block of the old notebook keeps only its page: the blocks get new ids)
            let old = old.split('#').next().unwrap_or(old);
            return match self.index.old_ids.get(&decode_percent(old)) {
                Some(new) => Target::Page(new.clone()),
                None => Target::Url(d.to_string()),
            };
        }
        if let Some(p) = d.strip_prefix(crate::htmlin::INLINE).and_then(|n| self.index.inline.get(n.parse::<usize>().ok()?)).cloned() {
            return self.keep(p);
        }
        let scheme = d.find(':').is_some_and(|i| d[..i].chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) && i > 1);
        if scheme || d.starts_with(['/', '\\']) || d.get(1..2) == Some(":") || d.is_empty() {
            return Target::Drop;
        }
        let path = d.split(['?', '#']).next().unwrap_or("");
        let path = decode_percent(path);
        let mut parts: Vec<String> = self.dir.to_vec();
        let mut outside = false;
        for c in path.split(['/', '\\']) {
            match c {
                "" | "." => {}
                ".." => outside |= parts.pop().is_none(),
                c => parts.push(c.to_string()),
            }
        }
        if outside {
            return self.missing(&parts, true);
        }
        if let Some(t) = self.lookup(parts.clone()) {
            return t;
        }
        // Obsidian's «absolute» link format writes paths from the vault root, not from the note.
        if self.vault.is_some() {
            let root: Vec<String> = path.split(['/', '\\']).filter(|c| !matches!(*c, "" | "." | "..")).map(str::to_string).collect();
            if let Some(t) = self.lookup(root) {
                return t;
            }
        }
        self.missing(&parts, false)
    }

    fn embed_page(&mut self, dest: &str) -> Option<Embed> {
        self.vault?;
        let (name, frag) = obsidian::split_ref(dest);
        let last = name.rsplit('/').next().unwrap_or("");
        if last.is_empty() {
            return None;
        }
        let ext = last.rsplit_once('.').map(|(_, e)| e).filter(|e| (2..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric()));
        let file = ext.is_some() && kind_of(last) != FileKind::Md;
        match self.resolve_page(&name, true) {
            Target::Page(id) => {
                let (heading, block) = match frag {
                    Fragment::None => (None, None),
                    Fragment::Heading(h) => (Some(h), None),
                    Fragment::Block(b) => (None, Some(format!("@anchor:{}", b.to_lowercase()))),
                };
                Some(Embed::Page { id, heading, block })
            }
            Target::Drop | Target::Missing(_) if !file => Some(Embed::Missing(name)),
            _ => None,
        }
    }
}

/// A CSV (its header first) as a database: the name of each row links to its page when Notion exported one (the
/// old database format has no key for it: the link lives in the name's text), relations link to theirs, and the
/// files of a cell come with it.
fn csv_database(rows: Vec<Vec<String>>, known: &RowsOf, places: &HashMap<String, (String, String)>, links: &mut Links, refs: &mut Vec<(String, usize)>) -> folio_core::database::Database {
    use crate::notion_rows::{file_items, relation_items};
    use folio_core::database::{Database, PropType, View, ViewType};
    let link = |text: &str, to: String| crate::inline::to_folio(&[folio_core::Span { text: text.to_string(), marks: folio_core::Marks::default(), link: Some(to) }]);
    let mut rows = rows.into_iter();
    let header = rows.next().unwrap_or_default();
    let mut rows: Vec<Vec<String>> = rows.collect();
    // What the deduction of types cannot read is set aside, a mark that looks like nothing in its place.
    let mut aside: Vec<(usize, PropType, Vec<Value>)> = Vec::new();
    let mut targets: Vec<(usize, String)> = Vec::new();
    for c in 1..header.len() {
        let vals: Vec<&str> = rows.iter().map(|r| r.get(c).map(|v| v.trim()).unwrap_or("")).collect();
        let filled = || vals.iter().filter(|v| !v.is_empty());
        let told = known.types.get(&header[c].trim().to_lowercase()).copied();
        let relation = filled().any(|v| relation_items(v).iter().any(|i| i.1.is_some()));
        // Words that look like something else (a phone, «1/2») stay as they are.
        if !relation && told == Some("text") {
            aside.push((c, PropType::Text, vals.iter().map(|v| if v.is_empty() { Value::Null } else { Value::String(crate::inline::to_folio(&[folio_core::Span { text: v.to_string(), marks: folio_core::Marks::default(), link: None }])) }).collect()));
            continue;
        }
        if !relation && told.map_or_else(|| crate::notion_props::is_people(&header[c]), |t| t == "people") {
            aside.push((c, PropType::Person, vals.iter().map(|v| Value::Array(v.split(", ").map(str::trim).filter(|n| !n.is_empty()).map(|n| Value::String(n.into())).collect())).collect()));
            continue;
        }
        // The rows of one database of the export: a relation of Folio.
        if relation {
            let mut there: Option<String> = None;
            let rows_of: Option<Vec<Value>> = vals
                .iter()
                .map(|v| {
                    let mut ids = Vec::new();
                    for (_, path) in relation_items(v) {
                        let (group, row) = places.get(&links.relation(&path?)?)?;
                        if there.get_or_insert_with(|| group.clone()) != group {
                            return None;
                        }
                        ids.push(Value::String(row.clone()));
                    }
                    Some(Value::Array(ids))
                })
                .collect();
            if let (Some(cells), Some(group)) = (rows_of, there) {
                targets.push((c, if group == known.group { folio_core::database::LOCAL.into() } else { group }));
                aside.push((c, PropType::Relation, cells));
                continue;
            }
        }
        if !relation && (filled().next().is_none() || !filled().all(|v| file_items(v).is_some())) {
            continue;
        }
        let cells: Vec<Value> = vals
            .iter()
            .map(|v| {
                if relation {
                    let items = relation_items(v).into_iter().map(|(title, path)| match path.and_then(|p| links.relation(&p)) {
                        Some(id) => link(&title, format!("folio://open/{id}")),
                        None => crate::inline::to_folio(&[folio_core::Span { text: title, marks: folio_core::Marks::default(), link: None }]),
                    });
                    return Value::String(items.collect::<Vec<_>>().join(", "));
                }
                let items = file_items(v).unwrap_or_default().into_iter().map(|f| {
                    let name = decode_percent(f.rsplit('/').next().unwrap_or(f));
                    if f.starts_with("http") {
                        return Value::String(f.to_string());
                    }
                    match links.cell_file(f) {
                        Some((address, hash)) => {
                            refs.extend(hash.map(|h| (h, 0)));
                            Value::String(crate::cell_files::attachment_entry(&name, &address))
                        }
                        None => Value::String(name),
                    }
                });
                Value::Array(items.collect())
            })
            .collect();
        aside.push((c, if relation { PropType::Text } else { PropType::Files }, cells));
        for (n, r) in rows.iter_mut().enumerate() {
            if let Some(v) = r.get_mut(c).filter(|v| !v.trim().is_empty()) {
                *v = format!("\u{200b}{n}");
            }
        }
    }
    for (row, page) in rows.iter_mut().zip(&known.pages) {
        if let (Some(first), Some(k)) = (row.first_mut(), page) {
            let (id, title) = &links.plans[*k];
            let shown = if first.trim().is_empty() { title.trim() } else { first.trim() };
            *first = link(shown, format!("folio://open/{id}"));
        }
    }
    let mut db = Database::from_records(&header, &rows);
    for (c, ty, cells) in aside {
        let id = db.properties[c].id.clone();
        db.properties[c].ty = ty;
        db.properties[c].options.clear();
        for row in &mut db.rows {
            // (rows are named by their place in the file)
            if let Some(v) = row.id.strip_prefix("r_").and_then(|n| n.parse::<usize>().ok()).and_then(|n| cells.get(n.checked_sub(1)?)) {
                row.values.insert(id.clone(), v.clone());
            }
        }
    }
    for (c, name) in header.iter().enumerate().skip(1) {
        let ty = match known.types.get(&name.trim().to_lowercase()).copied() {
            Some("select" | "status") => PropType::Select,
            Some("multi_select") => PropType::MultiSelect,
            // (all of them different)
            None if db.properties[c].ty == PropType::Text && crate::notion_props::is_status(name) && rows.iter().filter_map(|r| r.get(c)).all(|v| v.chars().count() <= 40 && !v.contains(", ")) => PropType::Select,
            // (of an empty column)
            Some("number") if db.properties[c].ty == PropType::Text => PropType::Number,
            Some("date") if db.properties[c].ty == PropType::Text => PropType::Date,
            Some("checkbox") if db.properties[c].ty == PropType::Text => PropType::Checkbox,
            Some("url") if db.properties[c].ty == PropType::Text => PropType::Url,
            _ => continue,
        };
        let id = db.properties[c].id.clone();
        let empty = db.rows.iter().all(|r| r.values.get(&id).is_none_or(folio_core::database::value::is_empty_value));
        if matches!(ty, PropType::Select | PropType::MultiSelect) || empty {
            db.set_type(&id, ty);
        }
    }
    for (c, to) in targets {
        db.properties[c].relation_target = Some(to);
    }
    for (name, unit) in &known.units {
        if let Some(p) = db.properties.iter_mut().find(|p| &p.name == name && p.ty == PropType::Number) {
            p.unit = Some(unit.clone());
        }
    }
    // Dates with an end: a timeline too.
    let long = db.properties.iter().find(|p| p.ty == PropType::Date && db.rows.iter().any(|r| r.values.get(&p.id).and_then(Value::as_str).is_some_and(|v| v.contains('/')))).map(|p| p.id.clone());
    if let Some(p) = long {
        let mut v = View::new("v_timeline", ViewType::Timeline.label(), ViewType::Timeline);
        v.timeline_start = Some(p);
        db.views.push(v);
    }
    db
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

/// Extract the ZIPs of `sources` (see [`Unpacked`]); folders and files are kept as they are.
pub fn unpack(sources: &[PathBuf], limits: &Limits, temp_dir: Option<&Path>, progress: &Progress) -> Result<Unpacked> {
    let mut u = Unpacked { roots: Vec::new(), origins: Vec::new(), notes: Tally::default(), _temp: None };
    let mut stats = crate::zipx::Stats { entries: 0, bytes: 0 };
    for p in sources {
        progress.check()?;
        let root = if p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
            let base = match &u._temp {
                Some(t) => t.0.clone(),
                None => {
                    let d = temp_dir.map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir).join(format!("folio-import-{}", uuid::Uuid::new_v4().simple()));
                    fs::create_dir_all(&d)?;
                    u._temp = Some(TempDir(d.clone()));
                    d
                }
            };
            let dest = base.join(u.roots.len().to_string());
            fs::create_dir(&dest)?;
            crate::zipx::extract(p, &dest, limits, progress, &mut u.notes, 0, &mut stats)?;
            // A ZIP holding one folder (a zipped vault, a Folio or Notion export): that folder is the root.
            let top: Vec<_> = fs::read_dir(&dest)?.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).collect();
            // A vault zipped from inside (its `.obsidian` at the top) is already the root.
            let vault_at_top = dest.join(".obsidian").is_dir();
            match top.as_slice() {
                [only] if only.file_type()?.is_dir() && !vault_at_top => only.path(),
                _ => dest,
            }
        } else {
            fs::metadata(p)?;
            p.clone()
        };
        u.roots.push(root);
        u.origins.push(p.clone());
    }
    Ok(u)
}

fn prepare_inner(opts: &ImportOptions, progress: &Progress) -> Result<Prepared> {
    let t0 = Instant::now();
    let mut report = ImportReport::default();
    if opts.sources.is_empty() {
        bail!("{}", tr!("store-import-err-nothing"));
    }
    // Evernote's and OneNote's notebooks are first written as folders of Markdown pages, then read like any folder.
    let evernote = crate::evernote::convert_sources(&opts.sources, opts.temp_dir.as_deref(), &opts.limits, progress, &mut report.approximations, &mut report.skipped)?;
    report.evernote = evernote.notes;
    let onenote = crate::onenote::convert_sources(&evernote.sources, opts.temp_dir.as_deref(), &opts.limits, progress, &mut report.approximations, &mut report.skipped)?;
    report.onenote = onenote.pages;
    let unpacked = unpack(&onenote.sources, &opts.limits, opts.temp_dir.as_deref(), progress)?;
    report.skipped.merge(unpacked.notes.clone());
    let others = crate::others::convert(&unpacked.roots, &unpacked.origins, opts.temp_dir.as_deref(), &opts.limits, progress, &mut report.approximations, &mut report.skipped)?;
    (report.keep, report.trello) = (others.keep, others.trello);
    let mut sources: Vec<Source> = Vec::new();
    let mut origins: Vec<&Path> = Vec::new();
    for crate::others::Found { path: p, origin, rest } in &others.sources {
        progress.check()?;
        if p.is_dir() {
            let mut src = scan(p, &opts.limits, &mut report.skipped)?;
            if *rest {
                src.files.retain(|(p, k)| *k == FileKind::Md && p.last().is_some_and(|n| crate::word::is_word(n)));
                if src.files.is_empty() {
                    continue;
                }
            }
            sources.push(src);
        } else {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let k = if crate::word::is_word(&name) { FileKind::Md } else { kind_of(&name) };
            if k == FileKind::Other {
                let what = if crate::word::is_old_word(&name) { tr!("store-import-note-word-old") } else { tr!("store-import-note-other-files") };
                report.skipped.add(&what, Some(&name));
                continue;
            }
            let root = p.parent().filter(|d| !d.as_os_str().is_empty()).map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
            sources.push(Source { root_canon: fs::canonicalize(&root)?, root, files: vec![(vec![name], k)], dirs: Vec::new(), single: true, obsidian: None, from_api: false });
        }
        origins.push(origin);
    }
    let total: usize = sources.iter().map(|s| s.files.iter().filter(|f| f.1 != FileKind::Other).count()).sum();
    if total == 0 {
        bail!("{}", tr!("store-import-err-no-notes"));
    }
    progress.stage(&tr!("store-import-stage-reading"), total);
    let mut pl = Planner { plans: Vec::new(), index: Index::default(), limits: &opts.limits, report: &mut report, skip: Vec::new(), transparent: Vec::new(), done: Default::default(), temp: opts.temp_dir.as_deref() };
    let mut wrappers: Vec<usize> = Vec::new();
    let mut add_wrapper = |pl: &mut Planner, origin: &Path| {
        let title = match (&opts.wrapper_title, wrappers.is_empty()) {
            (Some(t), true) => t.clone(),
            _ => wrapper_title(origin),
        };
        let ix = pl.add_simple(usize::MAX, &title, Vec::new(), Body::Folder, None);
        wrappers.push(ix);
        ix
    };
    let chosen = |name: &str| opts.teamspaces.as_ref().is_none_or(|v| v.iter().any(|t| component(t).to_lowercase() == name.to_lowercase()));
    // Loose files share one wrapper.
    let mut loose_wrapper: Option<usize> = None;
    // Teamspaces not chosen: their files are not reported as left out.
    let mut left_out: Vec<(usize, String)> = Vec::new();
    for (s, src) in sources.iter().enumerate() {
        for (p, k) in &src.files {
            if *k == FileKind::Other {
                pl.index.by_name.entry(p.last().unwrap().to_lowercase()).or_insert((s, p.clone()));
            }
        }
        if src.single {
            let wrapper = match (opts.wrapper_title.is_some(), loose_wrapper) {
                (false, _) => None,
                (true, Some(w)) => Some(w),
                (true, None) => {
                    loose_wrapper = Some(add_wrapper(&mut pl, origins[s]));
                    loose_wrapper
                }
            };
            let rel = src.files[0].0.clone();
            match src.files[0].1 {
                FileKind::Md => {
                    pl.add_md(s, src, &rel, wrapper);
                }
                FileKind::Canvas => {
                    pl.add_canvas(s, src, &rel, wrapper);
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
            continue;
        }
        let teams = teamspaces_in(&src.files);
        left_out.extend(teams.iter().filter(|t| !chosen(&t.name)).map(|t| (s, t.name.clone())));
        let has_pages = |d: &str| src.files.iter().any(|(p, k)| *k != FileKind::Other && p.len() > 1 && p[0].eq_ignore_ascii_case(d));
        if teams.is_empty() || opts.teamspaces_flat {
            // Each chosen teamspace's pages join the top of the import; the others are left out.
            for t in &teams {
                let k = (s, vec![t.name.clone()]);
                if chosen(&t.name) { pl.transparent.push(k) } else { pl.skip.push(k) }
            }
            let wrapper = opts.wrapper_title.is_some().then(|| add_wrapper(&mut pl, origins[s]));
            pl.folder(s, src, &[], wrapper, progress)?;
            continue;
        }
        // One section per chosen teamspace with pages; what lies outside the teamspaces goes in a section too.
        pl.skip.extend(teams.iter().map(|t| (s, vec![t.name.clone()])));
        let outside = src.files.iter().any(|(p, k)| *k != FileKind::Other && !teams.iter().any(|t| p.len() > 1 && p[0] == t.name));
        if outside {
            let ix = pl.add_section(usize::MAX, &wrapper_title(origins[s]), Vec::new());
            pl.folder(s, src, &[], Some(ix), progress)?;
        }
        for t in teams.iter().filter(|t| chosen(&t.name) && has_pages(&t.name)) {
            let ix = pl.add_section(s, &t.name, vec![t.name.clone()]);
            pl.folder(s, src, &[t.name.clone()], Some(ix), progress)?;
        }
    }
    if !pl.plans.iter().any(|p| !matches!(p.body, Body::Folder)) {
        bail!("{}", tr!("store-import-err-no-notes-chosen"));
    }
    let Planner { mut plans, index, .. } = pl;
    let notion: Vec<bool> = sources.iter().map(|s| is_notion(&s.files)).collect();
    let mut tables = notion_properties(&mut plans, &mut report.approximations);
    // The database and the row each page is of.
    let places: HashMap<String, (String, String)> = tables.values().flat_map(|t| t.pages.iter().enumerate().filter_map(|(n, k)| Some((plans[(*k)?].id.clone(), (t.group.clone(), format!("r_{}", n + 1)))))).collect();
    notion_order(&mut plans);
    obsidian_properties(&mut plans, &mut report.approximations);
    for src in sources.iter().filter(|s| s.obsidian.is_some()) {
        report.obsidian = true;
        let v = src.obsidian.as_ref().unwrap();
        let has = |f: &str| src.dirs.iter().any(|d| d.join("/").eq_ignore_ascii_case(f.trim_matches('/')));
        if let Some(t) = v.templates.as_deref().filter(|t| has(t)) {
            report.vault_notes.push(tr!("store-import-vault-templates", folder = t));
        }
        if let Some(t) = v.daily.as_deref().filter(|t| has(t)) {
            report.vault_notes.push(tr!("store-import-vault-daily", folder = t));
        }
    }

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
    // `^id` marks: (page id, lower-case id) → block index; and the embeds that point at one.
    let mut anchors: HashMap<(String, String), usize> = HashMap::new();
    let mut wanted: Vec<(String, usize, Map<String, Value>, String)> = Vec::new();
    let mut link_fixups: Vec<(String, usize)> = Vec::new();
    for &i in &seq {
        progress.check()?;
        let p = &mut plans[i];
        let (mut blocks, refs) = match std::mem::replace(&mut p.body, Body::Folder) {
            Body::Md(text) => {
                let src = &sources[p.src];
                let mut links = Links { s: p.src, src, dir: &p.dir, index: &index, plans: &ids, assets: &mut assets, notion: notion[p.src], vault: src.obsidian.as_ref() };
                let parsed = crate::mdin::parse(&text, &mut links);
                report.approximations.merge(parsed.notes);
                let mut blocks = parsed.blocks;
                let mut refs = parsed.refs;
                if notion[p.src] {
                    show_players(&mut blocks);
                }
                for b in blocks.iter_mut().filter(|b| b.kind == "canvas") {
                    remap_canvas_pages(b, &index.old_ids);
                }
                let mut marks = obsidian::strip_anchors(&mut blocks, &mut refs);
                if src.obsidian.is_some() {
                    for _ in 0..obsidian::tasks_fields(&mut blocks) {
                        report.approximations.add(&tr!("store-import-note-tasks-plugin"), None);
                    }
                }
                // Notion (and many notes) start with the title as a heading (any capitalisation: «nota.md» → «# Nota»).
                if !p.has_fm_title && blocks.first().is_some_and(|b| b.kind == "h1" && crate::inline::plain(&b.text).trim().to_lowercase() == p.title.trim().to_lowercase()) {
                    blocks.remove(0);
                    refs = refs.into_iter().filter(|r| r.1 > 0).map(|(h, ix)| (h, ix - 1)).collect();
                    marks = marks.into_iter().filter(|m| m.1 > 0).map(|(h, ix)| (h, ix - 1)).collect();
                }
                for (id, ix) in marks {
                    anchors.entry((p.id.clone(), id)).or_insert(ix);
                }
                for (ix, b) in blocks.iter().enumerate() {
                    if b.text.contains(obsidian::PENDING_BLOCK) || b.text.contains(obsidian::PENDING_HEADING) {
                        link_fixups.push((p.id.clone(), ix));
                    }
                }
                for (ix, b) in blocks.iter_mut().enumerate().filter(|(_, b)| b.kind == "pageEmbed") {
                    if let Ok(Value::Object(mut m)) = serde_json::from_str::<Value>(&b.text)
                        && let Some(a) = m.get("blockId").and_then(Value::as_str).and_then(|a| a.strip_prefix("@anchor:")).map(str::to_string)
                    {
                        m.remove("blockId");
                        b.text = Value::Object(m.clone()).to_string();
                        wanted.push((p.id.clone(), ix, m, a));
                    }
                }
                (blocks, refs)
            }
            Body::Canvas(text) => {
                let src = &sources[p.src];
                let links = std::cell::RefCell::new(Links { s: p.src, src, dir: &p.dir, index: &index, plans: &ids, assets: &mut assets, notion: false, vault: src.obsidian.as_ref() });
                let refs = std::cell::RefCell::new(Vec::new());
                let resolve = |path: &str| -> crate::jsoncanvas::Resolved {
                    use crate::jsoncanvas::Resolved;
                    let parts: Vec<&str> = path.split(['/', '\\']).filter(|c| !c.is_empty()).collect();
                    let Some(name) = parts.last().map(|n| n.to_string()) else { return Resolved::Missing };
                    match links.borrow_mut().resolve(path, true) {
                        Target::Page(id) => Resolved::Page { title: ids.iter().find(|(i, _)| *i == id).map(|(_, t)| t.clone()).unwrap_or_default(), id },
                        Target::Asset { address, hash } => {
                            if let Some(h) = hash {
                                refs.borrow_mut().push((h, 0));
                            }
                            let mut abs = src.root.clone();
                            abs.extend(&parts);
                            let size = fs::metadata(&abs).ok().map(|m| m.len());
                            Resolved::Attachment { image: crate::mdin::media_kind(&name) == "image", path: address, name, size }
                        }
                        _ => Resolved::Missing,
                    }
                };
                match crate::jsoncanvas::from_json_canvas(&text, &resolve) {
                    Ok(c) => {
                        report.canvases += 1;
                        for m in &c.missing {
                            report.skipped.add(&tr!("store-import-note-canvas-files"), Some(m));
                        }
                        let mut extra = Map::new();
                        // Like Obsidian: the canvas is the whole page.
                        extra.insert("fullPage".into(), Value::Bool(true));
                        let block = Block { id: String::new(), kind: "canvas".into(), text: c.canvas, depth: 0, checked: None, extra };
                        (vec![block], refs.into_inner())
                    }
                    Err(e) => {
                        folio_log::warn("import: a .canvas file could not be read", &[("error", folio_log::err(&e))]);
                        report.skipped.add(&tr!("store-import-note-canvas-unreadable"), Some(&p.title));
                        (Vec::new(), Vec::new())
                    }
                }
            }
            Body::Csv(rows) => {
                // A Notion database becomes a database block; the row pages stay as its subpages.
                let known = tables.remove(&i).unwrap_or_default();
                let mut refs = Vec::new();
                let mut links = Links { s: p.src, src: &sources[p.src], dir: &p.dir, index: &index, plans: &ids, assets: &mut assets, notion: notion[p.src], vault: None };
                let db = csv_database(rows, &known, &places, &mut links, &mut refs);
                let mut extra = Map::new();
                if !known.group.is_empty() {
                    extra.insert(folio_store::SYNC_GROUP.into(), known.group.clone().into());
                }
                let block = Block { id: String::new(), kind: "database".into(), text: db.encode(), depth: 0, checked: None, extra };
                report.approximations.add(&tr!("store-import-note-notion-databases"), Some(&p.title));
                (vec![block], refs)
            }
            Body::Folder => (Vec::new(), Vec::new()),
        };
        for b in &mut blocks {
            b.id.clear();
        }
        let mut refs = refs;
        page_pictures(&mut plans[i], &sources, &index, &ids, &mut assets, &notion, &mut refs);
        let p = &plans[i];
        let parent = p.parent.map(|pi| plans[pi].id.clone()).or_else(|| opts.parent.clone());
        pages.push(NewPage { id: p.id.clone(), parent, title: p.title.clone(), emoji: p.emoji.clone(), extra: p.extra.clone(), blocks, attachment_refs: refs });
        progress.step();
    }
    // Files in the import that no note links to.
    let used: std::collections::HashSet<&PathBuf> = assets.list.iter().collect();
    for (s, src) in sources.iter().enumerate() {
        for (p, k) in &src.files {
            if *k == FileKind::Other && !src.single && !(notion[s] && (p.last().is_some_and(|n| n.eq_ignore_ascii_case("index.html")) || index.faces.contains(&folder_and_name(p)))) && !left_out.iter().any(|(ls, d)| *ls == s && p.len() > 1 && p[0] == *d) {
                let mut abs = src.root.clone();
                abs.extend(p);
                if fs::canonicalize(&abs).map(|c| !used.contains(&c)).unwrap_or(true) {
                    let name = p.last().map(String::as_str);
                    let what = if name.is_some_and(crate::word::is_old_word) { tr!("store-import-note-word-old") } else { tr!("store-import-note-unlinked-files") };
                    report.skipped.add(&what, name);
                }
            }
        }
    }
    let mut fixups = Vec::new();
    for (page, block, json, anchor) in wanted {
        let target = json.get("pageId").and_then(Value::as_str).unwrap_or("").to_string();
        match anchors.get(&(target.clone(), anchor.clone())) {
            Some(&target_block) => fixups.push(Fixup { page, block, target_page: target, target_block, json }),
            None => report.approximations.add(&tr!("store-import-note-block-ref-missing"), None),
        }
    }
    let wrappers = wrappers.iter().map(|&w| plans[w].id.clone()).collect();
    Ok(Prepared { pages, assets: assets.list, report, wrappers, old_ids: index.old_ids, under_parent: opts.parent.is_some(), _unpacked: unpacked, _onenote: onenote, _evernote: evernote, _others: others, _inline: index.inline_dir, fixups, link_fixups, anchors, t0 })
}

/// The cover and the icon of a page of Notion's HTML export that are files of the export.
fn page_pictures(p: &mut Plan, sources: &[Source], index: &Index, ids: &[(String, String)], assets: &mut Assets, notion: &[bool], refs: &mut Vec<(String, usize)>) {
    let Some(src) = sources.get(p.src).filter(|s| notion[p.src] || s.from_api) else { return };
    let mut links = Links { s: p.src, src, dir: &p.dir, index, plans: ids, assets, notion: true, vault: None };
    let mut file = |at: &str| match links.resolve(at, false) {
        Target::Asset { address, hash } => {
            refs.extend(hash.map(|h| (h, 0)));
            Some(address)
        }
        _ => None,
    };
    if let Some(at) = p.emoji.clone().filter(|e| e.contains('/')) {
        p.emoji = file(&at);
    }
    let cover = p.extra.get("cover").and_then(|c| c.get("value")).and_then(Value::as_str).filter(|v| !v.starts_with("http")).map(str::to_string);
    if let Some(at) = cover {
        match file(&at) {
            Some(a) => p.extra.insert("cover".into(), serde_json::json!({"kind": "image", "value": a})),
            None => p.extra.remove("cover"),
        };
    }
}

/// A canvas of a Folio export: its page cards point at the pages' new ids.
fn remap_canvas_pages(b: &mut Block, old: &HashMap<String, String>) {
    use folio_core::canvas::{CanvasData, NodeType};
    let Ok(mut d) = CanvasData::parse(&b.text) else { return };
    let mut changed = false;
    for n in d.nodes.iter_mut().filter(|n| n.ty == NodeType::Page) {
        if let Some(new) = n.page_id().and_then(|id| old.get(id)).cloned() {
            n.set_ex("pageId", Some(new));
            changed = true;
        }
    }
    if changed {
        b.text = d.encode();
    }
}

/// An image block (or a file link) that points at an imported file the block kind does not fit: `![[doc.pdf]]`
/// is a file, `![[song.mp3]]` audio.
fn retype_media(b: &mut Block) {
    if !matches!(b.kind.as_str(), "image" | "file") {
        return;
    }
    let url = b.extra.get("url").and_then(Value::as_str).unwrap_or("").to_string();
    let addr = if url.is_empty() { b.text.trim().to_string() } else { url.clone() };
    if !addr.starts_with("attachments/") {
        return;
    }
    let kind = crate::mdin::media_kind(&addr);
    if kind == b.kind {
        return;
    }
    if url.is_empty() {
        b.extra.insert("url".into(), Value::String(addr.clone()));
        b.text = String::new();
    }
    b.kind = kind.into();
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
    progress.stage(&tr!("store-import-stage-attachments"), prep.assets.len());
    let mut addr: Vec<Option<String>> = Vec::with_capacity(prep.assets.len());
    let mut hashes: Vec<Option<String>> = Vec::with_capacity(prep.assets.len());
    for p in &prep.assets {
        progress.check()?;
        let size = fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if size > limits.max_file_bytes {
            folio_log::warn("import: attachment too large, skipped", &[("bytes", size.into()), ("limit", limits.max_file_bytes.into())]);
            report.skipped.add(&tr!("store-import-note-attachments-too-big"), Some(&name));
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
                    report.skipped.add(&tr!("store-import-note-attachments-unreadable"), Some(&name));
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
        page.emoji = page.emoji.take().map(|e| patch(&e, &addr)).filter(|e| !e.is_empty());
        if page.extra.get("cover").is_some_and(|c| c.to_string().contains(PENDING)) {
            let c: Value = serde_json::from_str(&patch(&page.extra["cover"].to_string(), &addr))?;
            if c["value"] == "" { page.extra.remove("cover") } else { page.extra.insert("cover".into(), c) };
        }
        page.attachment_refs = std::mem::take(&mut page.attachment_refs)
            .into_iter()
            .filter_map(|(h, ix)| {
                let n: usize = h.strip_prefix("pending:")?.parse().ok()?;
                Some((hashes.get(n)?.clone()?, ix))
            })
            .collect();
    }
    for page in &mut prep.pages {
        for b in &mut page.blocks {
            retype_media(b);
        }
    }
    let gather = fit_sections(store, &mut prep, &mut report)?;
    // Open a page with content afterwards, not a section or a folder.
    let plain = |p: &&NewPage| !["isSection", "isFolder"].iter().any(|k| p.extra.get(*k) == Some(&Value::Bool(true)));
    report.first_page = prep.pages.iter().find(plain).or(prep.pages.first()).map(|p| p.id.clone());
    progress.stage("Guardando", prep.pages.len());
    progress.check()?;
    let blocks = store.insert_pages_gathering(&prep.pages, gather.as_deref(), &|| progress.is_cancelled()).map_err(|e| if progress.is_cancelled() { anyhow::anyhow!(crate::Cancelled) } else { e })?;
    // Embeds of one block: now the blocks have their ids.
    let mut cache: HashMap<String, Vec<String>> = HashMap::new();
    let mut ids = |store: &Store, page: &str| -> Vec<String> { cache.entry(page.to_string()).or_insert_with(|| store.load_blocks(page).map(|b| b.into_iter().map(|b| b.id).collect()).unwrap_or_default()).clone() };
    for f in &prep.fixups {
        let (embed, target) = (ids(store, &f.page).get(f.block).cloned(), ids(store, &f.target_page).get(f.target_block).cloned());
        let (Some(embed), Some(target)) = (embed, target) else { continue };
        let mut json = f.json.clone();
        json.insert("blockId".into(), Value::String(target));
        if let Err(e) = store.update_block_text(&f.page, &embed, &Value::Object(json).to_string()) {
            folio_log::warn("import: could not point a page embed at its block", &[("error", folio_log::err(&e))]);
        }
    }
    fix_block_links(store, &prep, &mut report);
    report.pages = prep.pages.len();
    report.blocks = blocks;
    report.elapsed = prep.t0.elapsed();
    Ok(report)
}

/// Links to a block (`Note#^id`) or a heading (`Note#Heading`): the placeholder becomes the block's id now that
/// the blocks have one; a part that is not there leaves a link to the page.
fn fix_block_links(store: &mut Store, prep: &Prepared, report: &mut ImportReport) {
    let mut cache: HashMap<String, Vec<Block>> = HashMap::new();
    let mut lost = 0usize;
    let mut writes: Vec<(String, String, String)> = Vec::new();
    for (page, ix) in &prep.link_fixups {
        let blocks = cache.entry(page.clone()).or_insert_with(|| store.load_blocks(page).unwrap_or_default());
        let Some(b) = blocks.get(*ix) else { continue };
        let (id, text) = (b.id.clone(), b.text.clone());
        let new = crate::inline::rewrite_links(&text, |u| {
            let (base, frag) = obsidian::split_pending(u)?;
            let target = crate::names::decode_percent(base.strip_prefix("folio://open/")?);
            let blocks = cache.entry(target.clone()).or_insert_with(|| store.load_blocks(&target).unwrap_or_default());
            let found = match &frag {
                obsidian::Fragment::Block(a) => prep.anchors.get(&(target.clone(), a.to_lowercase())).and_then(|&i| blocks.get(i)),
                obsidian::Fragment::Heading(h) => {
                    let h = h.trim().to_lowercase();
                    blocks.iter().find(|b| matches!(b.kind.as_str(), "h1" | "h2" | "h3") && crate::inline::plain(&b.text).trim().to_lowercase() == h)
                }
                obsidian::Fragment::None => None,
            };
            Some(match found {
                Some(b) => format!("{base}#{}", crate::names::encode_path(&b.id)),
                None => {
                    lost += 1;
                    base.to_string()
                }
            })
        });
        if new != text {
            writes.push((page.clone(), id, new));
        }
    }
    for (page, id, text) in writes {
        if let Err(e) = store.update_block_text(&page, &id, &text) {
            folio_log::warn("import: could not point a link at its block", &[("error", folio_log::err(&e))]);
        }
    }
    if lost > 0 {
        report.approximations.add(&tr!("store-import-note-link-target-missing"), None);
    }
}

/// [`prepare`] then [`commit`].
pub fn import(store: &mut Store, opts: &ImportOptions, progress: &Progress) -> Result<ImportReport> {
    let prep = prepare(opts, progress)?;
    commit(store, prep, &opts.limits, progress)
}
