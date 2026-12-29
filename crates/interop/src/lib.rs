//! Folio import and export.
//!
//! * Markdown export ([`export`]): the reference format. Every block becomes readable Markdown;
//!   what Markdown cannot say (a task's dates, a callout's icon, a block's colour…) rides along in
//!   an HTML comment `<!-- folio {…} -->` right after the block, so an export imported again gives
//!   the same blocks. The exporter checks each block by parsing its own output back.
//! * Markdown import ([`import`]): files, folders (an Obsidian vault, a Folio export) and ZIPs,
//!   including Notion's "Markdown & CSV" export. Everything lands in one transaction.
//! * HTML and PDF export of the same page trees.
//! * A page to publish on the web, and making one somebody published one's own ([`web`]).
//!
//! No GPUI and nothing platform specific: paths through `std::path`, file names safe on Windows,
//! macOS and Linux. Imported content is untrusted: see `zipx` and `import` for the limits.

pub mod article;
pub mod cal;
pub mod code;
mod cards;
mod chart;
mod map;
pub mod composite;
pub mod conflicts;
pub mod dates;
pub mod home;
pub mod look;
pub mod page_embed;
pub mod props;
pub mod canvas;
pub mod export;
pub mod drive;
pub mod drive_data;
pub mod cell_files;
pub mod builtin;
mod formula;
mod frontmatter;
mod html;
mod htmlin;
pub mod import;
pub mod jsoncanvas;
mod inline;
pub mod kanban;
mod mdin;
mod mdout;
mod notion_html;
mod notion_props;
mod notion_rows;
mod notion_spaces;
pub mod notion_api;
pub mod notion_text;
mod obsidian;
mod evernote;
mod keep;
mod omml;
mod others;
mod trello;
mod word;
#[cfg_attr(target_arch = "wasm32", path = "onenote_web.rs")]
pub mod onenote;
pub mod task_block;
pub mod names;
mod panel;
mod pdf;
mod table;
mod txt;
pub mod web;
mod zipx;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

pub use export::{ExportFormat, ExportOptions, ExportReport, ExportScope, export};
pub use import::{ImportOptions, ImportReport, Limits, Unpacked, import, unpack};
pub use notion_spaces::{Teamspace, copy_children, notion_teamspaces, wrapper_title};
/// Folio inline text (the block `text` markup) for formatted runs.
pub use inline::to_folio as inline_to_folio;

/// Markdown written by Quill or by an app through Folio's MCP server (text, not files) as blocks: the same
/// reader as Markdown import (tables, Mermaid, equations, callouts, Confluence's macro placeholders dropped). Web
/// and `mailto:` addresses, `#anchors` and `folio://open/<id>` links stay links; anything else (a local path, an
/// unknown scheme, a `[[wikilink]]`) keeps only its label, as nothing is copied into the notebook here.
pub fn markdown_to_blocks(md: &str) -> Vec<folio_core::Block> {
    struct TextOnly;
    impl mdin::Resolver for TextOnly {
        fn resolve(&mut self, dest: &str, wiki: bool) -> mdin::Target {
            let d = dest.trim();
            let lower = d.to_ascii_lowercase();
            let keep = !wiki
                && (lower.starts_with("http://")
                    || lower.starts_with("https://")
                    || lower.starts_with("mailto:")
                    || lower.starts_with("folio://open/")
                    || d.starts_with('#'));
            if keep { mdin::Target::Url(d.to_string()) } else { mdin::Target::Drop }
        }
    }
    mdin::parse(md, &mut TextOnly).blocks
}

/// Multi-line text with Markdown block syntax (headings, lists, to-dos, quotes, fences, tables):
/// Ctrl+V makes blocks of it (`FEATURES.md` section 19), like the old app's `_pasteMarkdownAsBlocks`.
/// Plain prose over several lines stays text in the block.
pub fn looks_like_markdown(clip: &str) -> bool {
    let lines: Vec<&str> = clip.lines().map(str::trim_start).filter(|l| !l.is_empty()).collect();
    if lines.len() < 2 {
        return false;
    }
    lines.iter().any(|l| {
        let ordered = l.find(['.', ')']).is_some_and(|i| i > 0 && l[..i].bytes().all(|b| b.is_ascii_digit()) && l[i + 1..].starts_with(' '));
        ordered
            || l.starts_with("```")
            || l.starts_with("> ")
            || (l.starts_with('|') && l.ends_with('|'))
            || ["- ", "* ", "+ "].iter().any(|m| l.starts_with(m))
            || (1..=6).contains(&(l.len() - l.trim_start_matches('#').len())) && l.trim_start_matches('#').starts_with(' ')
    })
}

/// Blocks as the Markdown another service reads (an issue's description): no Folio marks, links to the notebook left
/// as their label. The other way of [`markdown_to_blocks`].
pub fn blocks_to_markdown(blocks: &[folio_core::Block]) -> String {
    struct Outside;
    impl mdout::Links for Outside {
        fn page(&self, _: &str) -> Option<String> {
            None
        }
        fn asset(&mut self, _: &str) -> Option<String> {
            None
        }
    }
    let md = mdout::render(blocks, &mut Outside);
    let kept: Vec<&str> = md.lines().filter(|l| !l.trim_start().starts_with("<!-- folio") && !l.trim_start().starts_with("<!-- /folio")).collect();
    kept.join("\n").trim().to_string()
}

/// Shared between the worker and the UI: how far the job is, and the cancel request.
#[derive(Default)]
pub struct Progress {
    done: AtomicUsize,
    total: AtomicUsize,
    cancel: AtomicBool,
    stage: Mutex<String>,
}

impl Progress {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    /// (done, total, stage text).
    pub fn snapshot(&self) -> (usize, usize, String) {
        (self.done.load(Ordering::Relaxed), self.total.load(Ordering::Relaxed), self.stage.lock().map(|s| s.clone()).unwrap_or_default())
    }
    pub(crate) fn stage(&self, s: &str, total: usize) {
        if let Ok(mut g) = self.stage.lock() {
            *g = s.to_string();
        }
        self.total.store(total, Ordering::Relaxed);
        self.done.store(0, Ordering::Relaxed);
    }
    pub(crate) fn step(&self) {
        self.done.fetch_add(1, Ordering::Relaxed);
    }
    pub(crate) fn check(&self) -> anyhow::Result<()> {
        if self.is_cancelled() { Err(anyhow::anyhow!(Cancelled)) } else { Ok(()) }
    }
}

/// The user cancelled the job (an `anyhow` error can be tested with `is::<Cancelled>()`).
#[derive(Debug, Clone, Copy)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&folio_i18n::tr!("store-cancelled"))
    }
}

impl std::error::Error for Cancelled {}

/// A counted note for the summary: "3 × encabezados de nivel 4-6 pasados a nivel 3".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tally(pub Vec<(String, usize, Vec<String>)>);

impl Tally {
    /// Count one occurrence of `what`, remembering up to five examples.
    pub fn add(&mut self, what: &str, example: Option<&str>) {
        let i = match self.0.iter().position(|(w, _, _)| w == what) {
            Some(i) => i,
            None => {
                self.0.push((what.to_string(), 0, Vec::new()));
                self.0.len() - 1
            }
        };
        self.0[i].1 += 1;
        if let Some(e) = example
            && self.0[i].2.len() < 5
            && !self.0[i].2.iter().any(|x| x == e)
        {
            self.0[i].2.push(e.to_string());
        }
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn merge(&mut self, other: Tally) {
        for (w, n, ex) in other.0 {
            for _ in 0..n {
                self.add(&w, None);
            }
            let i = self.0.iter().position(|(x, _, _)| *x == w).unwrap();
            for e in ex {
                if self.0[i].2.len() < 5 && !self.0[i].2.contains(&e) {
                    self.0[i].2.push(e);
                }
            }
        }
    }
    /// One line per entry: `what: n (e.g. a, b)`.
    pub fn lines(&self) -> Vec<String> {
        self.0
            .iter()
            .map(|(w, n, ex)| if ex.is_empty() { format!("{w}: {n}") } else { format!("{w}: {n} {}", folio_i18n::tr!("store-tally-examples", examples = ex.join(", "))) })
            .collect()
    }
}

/// Whether a file goes into an open notebook as a page. Anything else is a notebook of its own.
pub fn loose_page(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, e)| ["md", "markdown", "txt", "html", "htm", "csv", "canvas", "docx", "docm", "dotx"].contains(&e.to_ascii_lowercase().as_str()))
}

/// Log what a conversion could not carry over: kind and count (never the examples, they are page or file names).
pub(crate) fn log_tally(event: &'static str, t: &Tally) {
    for (what, n, _) in &t.0 {
        folio_log::info(event, &[("kind", folio_log::text(what)), ("count", (*n).into())]);
    }
}

/// `2026-12-10T18:01:00Z` for a Unix time in milliseconds.
pub(crate) fn iso_from_ms(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

pub(crate) fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod obsidian_tests;
#[cfg(test)]
mod others_tests;
