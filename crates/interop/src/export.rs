//! Export a page, a page with its subpages, or the whole notebook as Markdown, HTML, PDF or plain text, into a
//! folder or a ZIP. The folder tree mirrors the page tree: a page with subpages is `Name.md` plus a
//! folder `Name/` holding the subpages; attachments go to `adjuntos/` (`attachments/` in English) at the top.
//!
//! Nothing is left half-written: a failed or cancelled export removes what it wrote (the ZIP is
//! written under a temporary name and renamed at the end).

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use web_time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use folio_core::Block;
use folio_i18n::tr;
use folio_store::{AttachmentInfo, Store};
use serde_json::{Map, Value};

use crate::names::{Taken, relative, safe_file_name, safe_stem};
use crate::{Progress, Tally, frontmatter, iso_from_ms};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Markdown,
    Html,
    Pdf,
    Text,
}

impl ExportFormat {
    /// The built-in writer of a registered exporter (`folio_core::extensions`), by its id.
    pub fn of_exporter(id: &str) -> Option<ExportFormat> {
        use folio_core::extensions::ids;
        match id {
            ids::EXPORT_MARKDOWN => Some(ExportFormat::Markdown),
            ids::EXPORT_HTML => Some(ExportFormat::Html),
            ids::EXPORT_PDF => Some(ExportFormat::Pdf),
            ids::EXPORT_TEXT => Some(ExportFormat::Text),
            _ => None,
        }
    }

    /// The id it is registered under.
    pub fn exporter_id(self) -> &'static str {
        use folio_core::extensions::ids;
        match self {
            ExportFormat::Markdown => ids::EXPORT_MARKDOWN,
            ExportFormat::Html => ids::EXPORT_HTML,
            ExportFormat::Pdf => ids::EXPORT_PDF,
            ExportFormat::Text => ids::EXPORT_TEXT,
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            ExportFormat::Markdown => ".md",
            ExportFormat::Html => ".html",
            ExportFormat::Pdf => ".pdf",
            ExportFormat::Text => ".txt",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportScope {
    /// One page: `dest` is the file to write (`.md`, `.html`, `.pdf`, or `.zip`).
    Page(String),
    /// A page and its subpages: `dest` is a folder (a new subfolder is made in it) or a `.zip`.
    PageTree(String),
    /// Every page: `dest` is a folder (a new subfolder is made in it) or a `.zip`.
    Notebook,
}

#[derive(Debug, Clone)]
pub struct ExportOptions {
    pub format: ExportFormat,
    pub scope: ExportScope,
    pub dest: PathBuf,
    /// Write a ZIP (`dest` is the `.zip` file) instead of plain files.
    pub zip: bool,
    /// Name of the top folder for a notebook export.
    pub notebook_name: String,
}

#[derive(Debug, Clone, Default)]
pub struct ExportReport {
    pub pages: usize,
    pub blocks: usize,
    pub attachments: usize,
    pub bytes: u64,
    /// What was written: the file, the folder made, or the ZIP.
    pub output: PathBuf,
    pub approximations: Tally,
    pub skipped: Tally,
    pub elapsed: Duration,
}

struct Entry {
    id: String,
    title: String,
    emoji: Option<String>,
    extra: Map<String, Value>,
    /// Folder of the page's file (components relative to the export root).
    dir: Vec<String>,
    stem: String,
    order: usize,
}

/// Where the bytes go.
enum Sink {
    Folder { root: PathBuf, created: Vec<PathBuf>, made_root: bool },
    Zip { tmp: PathBuf, final_path: PathBuf, zip: Option<zip::ZipWriter<File>> },
}

impl Sink {
    fn write(&mut self, rel: &[String], data: &mut dyn Read) -> Result<u64> {
        match self {
            Sink::Folder { root, created, .. } => {
                let mut p = root.clone();
                for c in rel {
                    p.push(c);
                }
                if let Some(parent) = p.parent() {
                    fs::create_dir_all(parent)?;
                }
                let mut f = File::create(&p).with_context(|| tr!("store-export-err-create", path = p.display().to_string()))?;
                created.push(p);
                Ok(std::io::copy(data, &mut f)?)
            }
            Sink::Zip { zip, .. } => {
                let z = zip.as_mut().unwrap();
                let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(false);
                z.start_file(rel.join("/"), opts)?;
                Ok(std::io::copy(data, z)?)
            }
        }
    }

    fn finish(&mut self) -> Result<()> {
        if let Sink::Zip { tmp, final_path, zip } = self {
            zip.take().unwrap().finish()?.sync_all()?;
            fs::rename(&*tmp, &*final_path)?;
        }
        Ok(())
    }

    fn abort(&mut self) {
        match self {
            Sink::Folder { root, created, made_root } => {
                if *made_root {
                    let _ = fs::remove_dir_all(&*root);
                } else {
                    for p in created.iter().rev() {
                        let _ = fs::remove_file(p);
                    }
                }
            }
            Sink::Zip { tmp, zip, .. } => {
                zip.take();
                let _ = fs::remove_file(&*tmp);
            }
        }
    }
}

/// Attachments of the notebook by hash, original v1 name and canonical path.
pub(crate) struct Assets {
    by_hash: HashMap<String, AttachmentInfo>,
    by_v1: HashMap<String, String>,
    /// hash → path components of the exported copy.
    chosen: HashMap<String, Vec<String>>,
    taken: Taken,
    dir: Vec<String>,
}

impl Assets {
    pub(crate) fn new(atts: Vec<AttachmentInfo>, taken: Taken, dir: Vec<String>) -> Assets {
        Assets {
            by_v1: atts.iter().filter_map(|a| a.original_name.clone().map(|n| (n, a.hash.clone()))).collect(),
            by_hash: atts.into_iter().map(|a| (a.hash.clone(), a)).collect(),
            chosen: HashMap::new(),
            taken,
            dir,
        }
    }

    pub(crate) fn info_of(&self, address: &str) -> Option<&AttachmentInfo> {
        self.by_hash.get(&self.hash_of(address)?)
    }

    fn hash_of(&self, address: &str) -> Option<String> {
        if let Some(h) = folio_store::attachment_hash_from_path(address) {
            return self.by_hash.contains_key(&h).then_some(h);
        }
        let name = address.strip_prefix("attachments/").unwrap_or(address);
        self.by_v1.get(name).cloned()
    }

    fn path_of(&mut self, address: &str) -> Option<Vec<String>> {
        let h = self.hash_of(address)?;
        if let Some(p) = self.chosen.get(&h) {
            return Some(p.clone());
        }
        let info = &self.by_hash[&h];
        let name = info.original_name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| format!("{}{}", &h[..12], info.ext));
        let file = safe_file_name(&name, "archivo");
        let (stem, ext) = crate::names::split_ext(&file);
        let unique = self.taken.unique(stem, ext);
        let mut p = self.dir.clone();
        p.push(unique);
        self.chosen.insert(h, p.clone());
        Some(p)
    }
}

/// Links of one exported page (implements both the Markdown and the HTML/PDF needs).
pub(crate) struct PageLinks<'a> {
    dir: &'a [String],
    pages: &'a HashMap<String, Vec<String>>,
    assets: &'a mut Assets,
    pub(crate) store: &'a Store,
    /// Block ids a `pageEmbed` or a link to a block points at (Markdown: they get a `^id`; HTML: an anchor).
    embedded: &'a std::collections::HashSet<String>,
    /// Markdown: headings a link points at, by block id (the link names the heading: `Note.md#Heading`).
    headings: &'a HashMap<String, String>,
    /// PDF: the block ids of the page being written (a link to one of them jumps inside the PDF).
    pub(crate) here: std::collections::HashSet<String>,
    pub(crate) notes: &'a mut Tally,
    /// Markdown: canvas blocks go to `<stem>.canvas` files next to the page (`None`: other formats).
    stem: Option<&'a str>,
    /// The `.canvas` files of this page: path from the export root, JSON.
    canvases: Vec<(Vec<String>, String)>,
    /// A page to publish (`web.rs`): its files, instead of paths.
    pub(crate) web: Option<&'a mut crate::web::Files>,
}

impl crate::mdout::Links for PageLinks<'_> {
    fn embedded_block(&self, block_id: &str) -> bool {
        self.embedded.contains(block_id)
    }
    fn block_fragment(&self, block_id: &str) -> Option<String> {
        if let Some(h) = self.headings.get(block_id) {
            return Some(h.clone());
        }
        if !self.embedded.contains(block_id) {
            return None;
        }
        if self.web.is_some() {
            return Some(crate::web::anchor(block_id));
        }
        Some(if self.stem.is_some() { format!("^{}", crate::obsidian::anchor_name(block_id)) } else { block_id.to_string() })
    }
    fn page(&self, id: &str) -> Option<String> {
        if let Some(w) = &self.web {
            return w.pages.get(id).map(|n| format!("page-{n}"));
        }
        self.pages.get(id).map(|p| relative(self.dir, p))
    }
    fn canvas(&mut self, text: &str) -> Option<String> {
        use folio_core::canvas::NodeType;
        let stem = self.stem?;
        let pages = self.pages;
        let assets = std::cell::RefCell::new(&mut *self.assets);
        // Paths in a JSON Canvas go from the vault's root.
        let file_of = |n: &folio_core::canvas::Node| -> Option<String> {
            let p = match n.ty {
                NodeType::Page => pages.get(n.page_id()?)?.clone(),
                NodeType::Image => assets.borrow_mut().path_of(n.image_url.as_deref()?)?,
                NodeType::File => assets.borrow_mut().path_of(n.ex("file")?)?,
                _ => return None,
            };
            Some(p.join("/"))
        };
        let out = match crate::jsoncanvas::to_json_canvas(text, &file_of) {
            Ok(o) => o,
            Err(_) => return None,
        };
        if out.as_text > 0 {
            self.notes.add(&tr!("store-export-note-canvas-shapes"), None);
        }
        if out.strokes_left_out > 0 {
            self.notes.add(&tr!("store-export-note-canvas-strokes"), None);
        }
        // ponytail: `<stem> 2.canvas` could meet the canvas of a page called «<stem> 2»; rare enough.
        let n = self.canvases.len();
        let name = if n == 0 { format!("{stem}.canvas") } else { format!("{stem} {}.canvas", n + 1) };
        let mut rel = self.dir.to_vec();
        rel.push(name);
        let shown = rel.join("/");
        self.canvases.push((rel, out.json));
        Some(shown)
    }
    fn asset(&mut self, address: &str) -> Option<String> {
        if self.web.is_some() {
            let info = &self.assets.by_hash[&self.assets.hash_of(address)?];
            return self.web.as_mut()?.attachment(info).map(|n| format!("file-{n}"));
        }
        match self.assets.path_of(address) {
            Some(p) => Some(relative(self.dir, &p)),
            None => {
                self.notes.add(&tr!("store-export-note-missing-attachments"), Some(address));
                None
            }
        }
    }
}

impl<'a> PageLinks<'a> {
    pub(crate) fn on_web(&self) -> bool {
        self.web.is_some()
    }

    /// Is `u` a link out of the notebook that can be written?
    pub(crate) fn outside(&self, u: &str) -> bool {
        if self.web.is_some() { crate::web::outside(u) } else { crate::html::safe_href(u) }
    }

    /// What the `src` of a picture says: the picture itself, or its file among those of a published page.
    pub(crate) fn picture(&mut self, address: Option<&str>, mime: &str, bytes: Vec<u8>) -> String {
        use base64::Engine as _;
        if self.web.is_some() {
            let info = address.and_then(|a| self.assets.hash_of(a)).map(|h| &self.assets.by_hash[&h]);
            let w = self.web.as_mut().expect("on the web");
            let n = match info {
                Some(i) => w.attachment(i),
                None => w.add(String::new(), mime, crate::web::Data::Bytes(bytes)),
            };
            return format!("file-{}", n.unwrap_or(0));
        }
        format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
    }

    /// For a page to publish.
    pub(crate) fn for_web(store: &'a Store, web: &'a mut crate::web::Files, assets: &'a mut Assets, embedded: &'a std::collections::HashSet<String>, none: &'a HashMap<String, Vec<String>>, headings: &'a HashMap<String, String>, notes: &'a mut Tally) -> PageLinks<'a> {
        PageLinks { dir: &[], pages: none, assets, store, embedded, headings, here: Default::default(), notes, stem: None, canvases: Vec::new(), web: Some(web) }
    }
    /// Bytes of a picture (at most 40 MiB), for HTML and PDF.
    pub(crate) fn image_bytes(&mut self, address: &str) -> Option<Vec<u8>> {
        let h = self.assets.hash_of(address)?;
        if self.web.is_some() && self.assets.by_hash[&h].size > crate::web::MAX_FILE as u64 {
            self.web.as_mut()?.attachment(&self.assets.by_hash[&h]);
            return None;
        }
        if self.assets.by_hash[&h].size > 40 * 1024 * 1024 {
            self.notes.add(&tr!("store-export-note-big-images"), Some(address));
            return None;
        }
        self.store.read_attachment(&h).ok()
    }
}

pub(crate) fn collect(store: &Store, scope: &ExportScope) -> Result<Vec<(folio_core::PageTreeEntry, usize)>> {
    let tree = store.page_tree()?;
    let pick = |id: &str| -> Result<Vec<(folio_core::PageTreeEntry, usize)>> {
        let start = tree.iter().position(|e| e.meta.id == id).ok_or_else(|| anyhow!("{}", tr!("store-export-err-page-missing")))?;
        let d0 = tree[start].depth;
        let mut v = vec![(tree[start].clone(), 0)];
        for e in &tree[start + 1..] {
            if e.depth <= d0 {
                break;
            }
            v.push((e.clone(), 0));
        }
        Ok(v)
    };
    let mut v = match scope {
        ExportScope::Page(id) => pick(id)?.into_iter().take(1).collect(),
        ExportScope::PageTree(id) => pick(id)?,
        ExportScope::Notebook => tree.into_iter().map(|e| (e, 0)).collect(),
    };
    // Sibling position (for `order` in the front matter).
    let mut count: HashMap<Option<String>, usize> = HashMap::new();
    let ids: std::collections::HashSet<String> = v.iter().map(|(e, _)| e.meta.id.clone()).collect();
    for (e, o) in &mut v {
        let parent = e.meta.parent_id.clone().filter(|p| ids.contains(p));
        let c = count.entry(parent).or_default();
        *o = *c;
        *c += 1;
    }
    Ok(v)
}

/// Run an export. Reads through `store` only (a read connection is enough).
pub fn export(store: &Store, opts: &ExportOptions, progress: &Progress) -> Result<ExportReport> {
    let t0 = Instant::now();
    let scope = match &opts.scope {
        ExportScope::Page(_) => "page",
        ExportScope::PageTree(_) => "page with subpages",
        ExportScope::Notebook => "notebook",
    };
    folio_log::info("export: started", &[("format", folio_log::text(opts.format.exporter_id())), ("scope", scope.into()), ("zip", opts.zip.into()), ("dest", opts.dest.as_path().into())]);
    let r = export_inner(store, opts, progress);
    match &r {
        Ok(rep) => {
            folio_log::info("export: finished", &[("format", folio_log::text(opts.format.exporter_id())), ("pages", rep.pages.into()), ("blocks", rep.blocks.into()), ("attachments", rep.attachments.into()), ("bytes", rep.bytes.into()), ("output", rep.output.as_path().into()), ("ms", folio_log::since(t0))]);
            crate::log_tally("export: approximated in conversion", &rep.approximations);
            crate::log_tally("export: skipped", &rep.skipped);
        }
        Err(e) if e.is::<crate::Cancelled>() => folio_log::info("export: cancelled", &[("ms", folio_log::since(t0))]),
        Err(e) => folio_log::error("export: failed", &[("format", folio_log::text(opts.format.exporter_id())), ("dest", opts.dest.as_path().into()), ("error", folio_log::err(e)), ("ms", folio_log::since(t0))]),
    }
    r
}

fn export_inner(store: &Store, opts: &ExportOptions, progress: &Progress) -> Result<ExportReport> {
    let t0 = Instant::now();
    progress.stage("Preparando", 0);
    crate::table::forget();
    let picked = collect(store, &opts.scope)?;
    let ext = opts.format.ext();
    let single = matches!(opts.scope, ExportScope::Page(_));

    // Root folder name and where the files go.
    let root_name = match &opts.scope {
        ExportScope::Notebook => safe_stem(&opts.notebook_name, &tr!("store-export-notebook-name")),
        _ => safe_stem(&picked[0].0.meta.title, &tr!("common-untitled")),
    };
    let (mut sink, prefix, output): (Sink, Vec<String>, PathBuf) = if opts.zip {
        let tmp = opts.dest.with_extension("zip.part");
        let f = File::create(&tmp).with_context(|| tr!("store-export-err-create", path = tmp.display().to_string()))?;
        let prefix = if single { Vec::new() } else { vec![root_name.clone()] };
        (Sink::Zip { tmp, final_path: opts.dest.clone(), zip: Some(zip::ZipWriter::new(f)) }, prefix, opts.dest.clone())
    } else if single {
        let dir = opts.dest.parent().map(Path::to_path_buf).unwrap_or_default();
        (Sink::Folder { root: dir, created: Vec::new(), made_root: false }, Vec::new(), opts.dest.clone())
    } else {
        fs::create_dir_all(&opts.dest)?;
        let mut taken = Taken::new();
        for e in fs::read_dir(&opts.dest)?.flatten() {
            taken.reserve(&e.file_name().to_string_lossy());
        }
        let name = taken.unique(&root_name, "");
        let root = opts.dest.join(&name);
        fs::create_dir(&root)?;
        (Sink::Folder { root: root.clone(), created: Vec::new(), made_root: true }, Vec::new(), root)
    };

    let result = (|| -> Result<ExportReport> {
        // File paths of the pages.
        let ids: std::collections::HashSet<&str> = picked.iter().map(|(e, _)| e.meta.id.as_str()).collect();
        let mut taken_by_dir: HashMap<Vec<String>, Taken> = HashMap::new();
        // `adjuntos/` or `attachments/`, in the language of the interface at export time.
        let att_dir = tr!("names-export-attachments");
        let mut root_taken = Taken::new();
        root_taken.reserve(&att_dir);
        if single && !opts.zip {
            // Next to the chosen file: never overwrite what is already in the attachments folder.
            if let Ok(rd) = fs::read_dir(opts.dest.parent().unwrap_or(Path::new(".")).join(&att_dir)) {
                let mut t = Taken::new();
                for e in rd.flatten() {
                    t.reserve(&e.file_name().to_string_lossy());
                }
                taken_by_dir.insert(vec![att_dir.clone()], t);
            }
        }
        taken_by_dir.insert(Vec::new(), root_taken);
        let mut entries: Vec<Entry> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        for (e, order) in &picked {
            let m = &e.meta;
            let parent = m.parent_id.as_deref().filter(|p| ids.contains(p)).and_then(|p| index.get(p)).copied();
            let dir = match parent {
                Some(pi) => {
                    let mut d = entries[pi].dir.clone();
                    d.push(entries[pi].stem.clone());
                    d
                }
                None => Vec::new(),
            };
            let stem = if single && !opts.zip {
                opts.dest.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| safe_stem(&m.title, &tr!("common-untitled")))
            } else {
                taken_by_dir.entry(dir.clone()).or_default().unique(&safe_stem(&m.title, &tr!("common-untitled")), "")
            };
            index.insert(m.id.clone(), entries.len());
            entries.push(Entry { id: m.id.clone(), title: m.title.clone(), emoji: m.emoji.clone(), extra: m.extra.clone(), dir, stem, order: *order });
        }
        let pages: HashMap<String, Vec<String>> = entries
            .iter()
            .map(|e| {
                let mut p = e.dir.clone();
                p.push(format!("{}{ext}", e.stem));
                (e.id.clone(), p)
            })
            .collect();
        let atts = store.list_attachments()?;
        let mut assets = Assets::new(atts, taken_by_dir.remove(&vec![att_dir.clone()]).unwrap_or_default(), vec![att_dir.clone()]);
        let times = store.page_op_times().unwrap_or_default();
        let mut rep = ExportReport { output: output.clone(), ..Default::default() };
        let mut notes = Tally::default();
        progress.stage(&tr!("store-export-stage-pages"), entries.len());
        let mut pdf_fonts = None;
        // Blocks a page embed or a link points at get a `^id` in the Markdown (a heading is named by its
        // text instead) and an anchor in HTML.
        let mut embedded = std::collections::HashSet::new();
        let mut headings: HashMap<String, String> = HashMap::new();
        if matches!(opts.format, ExportFormat::Markdown | ExportFormat::Html) {
            let mut linked = std::collections::HashSet::new();
            let mut all_headings: HashMap<String, String> = HashMap::new();
            for e in &entries {
                for b in store.load_blocks(&e.id)? {
                    if b.kind == "pageEmbed" && opts.format == ExportFormat::Markdown {
                        embedded.extend(crate::obsidian::embed_fields(&b.text).2);
                    }
                    if matches!(b.kind.as_str(), "h1" | "h2" | "h3") {
                        all_headings.insert(b.id.clone(), crate::inline::plain(&b.text).trim().to_string());
                    }
                    if b.text.contains("folio://open/") {
                        crate::inline::rewrite_links(&b.text, |u| {
                            if let Some((_, frag)) = u.trim().strip_prefix("folio://open/").and_then(|r| r.split_once('#')).filter(|(_, f)| !f.is_empty()) {
                                linked.insert(crate::names::decode_percent(frag));
                            }
                            None
                        });
                    }
                }
            }
            for id in linked {
                match all_headings.remove(&id).filter(|h| !h.is_empty() && opts.format == ExportFormat::Markdown && !embedded.contains(&id)) {
                    Some(h) => {
                        headings.insert(id, h);
                    }
                    None => {
                        embedded.insert(id);
                    }
                }
            }
        }
        for e in &entries {
            progress.check()?;
            let mut blocks = store.load_blocks(&e.id)?;
            if opts.format != ExportFormat::Markdown && blocks.iter().any(|b| b.kind == "pageEmbed") {
                blocks = crate::obsidian::expand_embeds(store, blocks, &mut vec![e.id.clone()]);
            }
            let blocks = folio_core::columns::gather(blocks);
            let stem = (opts.format == ExportFormat::Markdown).then_some(e.stem.as_str());
            let mut links = PageLinks { dir: &e.dir, pages: &pages, assets: &mut assets, store, embedded: &embedded, headings: &headings, notes: &mut notes, stem, canvases: Vec::new(), here: Default::default(), web: None };
            crate::table::meet(store, &blocks);
            let bytes: Vec<u8> = match opts.format {
                ExportFormat::Markdown => {
                    let mut fm: Vec<(String, Value)> = vec![("title".into(), Value::String(e.title.clone())), ("id".into(), Value::String(e.id.clone()))];
                    if let Some(em) = folio_core::icon::text(e.emoji.as_deref()) {
                        fm.push(("emoji".into(), Value::String(em.to_string())));
                    }
                    let (c, u) = page_times(e, times.get(&e.id));
                    if let Some(c) = c {
                        fm.push(("created".into(), Value::String(c)));
                    }
                    if let Some(u) = u {
                        fm.push(("updated".into(), Value::String(u)));
                    }
                    fm.push(("order".into(), Value::from(e.order)));
                    let mut rest = e.extra.clone();
                    rest.remove("createdAt");
                    rest.remove("updatedAt");
                    // Tags as Obsidian and most Markdown tools read them; the importer takes them back.
                    // (Pages imported before kept them in `frontMatter`: those are written as they were.)
                    let has_tags = match rest.remove("tags") {
                        Some(tags) => {
                            fm.push(("tags".into(), tags));
                            true
                        }
                        None => false,
                    };
                    if let Some(Value::Object(fmx)) = rest.remove("frontMatter") {
                        for (k, v) in fmx {
                            if !matches!(k.as_str(), "title" | "id" | "emoji" | "created" | "updated" | "order" | "folio") && !(has_tags && k == "tags") {
                                fm.push((k, v));
                            }
                        }
                    }
                    if !rest.is_empty() {
                        fm.push(("folio".into(), Value::Object(rest)));
                    }
                    let mut s = frontmatter::write(&fm);
                    s.push_str(&crate::mdout::render(&blocks, &mut links));
                    s.into_bytes()
                }
                ExportFormat::Html => crate::html::page(&e.title, e.emoji.as_deref(), &blocks, &mut links).into_bytes(),
                ExportFormat::Text => crate::txt::page(&e.title, &crate::mdout::render(&blocks, &mut links)).into_bytes(),
                ExportFormat::Pdf => {
                    if pdf_fonts.is_none() {
                        pdf_fonts = Some(crate::pdf::Fonts::load()?);
                    }
                    links.here = blocks.iter().map(|b| b.id.clone()).filter(|id| !id.is_empty()).collect();
                    crate::pdf::page(pdf_fonts.as_ref().unwrap(), &e.title, &blocks, &mut links)?
                }
            };
            let canvases = std::mem::take(&mut links.canvases);
            let mut rel = prefix.clone();
            rel.extend(pages[&e.id].iter().cloned());
            rep.bytes += sink.write(&rel, &mut bytes.as_slice())?;
            for (p, json) in canvases {
                let mut rel = prefix.clone();
                rel.extend(p);
                rep.bytes += sink.write(&rel, &mut json.as_bytes())?;
            }
            rep.pages += 1;
            rep.blocks += blocks.len();
            note_kinds(&blocks, opts.format, &mut rep.approximations);
            progress.step();
        }
        // Attachments, streamed (decrypted on the fly for encrypted notebooks).
        // (plain text names them and does not bring them)
        if opts.format == ExportFormat::Text {
            assets.chosen.clear();
        }
        let chosen: Vec<(String, Vec<String>)> = assets.chosen.iter().map(|(h, p)| (h.clone(), p.clone())).collect();
        progress.stage(&tr!("store-export-stage-attachments"), chosen.len());
        for (h, p) in chosen {
            progress.check()?;
            let mut rel = prefix.clone();
            rel.extend(p);
            match store.open_attachment_reader(&h) {
                Ok(mut r) => {
                    rep.bytes += sink.write(&rel, &mut r)?;
                    rep.attachments += 1;
                }
                Err(_) => notes.add(&tr!("store-export-note-unreadable-attachments"), Some(&h[..12])),
            }
            progress.step();
        }
        sink.finish()?;
        rep.skipped = notes;
        rep.elapsed = t0.elapsed();
        Ok(rep)
    })();
    if result.is_err() {
        sink.abort();
    }
    result
}

fn page_times(e: &Entry, ops: Option<&(i64, i64)>) -> (Option<String>, Option<String>) {
    let ex = |k: &str| e.extra.get(k).and_then(Value::as_str).map(str::to_string);
    let created = ex("createdAt").or_else(|| ops.map(|o| iso_from_ms(o.0)));
    let updated = ops.map(|o| iso_from_ms(o.1)).or_else(|| ex("updatedAt"));
    (created, updated)
}

fn note_kinds(blocks: &[Block], f: ExportFormat, t: &mut Tally) {
    for b in blocks {
        let what: String = match (f, b.kind.as_str()) {
            (ExportFormat::Markdown, "task") => tr!("store-export-kind-task-md"),
            (ExportFormat::Markdown, "kanban") => tr!("store-export-kind-kanban-md"),
            (ExportFormat::Markdown, "meeting_note") => tr!("store-export-kind-meeting-md"),
            (ExportFormat::Markdown, "database") => tr!("store-export-kind-database-md"),
            (_, "database") => tr!("store-export-kind-database-other"),
            (ExportFormat::Markdown, "canvas") => tr!("store-export-kind-canvas-md"),
            (ExportFormat::Markdown, "toggle") => tr!("store-export-kind-toggle-md"),
            (ExportFormat::Markdown, "callout") => tr!("store-export-kind-callout-md"),
            (_, "kanban") => tr!("store-export-kind-kanban-other"),
            (_, "meeting_note") => tr!("store-export-kind-meeting-other"),
            (ExportFormat::Text, "image" | "file" | "audio" | "video" | "drive") => tr!("store-export-kind-files-text"),
            (ExportFormat::Pdf, "audio" | "video") => tr!("store-export-kind-media-pdf"),
            (ExportFormat::Html | ExportFormat::Pdf, "toc" | "breadcrumb") => tr!("store-export-kind-toc-omitted"),
            _ => continue,
        };
        t.add(&what, None);
    }
}
