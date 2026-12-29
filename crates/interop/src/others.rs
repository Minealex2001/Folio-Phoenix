//! What comes from Google Keep and Trello, found among the import's folders, ZIPs and files and written as folders
//! the Markdown importer reads. Both are recognised by what their files say, not by their names: a Takeout is a ZIP
//! with a folder per product (called differently in each language), and a Trello board is just a `.json`.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use folio_i18n::tr;
use serde_json::{Map, Value};

use crate::import::{Limits, TempDir};
use crate::notion_html::Blocks;
use crate::{Progress, Tally};

/// One source of the import once everything is a folder or a file the importer knows.
pub(crate) struct Found {
    pub path: PathBuf,
    pub origin: PathBuf,
    /// The rest of a Takeout or of a Trello export: only its documents are read.
    pub rest: bool,
}

/// Keep it until the import is committed: the pictures and files are copied from there.
#[derive(Default)]
pub(crate) struct Converted {
    pub sources: Vec<Found>,
    pub keep: usize,
    pub trello: usize,
    _temp: Option<TempDir>,
}

/// A page to write for the importer.
#[derive(Default)]
pub(crate) struct Page {
    pub title: String,
    pub order: usize,
    pub created: Option<String>,
    pub updated: Option<String>,
    pub tags: Vec<String>,
    pub folio: Map<String, Value>,
    pub body: String,
}

impl Page {
    pub fn save(&self, at: &Path) -> std::io::Result<()> {
        let mut t = format!("---\ntitle: {}\norder: {}\n", Value::from(self.title.as_str()), self.order);
        for (k, v) in [("created", &self.created), ("updated", &self.updated)] {
            if let Some(v) = v {
                t.push_str(&format!("{k}: {}\n", Value::from(v.as_str())));
            }
        }
        if !self.tags.is_empty() {
            t.push_str(&format!("tags: {}\n", Value::from(self.tags.clone())));
        }
        if !self.folio.is_empty() {
            t.push_str(&format!("folio: {}\n", Value::Object(self.folio.clone())));
        }
        fs::write(at, format!("{t}---\n\n{}", self.body))
    }
}

/// Lines of plain text, one paragraph each.
pub(crate) fn plain(out: &mut Blocks, text: &str) {
    for l in text.lines().filter(|l| !l.trim().is_empty()) {
        out.push("paragraph", &letters(l.trim_end()), 0, None, Map::new());
    }
}

/// Text as it is, whatever signs it has.
pub(crate) fn letters(s: &str) -> String {
    crate::inline::to_folio(&[folio_core::Span { text: s.to_string(), marks: Default::default(), link: None }])
}

#[derive(Default)]
struct Seen {
    /// Files of Keep notes, by the folder they are in.
    keep: Vec<(PathBuf, Vec<PathBuf>)>,
    boards: Vec<PathBuf>,
}

fn is_json(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"))
}

fn text_of(p: &Path, limits: &Limits) -> Option<String> {
    String::from_utf8(crate::zipx::read_limited(p, limits.max_text_bytes * 4).ok()?).ok()
}

/// How many files of a folder are looked at to know what it holds.
const LOOK: usize = 4;

impl Seen {
    fn look(&mut self, dir: &Path, limits: &Limits, depth: usize, left: &mut usize) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut all: Vec<_> = rd.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).collect();
        all.sort_by_key(|e| e.file_name());
        *left = left.saturating_sub(all.len());
        if *left == 0 {
            return;
        }
        let files: Vec<PathBuf> = all.iter().filter(|e| e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.path()).filter(|p| is_json(p)).collect();
        let first: Vec<String> = files.iter().take(LOOK).filter_map(|p| text_of(p, limits)).collect();
        if first.iter().any(|t| crate::keep::is_note(t)) {
            self.keep.push((dir.to_path_buf(), files));
        } else if first.iter().any(|t| crate::trello::is_board(t)) {
            self.boards.extend(files);
        }
        if depth < limits.max_depth {
            for e in all.iter().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
                self.look(&e.path(), limits, depth + 1, left);
            }
        }
    }
}

/// `roots` and where each one comes from, with Keep's notes and Trello's boards in folders of their own.
pub(crate) fn convert(roots: &[PathBuf], origins: &[PathBuf], temp_dir: Option<&Path>, limits: &Limits, progress: &Progress, notes: &mut Tally, skipped: &mut Tally) -> Result<Converted> {
    let mut out = Converted::default();
    // Files chosen one by one go together.
    let mut loose = Seen::default();
    let mut loose_from = None;
    let mut n = 0;
    let mut folder = |out: &mut Converted, name: &str| -> Result<PathBuf> {
        let base = match &out._temp {
            Some(t) => t.0.clone(),
            None => {
                let d = temp_dir.map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir).join(format!("folio-others-{}", uuid::Uuid::new_v4().simple()));
                fs::create_dir_all(&d)?;
                out._temp = Some(TempDir(d.clone()));
                d
            }
        };
        n += 1;
        let d = base.join(n.to_string()).join(name);
        fs::create_dir_all(&d)?;
        Ok(d)
    };
    let mut write = |out: &mut Converted, seen: Seen, origin: &Path, notes: &mut Tally, skipped: &mut Tally| -> Result<()> {
        if !seen.keep.is_empty() {
            let dest = folder(out, "Google Keep")?;
            let k = crate::keep::convert(&seen.keep, &dest, limits, progress, notes, skipped)?;
            out.keep += k;
            if k > 0 {
                out.sources.push(Found { path: dest, origin: origin.to_path_buf(), rest: false });
            }
        }
        if !seen.boards.is_empty() {
            let dest = folder(out, "Trello")?;
            let k = crate::trello::convert(&seen.boards, &dest, limits, progress, notes, skipped)?;
            out.trello += k;
            if k > 0 {
                out.sources.push(Found { path: dest, origin: origin.to_path_buf(), rest: false });
            }
        }
        Ok(())
    };
    for (p, origin) in roots.iter().zip(origins) {
        progress.check()?;
        if p.is_file() && is_json(p) {
            let Some(t) = text_of(p, limits) else {
                skipped.add(&tr!("store-import-note-text-too-big"), p.file_name().and_then(|n| n.to_str()));
                continue;
            };
            if crate::keep::is_note(&t) {
                let dir = p.parent().map(Path::to_path_buf).unwrap_or_default();
                match loose.keep.iter_mut().find(|(d, _)| *d == dir) {
                    Some((_, v)) => v.push(p.clone()),
                    None => loose.keep.push((dir, vec![p.clone()])),
                }
                loose_from.get_or_insert_with(|| origin.clone());
                continue;
            }
            if crate::trello::is_board(&t) {
                loose.boards.push(p.clone());
                loose_from.get_or_insert_with(|| origin.clone());
                continue;
            }
        }
        let mut rest = false;
        if p.is_dir() && !p.join(".obsidian").is_dir() && !p.join(crate::notion_api::MARK).is_file() {
            let mut seen = Seen::default();
            seen.look(p, limits, 0, &mut limits.max_files.clone());
            rest = !seen.keep.is_empty() || !seen.boards.is_empty();
            write(&mut out, seen, origin, notes, skipped)?;
        }
        out.sources.push(Found { path: p.clone(), origin: origin.clone(), rest });
    }
    if let Some(from) = loose_from {
        write(&mut out, loose, &from, notes, skipped)?;
    }
    if out.keep + out.trello > limits.max_files {
        bail!("{}", tr!("store-import-err-folder-many", max = limits.max_files));
    }
    Ok(out)
}
