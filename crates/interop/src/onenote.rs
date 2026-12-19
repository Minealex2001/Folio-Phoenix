//! OneNote notebooks (`.onetoc2` + `.one`, a lone `.one` section, a `.onepkg` package, the ZIP that
//! OneNote for the web exports) to a folder the Markdown importer reads.
//!
//! The file is parsed with `onenote_parser` (read only, offline). Each section group, section and
//! page becomes a `.md` file with front matter (`title`, `order`, `created`, `updated`, `tags`) and
//! a body made only of Folio's own `<!-- folio-block {…} /-->` markers, so every block arrives as
//! Folio wrote it (formatting, checkboxes, tables, canvases) and the importer's checks still apply
//! to it (pictures and files are referenced by a relative path inside the folder). A page's
//! subpages (OneNote's page levels) and a section's pages go in a folder named as the `.md`.
//!
//! What OneNote has and Folio does not is approximated and counted in the report: the free layout
//! of a page (containers become blocks top to bottom), colours and fonts, OneNote tags other than
//! checkboxes (they become page tags), equations (as their text), links to other OneNote pages.
//! Nothing here touches the network.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use folio_core::{Marks, Span};
use onenote_parser::Parser;
use onenote_parser::contents::{Content, EmbeddedFile, FileDataStatus, Image, Ink, OutlineElement, OutlineItem, RichText, Table};
use onenote_parser::notebook::Notebook;
use onenote_parser::page::{Page, PageContent};
use onenote_parser::section::{Section, SectionEntry};
use serde_json::{Map, Value, json};
use typed_path::{PathType, TypedPath};

use crate::import::Limits;
use crate::{Progress, Tally};

/// The recycle bin OneNote keeps inside every notebook: never imported.
const RECYCLE_BIN: &str = "OneNote_RecycleBin";

/// A `.one`, `.onetoc2` or `.onepkg` file.
pub fn is_onenote_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| ["one", "onetoc2", "onepkg"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// A folder that holds a OneNote notebook at its top: a `.onetoc2` (a notebook folder or an
/// extracted web export) or, without one, `.one` sections.
pub fn holds_notebook(dir: &Path) -> bool {
    fs::read_dir(dir).map(|rd| rd.flatten().any(|e| e.file_type().is_ok_and(|t| t.is_file()) && is_onenote_file(&e.path()))).unwrap_or(false)
}

/// The import's sources with every OneNote one replaced by the folder it was written to. Keep it
/// until the import is committed: the pictures and files are copied from that folder.
pub struct Converted {
    pub sources: Vec<PathBuf>,
    /// OneNote pages written.
    pub pages: usize,
    _temp: Option<TempDir>,
}

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A ZIP with OneNote files in it (OneNote for the web exports a notebook that way).
fn zip_holds_notebook(p: &Path) -> bool {
    let Ok(f) = fs::File::open(p) else { return false };
    let Ok(ar) = zip::ZipArchive::new(f) else { return false };
    ar.file_names().any(|n| n.is_ok_and(|n| is_onenote_file(Path::new(n.as_ref()))))
}

/// Convert the OneNote sources (files, notebook folders, web-export ZIPs) of an import into
/// temporary folders of Markdown pages, each named as the source so the import names it the same.
/// Other sources are passed through untouched.
pub fn convert_sources(sources: &[PathBuf], temp_dir: Option<&Path>, limits: &Limits, progress: &Progress, notes: &mut Tally, skipped: &mut Tally) -> Result<Converted> {
    let mut out = Converted { sources: Vec::with_capacity(sources.len()), pages: 0, _temp: None };
    let mut empty = 0;
    for (i, src) in sources.iter().enumerate() {
        let is_dir = src.is_dir();
        let zip = !is_dir && src.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) && zip_holds_notebook(src);
        if !(zip || (is_dir && holds_notebook(src)) || (!is_dir && is_onenote_file(src))) {
            out.sources.push(src.clone());
            continue;
        }
        let base = match &out._temp {
            Some(t) => t.0.clone(),
            None => {
                let d = temp_dir.map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir).join(format!("folio-onenote-{}", uuid::Uuid::new_v4().simple()));
                fs::create_dir_all(&d)?;
                out._temp = Some(TempDir(d.clone()));
                d
            }
        };
        let mut from = src.clone();
        if zip {
            let x = base.join(format!("{i}-zip"));
            fs::create_dir(&x)?;
            crate::zipx::extract(src, &x, limits, progress, skipped, 0, &mut crate::zipx::Stats { entries: 0, bytes: 0 })?;
            // The notebook's folder inside the ZIP, or the ZIP's top.
            from = x.clone();
            let top: Vec<_> = fs::read_dir(&x)?.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).collect();
            if let [only] = top.as_slice()
                && only.file_type()?.is_dir()
            {
                from = only.path();
            }
        }
        let name = if is_dir || zip { folder_title(if zip && from != base.join(format!("{i}-zip")) { &from } else { src }) } else { notebook_title(src) };
        let name = name.strip_suffix(".zip").map(str::to_string).unwrap_or(name);
        let dest = base.join(i.to_string()).join(safe_name(&name));
        fs::create_dir_all(&dest)?;
        let t0 = std::time::Instant::now();
        let pages = convert(&from, &dest, limits, progress, notes, skipped)?;
        folio_log::info("import: onenote converted", &[("pages", pages.into()), ("ms", folio_log::since(t0))]);
        if pages == 0 {
            skipped.add("Libretas o secciones de OneNote sin páginas", Some(&name));
            empty += 1;
            continue;
        }
        out.pages += pages;
        out.sources.push(dest);
    }
    if out.sources.is_empty() && empty > 0 {
        bail!("la libreta de OneNote no tiene ninguna página");
    }
    Ok(out)
}

/// The name of what a OneNote file holds: a notebook is named by its folder (`Open Notebook.onetoc2`
/// and its translations are OneNote's own name for the table of contents), the rest by the file.
fn notebook_title(p: &Path) -> String {
    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("onetoc2")) {
        if let Some(d) = p.parent() {
            return folder_title(d);
        }
    }
    p.file_stem().map(|s| s.to_string_lossy().into_owned()).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "OneNote".into())
}

/// Write `source` (a OneNote file, or a folder for which [`holds_notebook`]) into `dest` (an empty
/// folder) as Markdown pages: the notebook's sections and section groups at its top (`dest` is
/// named as the notebook). Returns the number of OneNote pages written.
pub fn convert(source: &Path, dest: &Path, limits: &Limits, progress: &Progress, notes: &mut Tally, skipped: &mut Tally) -> Result<usize> {
    let parser = Parser::new();
    let mut w = Writer { limits, progress, notes, skipped, pages: 0, files: 0 };
    let ext = source.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if source.is_dir() {
        let toc = fs::read_dir(source)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("onetoc2")))
            .min();
        if let Some(toc) = toc {
            let nb = parser.parse_notebook(typed(&toc)?).with_context(|| "OneNote: no se pudo leer la libreta")?;
            w.notebook(&nb, dest)?;
        } else {
            let mut ones: Vec<PathBuf> = fs::read_dir(source)?
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("one")))
                .collect();
            ones.sort();
            for (i, one) in ones.iter().enumerate() {
                w.section_file(&parser, one, dest, i as i64)?;
            }
        }
    } else {
        match ext.as_str() {
            "onepkg" => {
                check_size(source, limits)?;
                let nb = parser.parse_package(typed(source)?).with_context(|| "OneNote: no se pudo leer el paquete .onepkg")?;
                w.notebook(&nb, dest)?;
            }
            "onetoc2" => {
                let nb = parser.parse_notebook(typed(source)?).with_context(|| "OneNote: no se pudo leer la libreta")?;
                w.notebook(&nb, dest)?;
            }
            "one" => {
                let s = parser.parse_section(typed(source)?).with_context(|| "OneNote: no se pudo leer la sección")?;
                w.section(&s, dest, 0)?;
            }
            _ => bail!("no es un archivo de OneNote"),
        }
    }
    Ok(w.pages)
}

fn folder_title(dir: &Path) -> String {
    dir.file_name().map(|s| s.to_string_lossy().into_owned()).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "OneNote".into())
}

fn typed(p: &Path) -> Result<TypedPath<'_>> {
    let s = p.to_str().context("OneNote: la ruta del archivo no es texto válido")?;
    Ok(TypedPath::new(s, if cfg!(windows) { PathType::Windows } else { PathType::Unix }))
}

fn check_size(p: &Path, limits: &Limits) -> Result<()> {
    let len = fs::metadata(p)?.len();
    if len > limits.max_file_bytes {
        bail!("el archivo de OneNote es demasiado grande ({} MB)", len / (1024 * 1024));
    }
    Ok(())
}

struct Writer<'a> {
    limits: &'a Limits,
    progress: &'a Progress,
    notes: &'a mut Tally,
    skipped: &'a mut Tally,
    pages: usize,
    /// Files written (names in the folder: `n.md`, `n/`, `_adjuntos/n.ext`).
    files: usize,
}

/// One page or folder ready to write.
struct Doc {
    title: String,
    order: i64,
    created: Option<String>,
    updated: Option<String>,
    tags: Vec<String>,
    body: String,
    /// A OneNote section or section group: a Folio folder.
    folder: bool,
}

impl Writer<'_> {
    fn next_name(&mut self) -> Result<String> {
        self.files += 1;
        if self.files > self.limits.max_files {
            bail!("demasiados elementos en la libreta de OneNote (más de {})", self.limits.max_files);
        }
        Ok(format!("n{:05}", self.files))
    }

    /// Write `doc` in `dir`; returns the folder for its children (created on demand by callers).
    fn write(&mut self, dir: &Path, doc: &Doc) -> Result<PathBuf> {
        let name = self.next_name()?;
        let mut fm = String::from("---\n");
        fm.push_str(&format!("title: {}\n", Value::String(doc.title.clone())));
        fm.push_str(&format!("order: {}\n", doc.order));
        if let Some(c) = &doc.created {
            fm.push_str(&format!("created: {}\n", Value::String(c.clone())));
        }
        if let Some(u) = &doc.updated {
            fm.push_str(&format!("updated: {}\n", Value::String(u.clone())));
        }
        if doc.folder {
            fm.push_str("folio: {\"isFolder\":true}\n");
        }
        if !doc.tags.is_empty() {
            fm.push_str(&format!("tags: {}\n", Value::from(doc.tags.clone())));
        }
        fm.push_str("---\n\n");
        fm.push_str(&doc.body);
        fs::create_dir_all(dir)?;
        fs::write(dir.join(format!("{name}.md")), fm)?;
        Ok(dir.join(name))
    }

    fn folder(&mut self, dir: &Path, title: &str, order: i64) -> Result<PathBuf> {
        self.write(dir, &Doc { title: title.to_string(), order, created: None, updated: None, tags: Vec::new(), body: String::new(), folder: true })
    }

    fn notebook(&mut self, nb: &Notebook, dir: &Path) -> Result<()> {
        self.entries(nb.entries(), dir)
    }

    fn entries(&mut self, entries: &[SectionEntry], dir: &Path) -> Result<()> {
        for (i, e) in entries.iter().enumerate() {
            self.progress.check()?;
            match e {
                SectionEntry::Section(s) => self.section(s, dir, i as i64)?,
                SectionEntry::SectionGroup(g) => {
                    if g.display_name().eq_ignore_ascii_case(RECYCLE_BIN) {
                        self.skipped.add("Papelera de OneNote (no se importa)", None);
                        continue;
                    }
                    let sub = self.folder(dir, g.display_name(), i as i64)?;
                    self.entries(g.entries(), &sub)?;
                }
            }
        }
        Ok(())
    }

    fn section_file(&mut self, parser: &Parser, path: &Path, dir: &Path, order: i64) -> Result<()> {
        self.progress.check()?;
        match parser.parse_section(typed(path)?) {
            Ok(s) => self.section(&s, dir, order),
            Err(e) => {
                folio_log::warn("onenote: section not read", &[("error", folio_log::text(&e.to_string()))]);
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                self.skipped.add("Secciones de OneNote que no se pudieron leer", name.as_deref());
                Ok(())
            }
        }
    }

    fn section(&mut self, s: &Section, dir: &Path, order: i64) -> Result<()> {
        if s.display_name().starts_with("OneNote_DeletedPages") {
            return Ok(());
        }
        let sub = self.folder(dir, s.display_name(), order)?;
        // Pages in order with their level: a page one level deeper than the previous one is its
        // subpage (OneNote's page tree).
        let pages: Vec<&Page> = s.page_series().iter().flat_map(|ps| ps.pages()).collect();
        self.progress.stage("Leyendo OneNote", pages.len());
        let mut stack: Vec<(i32, PathBuf)> = Vec::new();
        for (i, page) in pages.iter().enumerate() {
            self.progress.check()?;
            let level = page.level().max(0);
            while stack.last().is_some_and(|(l, _)| *l >= level) {
                stack.pop();
            }
            let parent = stack.last().map(|(_, d)| d.clone()).unwrap_or_else(|| sub.clone());
            let doc = self.page(page, &parent, i as i64)?;
            let kids = self.write(&parent, &doc)?;
            stack.push((level, kids));
            self.pages += 1;
            self.progress.step();
        }
        Ok(())
    }

    fn page(&mut self, page: &Page, dir: &Path, order: i64) -> Result<Doc> {
        let title = page.title_text().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Sin título".into());
        let mut b = Body { out: String::new(), tags: Vec::new(), dir: dir.to_path_buf(), assets: 0, ink: None };
        // OneNote places containers freely on the page: top to bottom, then left to right.
        let mut items: Vec<(f32, f32, &PageContent)> = page.contents().iter().map(|c| (offsets(c).0, offsets(c).1, c)).collect();
        if items.len() > 1 && items.iter().any(|(y, x, _)| *y != 0.0 || *x != 0.0) {
            let (lo, hi) = items.iter().fold((f32::MAX, f32::MIN), |(lo, hi), (_, x, _)| (lo.min(*x), hi.max(*x)));
            if hi - lo > 4.0 {
                self.notes.add("Páginas de OneNote con contenedores en varias columnas: quedan uno debajo de otro", Some(&title));
            }
            items.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        }
        for (_, _, c) in items {
            match c {
                PageContent::Outline(o) => self.items(o.items(), 0, &mut b, &title)?,
                PageContent::Image(img) => self.image(img, 0, &mut b, &title)?,
                PageContent::EmbeddedFile(f) => self.file(f, 0, &mut b, &title)?,
                PageContent::Ink(ink) => self.ink(ink, 0, &mut b, &title),
                PageContent::Unknown => self.skipped.add("Contenido de OneNote desconocido", Some(&title)),
            }
        }
        b.flush_ink();
        Ok(Doc { title, order, created: Some(iso(page.created_time())), updated: Some(iso(page.updated_time())), tags: b.tags, body: b.out, folder: false })
    }

    fn items(&mut self, items: &[OutlineItem], depth: u32, b: &mut Body, title: &str) -> Result<()> {
        for it in items {
            self.progress.check()?;
            match it {
                OutlineItem::Element(e) => {
                    self.element(e, depth, b, title)?;
                    self.items(e.children(), depth + 1, b, title)?;
                }
                OutlineItem::Group(g) => self.items(g.outlines(), depth, b, title)?,
            }
        }
        Ok(())
    }

    fn element(&mut self, e: &OutlineElement, depth: u32, b: &mut Body, title: &str) -> Result<()> {
        let list = e.list_contents().first().map(|l| if l.list_format().contains(&'\u{fffd}') { "numbered" } else { "bullet" });
        for (i, c) in e.contents().iter().enumerate() {
            match c {
                Content::RichText(rt) => {
                    let mut kind = style_kind(rt);
                    let mut checked = None;
                    for t in rt.note_tags() {
                        let Some(def) = t.definition() else { continue };
                        if def.shape().is_checkable() && checked.is_none() {
                            kind = "todo";
                            checked = Some(t.item_status().completed());
                        } else if !def.label().trim().is_empty() && !b.tags.iter().any(|x| x == def.label().trim()) {
                            b.tags.push(def.label().trim().to_string());
                            self.notes.add("Etiquetas de OneNote (Importante, Pregunta…): pasan a etiquetas de la página", Some(title));
                        }
                    }
                    if i == 0 && checked.is_none() && kind == "paragraph" {
                        if let Some(l) = list {
                            kind = l;
                        }
                    }
                    if !rt.math_inline_objects().is_empty() {
                        self.notes.add("Ecuaciones de OneNote: quedan como texto", Some(title));
                    }
                    let spans = self.spans(rt, title);
                    let text = if kind == "code" { spans.iter().map(|s| s.text.as_str()).collect() } else { crate::inline::to_folio(&spans) };
                    if !spans.iter().all(|s| s.text.trim().is_empty()) || kind == "todo" {
                        b.block(kind, &text, depth, checked);
                    }
                    // Handwriting inside the paragraph: its words, one after the other, in a canvas below.
                    for o in rt.embedded_objects() {
                        if let onenote_parser::contents::EmbeddedObject::Ink(c) = o {
                            let mut strokes = Vec::new();
                            collect_strokes(c.ink(), &mut strokes);
                            if !strokes.is_empty() {
                                self.notes.add("Escritura a mano dentro de un párrafo de OneNote: va en un lienzo debajo del texto", Some(title));
                            }
                            b.add_ink(strokes, depth, true);
                        }
                    }
                }
                Content::Table(t) => self.table(t, depth, b, title),
                Content::Image(img) => self.image(img, depth, b, title)?,
                Content::EmbeddedFile(f) => self.file(f, depth, b, title)?,
                Content::Ink(ink) => self.ink(ink, depth, b, title),
                Content::Unknown => self.skipped.add("Contenido de OneNote desconocido", Some(title)),
            }
        }
        Ok(())
    }

    /// The rich text's runs as Folio spans: hidden runs (the `HYPERLINK` markers) dropped, links
    /// kept only when they are web or mail links.
    fn spans(&mut self, rt: &RichText, title: &str) -> Vec<Span> {
        let units: Vec<u16> = rt.text().encode_utf16().collect();
        let total = units.len() as u32;
        let links = rt.hyperlinks();
        let styles = rt.text_run_formatting();
        let ends = rt.text_run_indices();
        let mut out: Vec<Span> = Vec::new();
        let mut start = 0u32;
        let runs = styles.len().max(1);
        for i in 0..runs {
            let end = ends.get(i).copied().unwrap_or(total).min(total);
            if end <= start && i + 1 < runs {
                continue;
            }
            let end = if i + 1 == runs { total } else { end };
            let style = styles.get(i).unwrap_or(rt.paragraph_style());
            if !style.hidden() && end > start {
                // Split further where a link starts or ends inside the run.
                let mut cuts = vec![start, end];
                for l in &links {
                    for p in [l.start(), l.end()] {
                        if p > start && p < end {
                            cuts.push(p);
                        }
                    }
                }
                cuts.sort_unstable();
                cuts.dedup();
                for w in cuts.windows(2) {
                    let text = String::from_utf16_lossy(&units[w[0] as usize..w[1] as usize]).replace(['\u{000B}', '\r'], "\n");
                    let link = links.iter().find(|l| l.start() <= w[0] && w[1] <= l.end()).and_then(|l| {
                        let t = l.target().trim();
                        let lower = t.to_ascii_lowercase();
                        if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:") {
                            Some(t.to_string())
                        } else {
                            self.notes.add("Enlaces a otras páginas de OneNote: quedan como texto", Some(title));
                            None
                        }
                    });
                    let marks = Marks { bold: style.bold(), italic: style.italic(), underline: style.underline() && link.is_none(), strike: style.strikethrough(), highlight: style.highlight().map(|c| match c {
                            onenote_parser::property::common::ColorRef::Manual { r, g, b } => folio_core::Highlight::nearest(r, g, b),
                            onenote_parser::property::common::ColorRef::Auto => folio_core::Highlight::Yellow,
                        }), ..Marks::default() };
                    if style.font_color().is_some() {
                        self.notes.add("Colores del texto de OneNote: no se conservan (los resaltados pasan al color de resaltado más parecido)", Some(title));
                    }
                    match out.last_mut() {
                        Some(last) if last.marks == marks && last.link == link => last.text.push_str(&text),
                        _ => out.push(Span { text, marks, link }),
                    }
                }
            }
            start = end;
            if start >= total {
                break;
            }
        }
        out
    }

    fn table(&mut self, t: &Table, depth: u32, b: &mut Body, title: &str) {
        let rows: Vec<Vec<String>> = t
            .contents()
            .iter()
            .map(|r| {
                r.contents()
                    .iter()
                    .map(|c| {
                        let mut parts: Vec<Span> = Vec::new();
                        for e in c.contents() {
                            for content in e.contents() {
                                match content {
                                    Content::RichText(rt) => {
                                        if !parts.is_empty() {
                                            parts.push(Span { text: " ".into(), marks: Marks::default(), link: None });
                                        }
                                        parts.extend(self.spans(rt, title));
                                    }
                                    _ => self.notes.add("Imágenes, archivos o tablas dentro de celdas de OneNote: no se importan", Some(title)),
                                }
                            }
                            if !e.children().is_empty() {
                                self.notes.add("Sangrías dentro de celdas de OneNote: el texto queda en una línea", Some(title));
                            }
                        }
                        crate::inline::to_folio(&parts)
                    })
                    .collect()
            })
            .collect();
        if rows.is_empty() {
            return;
        }
        b.block("table", &crate::table::encode(&rows), depth, None);
    }

    /// Copy an attachment's bytes into `_adjuntos/` next to the page; returns the relative path.
    fn attach(&mut self, b: &mut Body, reader: Option<Box<dyn Read>>, size: Option<u64>, name: &str, title: &str, what: &str) -> Result<Option<String>> {
        let Some(mut r) = reader else {
            self.skipped.add(what, Some(title));
            return Ok(None);
        };
        if size.is_some_and(|s| s > self.limits.max_file_bytes) {
            self.skipped.add("Archivos de OneNote demasiado grandes", Some(name));
            return Ok(None);
        }
        let dir = b.dir.join("_adjuntos");
        fs::create_dir_all(&dir)?;
        b.assets += 1;
        let file = format!("{}-{}", b.assets, safe_name(name));
        let mut out = fs::File::create(dir.join(&file))?;
        let n = std::io::copy(&mut (&mut r).take(self.limits.max_file_bytes + 1), &mut out)?;
        if n > self.limits.max_file_bytes {
            drop(out);
            let _ = fs::remove_file(dir.join(&file));
            self.skipped.add("Archivos de OneNote demasiado grandes", Some(name));
            return Ok(None);
        }
        Ok(Some(format!("_adjuntos/{file}")))
    }

    fn image(&mut self, img: &Image, depth: u32, b: &mut Body, title: &str) -> Result<()> {
        if img.is_background() {
            self.notes.add("Imágenes de fondo de OneNote: pasan a ser una imagen más", Some(title));
        }
        let (reader, size, ext) = if img.data_status() == FileDataStatus::Available {
            (img.read(), img.size(), img.extension().map(str::to_string))
        } else if let Some(p) = img.web_picture().filter(|p| p.data_status() == FileDataStatus::Available) {
            (Some(p.read()), Some(p.size()), p.extension().map(str::to_string))
        } else {
            (None, None, None)
        };
        let ext = ext.unwrap_or_else(|| ".png".into());
        let ext = ext.trim_start_matches('.');
        let base = img.image_filename().map(|n| Path::new(n).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()).filter(|n| !n.is_empty()).unwrap_or_else(|| "imagen".into());
        let Some(addr) = self.attach(b, reader, size, &format!("{base}.{ext}"), title, "Imágenes de OneNote sin datos (solo en la nube)")? else { return Ok(()) };
        let mut extra = Map::new();
        if let Some(alt) = img.alt_text().filter(|a| !a.trim().is_empty()) {
            extra.insert("alt".into(), Value::String(alt.trim().to_string()));
        }
        b.media("image", &addr, depth, extra);
        if !img.embeds().is_empty() {
            self.notes.add("Vídeos y contenido incrustado de OneNote: queda su imagen", Some(title));
        }
        Ok(())
    }

    fn file(&mut self, f: &EmbeddedFile, depth: u32, b: &mut Body, title: &str) -> Result<()> {
        let reader = (f.data_status() == FileDataStatus::Available).then(|| f.read());
        let name = if f.filename().trim().is_empty() { "archivo" } else { f.filename() };
        let Some(addr) = self.attach(b, reader, Some(f.size()), name, title, "Archivos de OneNote sin datos (solo en la nube)")? else { return Ok(()) };
        b.media("file", &addr, depth, Map::new());
        Ok(())
    }

    /// Handwriting and drawings become a canvas block with the same strokes; ink placed on the
    /// page keeps its position (offsets are in half inches: 48 px).
    fn ink(&mut self, ink: &Ink, depth: u32, b: &mut Body, title: &str) {
        let (dx, dy) = (ink.offset_horizontal().unwrap_or(0.0) as f64 * 48.0, ink.offset_vertical().unwrap_or(0.0) as f64 * 48.0);
        let mut strokes = Vec::new();
        collect_strokes(ink, &mut strokes);
        for s in &mut strokes {
            for p in &mut s.points {
                p.x += dx;
                p.y += dy;
            }
        }
        if !strokes.is_empty() && b.ink.is_none() {
            self.notes.add("Tinta de OneNote: pasa a un lienzo con los mismos trazos", Some(title));
        }
        b.add_ink(strokes, depth, false);
    }
}

/// Ink units are 0.01 mm: 96 px per inch.
const INK_PX: f64 = 96.0 / 2540.0;

fn collect_strokes(ink: &Ink, out: &mut Vec<folio_core::canvas::Stroke>) {
    for s in ink.ink_strokes() {
        let points: Vec<folio_core::canvas::Pt> = s.absolute_path().iter().map(|p| folio_core::canvas::Pt { x: p.x() as f64 * INK_PX, y: p.y() as f64 * INK_PX }).collect();
        if points.is_empty() {
            continue;
        }
        // COLORREF: 0x00BBGGRR.
        let c = s.color().unwrap_or(0);
        let color = format!("#{:02X}{:02X}{:02X}", c & 0xFF, (c >> 8) & 0xFF, (c >> 16) & 0xFF);
        let highlighter = s.transparency().is_some_and(|t| t < 200);
        out.push(folio_core::canvas::Stroke {
            id: folio_core::canvas::new_id(),
            points,
            color,
            stroke_width: (s.width().max(s.height()) as f64 * INK_PX).clamp(0.5, 40.0),
            kind: if highlighter { folio_core::canvas::StrokeKind::Highlighter } else { folio_core::canvas::StrokeKind::Ink },
            pressures: None,
            extra: Map::new(),
        });
    }
    for g in ink.child_groups() {
        collect_strokes(g, out);
    }
}

/// The body of a page being written.
struct Body {
    out: String,
    tags: Vec<String>,
    /// The page's folder (its attachments go in `_adjuntos/` inside it).
    dir: PathBuf,
    assets: usize,
    /// Ink waiting to be written: strokes in a row (on the page, or in an outline) share one canvas.
    ink: Option<(folio_core::canvas::CanvasData, u32)>,
}

impl Body {
    /// Add strokes to the pending canvas. `beside`: put them to the right of what it already has
    /// (ink written inside a paragraph has its own coordinates for each word).
    fn add_ink(&mut self, mut strokes: Vec<folio_core::canvas::Stroke>, depth: u32, beside: bool) {
        if strokes.is_empty() {
            return;
        }
        let (data, _) = self.ink.get_or_insert_with(|| (folio_core::canvas::CanvasData::default(), depth));
        if beside && !data.strokes.is_empty() {
            let right = data.strokes.iter().flat_map(|s| s.points.iter()).map(|p| p.x).fold(f64::MIN, f64::max);
            let top = data.strokes.iter().flat_map(|s| s.points.iter()).map(|p| p.y).fold(f64::MAX, f64::min);
            let (left, top2) = bounds_min(&strokes);
            for st in &mut strokes {
                for p in &mut st.points {
                    p.x += right + 12.0 - left;
                    p.y += top - top2;
                }
            }
        }
        data.strokes.extend(strokes);
    }

    /// Write the pending canvas, moved so the drawing starts near the origin.
    fn flush_ink(&mut self) {
        let Some((mut data, depth)) = self.ink.take() else { return };
        let (mx, my) = bounds_min(&data.strokes);
        for s in &mut data.strokes {
            for p in &mut s.points {
                p.x -= mx - 20.0;
                p.y -= my - 20.0;
            }
        }
        self.block("canvas", &data.encode(), depth, None);
    }

    fn block(&mut self, kind: &str, text: &str, depth: u32, checked: Option<bool>) {
        if kind != "canvas" {
            self.flush_ink();
        }
        let mut o = Map::new();
        o.insert("type".into(), json!(kind));
        o.insert("text".into(), json!(text));
        if depth > 0 {
            o.insert("depth".into(), json!(depth.min(8)));
        }
        if let Some(c) = checked {
            o.insert("checked".into(), json!(c));
        }
        self.marker(o);
    }

    fn media(&mut self, kind: &str, addr: &str, depth: u32, extra: Map<String, Value>) {
        self.flush_ink();
        let mut o = Map::new();
        o.insert("type".into(), json!(kind));
        o.insert("text".into(), json!(addr));
        if depth > 0 {
            o.insert("depth".into(), json!(depth.min(8)));
        }
        if !extra.is_empty() {
            o.insert("extra".into(), Value::Object(extra));
        }
        self.marker(o);
    }

    fn marker(&mut self, o: Map<String, Value>) {
        // `-->` cannot appear inside a comment: JSON escapes keep it out.
        let json = Value::Object(o).to_string().replace("-->", "--\\u003e");
        self.out.push_str(crate::mdin::MARK_BLOCK);
        self.out.push_str(&json);
        self.out.push_str(" /-->\n\n");
    }
}

fn bounds_min(strokes: &[folio_core::canvas::Stroke]) -> (f64, f64) {
    let (mut x, mut y) = (f64::MAX, f64::MAX);
    for p in strokes.iter().flat_map(|s| s.points.iter()) {
        x = x.min(p.x);
        y = y.min(p.y);
    }
    if x == f64::MAX { (0.0, 0.0) } else { (x, y) }
}

fn style_kind(rt: &RichText) -> &'static str {
    match rt.paragraph_style().style_id().map(str::to_ascii_lowercase).as_deref() {
        Some("h1") => "h1",
        Some("h2") => "h2",
        Some("h3" | "h4" | "h5" | "h6") => "h3",
        Some("code") => "code",
        Some("blockquote" | "quote") => "quote",
        _ => "paragraph",
    }
}

fn offsets(c: &PageContent) -> (f32, f32) {
    let (y, x) = match c {
        PageContent::Outline(o) => (o.offset_vertical(), o.offset_horizontal()),
        PageContent::Image(i) => (i.offset_vertical(), i.offset_horizontal()),
        PageContent::EmbeddedFile(f) => (f.offset_vertical(), f.offset_horizontal()),
        PageContent::Ink(i) => (i.offset_vertical(), i.offset_horizontal()),
        PageContent::Unknown => (None, None),
    };
    (y.unwrap_or(0.0), x.unwrap_or(0.0))
}

/// A file name safe on every system (the original name stays visible in Folio's file block).
fn safe_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect();
    let s = s.trim().trim_matches('.').to_string();
    let s: String = s.chars().take(80).collect();
    if s.is_empty() { "archivo".into() } else { s }
}

fn iso(t: time::UtcDateTime) -> String {
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", t.year(), u8::from(t.month()), t.day(), t.hour(), t.minute(), t.second())
}
