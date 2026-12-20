//! Notion workspace exports and notebook sections: the teamspaces of an export (each becomes a section), the
//! rule that pages live inside sections once a notebook has them, and copying a section to another notebook.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use folio_store::{NewPage, Store};
use serde_json::{Map, Value};

use crate::import::{FileKind, ImportOptions, ImportReport, Limits, Prepared, TempDir, commit, prepare, scan, stem_of, strip_notion_id};
use crate::{Progress, Tally};

/// The wrapper folder's title for a source: `Importado · <file name without extension>`.
pub fn wrapper_title(source: &Path) -> String {
    let name = source.file_stem().map(|s| s.to_string_lossy().into_owned()).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| folio_i18n::tr!("store-import-wrapper-files"));
    folio_i18n::tr!("store-import-wrapper-title", name = name.as_str())
}

/// A teamspace of a Notion workspace export (it becomes a section).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Teamspace {
    pub name: String,
    /// Pages and databases in it.
    pub pages: usize,
}


/// A folder named only by a Notion id: the container Notion puts inside each teamspace. Transparent: what it
/// holds belongs to the folder around it.
pub(crate) fn is_bare_id(name: &str) -> bool {
    name.len() == 32 && name.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

/// The title of a page or database file, lowercase (no extension, Notion id or `_all`), and whether it had an id.
pub(crate) fn title_key(name: &str, kind: FileKind) -> (String, bool) {
    let stem = stem_of(name);
    let stem = if kind == FileKind::Csv { stem.strip_suffix("_all").unwrap_or(stem) } else { stem };
    let (t, id) = strip_notion_id(stem);
    (t.to_lowercase(), id)
}

/// Notion's files carry its ids.
pub(crate) fn is_notion(files: &[(Vec<String>, FileKind)]) -> bool {
    files.iter().any(|(p, k)| *k != FileKind::Other && title_key(p.last().unwrap(), *k).1)
}

/// The teamspaces of a Notion workspace export, from the paths of its files (from the export's root): the
/// top-level folders without a Notion id that no top-level page or database owns (Notion names a page's
/// subpage folder like the page). An export of single pages, or not from Notion: none.
pub(crate) fn teamspaces_in(files: &[(Vec<String>, FileKind)]) -> Vec<Teamspace> {
    if !is_notion(files) {
        return Vec::new();
    }
    let owned: Vec<String> = files.iter().filter(|(p, k)| p.len() == 1 && *k != FileKind::Other).map(|(p, k)| title_key(&p[0], *k).0).collect();
    let mut out: Vec<Teamspace> = Vec::new();
    let mut seen: Vec<(String, String)> = Vec::new();
    for (p, k) in files.iter().filter(|(p, _)| p.len() > 1) {
        let dir = &p[0];
        let l = dir.to_lowercase();
        if strip_notion_id(dir).1 || is_bare_id(dir) || dir.starts_with('.') || owned.contains(&l) {
            continue;
        }
        let i = match out.iter().position(|t| t.name.to_lowercase() == l) {
            Some(i) => i,
            None => {
                out.push(Teamspace { name: dir.clone(), pages: 0 });
                out.len() - 1
            }
        };
        // A database is one page however many CSV files it has.
        let page = match k {
            FileKind::Md | FileKind::Canvas => true,
            FileKind::Csv => {
                let key = (p[..p.len() - 1].join("/").to_lowercase(), title_key(p.last().unwrap(), *k).0);
                !seen.contains(&key) && {
                    seen.push(key);
                    true
                }
            }
            FileKind::Other => false,
        };
        out[i].pages += usize::from(page);
    }
    out.sort_by_key(|t| t.name.to_lowercase());
    out
}

/// The Notion teamspaces in `sources` (ZIPs or folders), without importing anything: the names of a ZIP's
/// entries are enough (those of a split export's `…-Part-N.zip` too). Teamspaces with no pages are left out.
pub fn notion_teamspaces(sources: &[PathBuf], limits: &Limits) -> Result<Vec<Teamspace>> {
    let mut out = Vec::new();
    for p in sources {
        let files = if p.is_dir() {
            scan(p, limits, &mut Tally::default())?.files
        } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
            crate::zipx::names(p, limits)?
        } else {
            continue;
        };
        out.extend(teamspaces_in(&files).into_iter().filter(|t| t.pages > 0));
    }
    Ok(out)
}


fn is_section(p: &NewPage) -> bool {
    p.extra.get("isSection") == Some(&Value::Bool(true))
}

/// Keep the notebook's rule that, once it has sections, every page is inside one: the wrappers become
/// sections, pages that would land at the top go into the first section, and, when this import brings the
/// first sections, the pages already at the top go into a new first section «Páginas» (returned: the insert
/// moves them in the same transaction).
pub(crate) fn fit_sections(store: &Store, prep: &mut Prepared, report: &mut ImportReport) -> Result<Option<String>> {
    if prep.under_parent {
        return Ok(None);
    }
    let had = store.has_sections()?;
    if !had && !prep.pages.iter().any(|p| p.parent.is_none() && is_section(p)) {
        return Ok(None);
    }
    for p in prep.pages.iter_mut().filter(|p| p.parent.is_none() && prep.wrappers.contains(&p.id)) {
        p.extra.remove("isFolder");
        p.extra.insert("isSection".into(), Value::Bool(true));
        report.sections += 1;
    }
    let loose = prep.pages.iter().any(|p| p.parent.is_none() && !is_section(p));
    let mut home = store.sections()?.first().map(|m| m.id.clone());
    let mut gather = None;
    let existing = !had && store.page_tree()?.iter().any(|e| e.depth == 0);
    if !had && (existing || loose) {
        let id = uuid::Uuid::new_v4().to_string();
        let mut extra = Map::new();
        extra.insert("isSection".into(), Value::Bool(true));
        prep.pages.insert(0, NewPage { id: id.clone(), parent: None, title: folio_store::FIRST_SECTION.into(), emoji: None, extra, blocks: Vec::new(), attachment_refs: Vec::new() });
        report.sections += 1;
        gather = existing.then(|| id.clone());
        home = Some(id);
    }
    for p in prep.pages.iter_mut().filter(|p| p.parent.is_none() && !is_section(p)) {
        p.parent = home.clone();
    }
    Ok(gather)
}

/// The pages under `page_id` (a section), with everything in them, into `to`, at its top level: written as a
/// Markdown export to a temporary folder and read back, so the copy keeps what an export keeps (blocks,
/// attachments, properties, links between them). `page_id` itself is not copied. `to` is only written at
/// the end, in one transaction; the temporary folder is removed.
pub fn copy_children(from: &Store, page_id: &str, to: &mut Store, temp_dir: Option<&Path>, progress: &Progress) -> Result<ImportReport> {
    let base = temp_dir.map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir).join(format!("folio-copy-{}", uuid::Uuid::new_v4().simple()));
    fs::create_dir_all(&base)?;
    let _gone = TempDir(base.clone());
    let opts = crate::ExportOptions { format: crate::ExportFormat::Markdown, scope: crate::ExportScope::PageTree(page_id.into()), dest: base.clone(), zip: false, notebook_name: String::new() };
    let out = crate::export(from, &opts, progress)?;
    let mut prep = prepare(&ImportOptions { sources: vec![out.output], ..Default::default() }, progress)?;
    let root = prep.old_ids.get(page_id).cloned().ok_or_else(|| anyhow::anyhow!("{}", folio_i18n::tr!("store-import-err-page-not-in-copy")))?;
    prep.pages.retain(|p| p.id != root);
    for p in &mut prep.pages {
        if p.parent.as_deref() == Some(root.as_str()) {
            p.parent = None;
        }
    }
    commit(to, prep, &Limits::default(), progress)
}

