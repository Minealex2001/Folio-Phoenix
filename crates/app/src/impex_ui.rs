//! «Exportar…» and «Importar…»: one dialog with three phases (choose, running with progress and
//! «Cancelar», summary). The work is done by `folio-interop` off the UI thread: exports read
//! through their own connection (after the writer has flushed), imports run as one job on the
//! writer thread, in one transaction. The last summary stays available from the notebook menu.
//!
//! Debug builds take the destination from `FOLIO_EXPORT_DIR` and the sources from
//! `FOLIO_IMPORT_PATHS` (separated like `PATH`) instead of asking, for automated runs.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::TryRecvError;

use crate::threads::Receiver;
use std::sync::{Arc, Mutex};
use web_time::Duration;

use folio_store::oldvault::{OldStage, OldVault, OldVaultError};
use zeroize::Zeroizing;

use crate::field::{FieldEvent, TextField};

use folio_interop::{ExportFormat, ExportOptions, ExportScope, ImportOptions, Progress, Tally};
use folio_ui::forms::{CheckRow, RadioCard, Segmented};
use folio_ui::motion::Presence;
use folio_ui::overlays::{Dialog, DialogButton, DialogButtonKind};
use folio_ui::prelude::*;
use folio_ui::primitives::ProgressBar;
use folio_ui::surfaces::{Callout, CalloutTone};
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, EventEmitter, FontWeight, PathPromptOptions, Render, SharedString, Subscription, Task, Window, div, px};

use crate::registry::registry;
use crate::writer::WriterHandle;
use folio_core::extensions::{ExporterDesc, ids};

mod from;
#[cfg(not(target_arch = "wasm32"))]
mod notion;
#[cfg(target_arch = "wasm32")]
#[path = "impex_ui/notion_none.rs"]
mod notion;
use from::Source;
pub(crate) use notion::halfway;

/// The registered exporters this build can write, in registry order: the format chosen in the
/// dialog is an index into this list.
fn exporters() -> Vec<(&'static ExporterDesc, ExportFormat)> {
    registry().exporters().filter_map(|e| Some((e, ExportFormat::of_exporter(&e.id)?))).collect()
}

fn exporter_icon(id: &str) -> IconName {
    match id {
        ids::EXPORT_MARKDOWN => IconName::FileText,
        ids::EXPORT_HTML => IconName::Link,
        ids::EXPORT_PDF => IconName::File,
        ids::EXPORT_TEXT => IconName::Type,
        _ => IconName::Puzzle,
    }
}

/// `A, B o C`.
fn spoken_list<'a>(items: impl Iterator<Item = &'a str>) -> String {
    let v: Vec<&str> = items.collect();
    match v.split_last() {
        None => String::new(),
        Some((last, [])) => last.to_string(),
        Some((last, rest)) => folio_i18n::tr!("data-impex-spoken-list", rest = rest.join(", ").as_str(), last = *last),
    }
}

pub enum ImpexEvent {
    /// Pages were imported: reload the tree and open this page.
    Imported(Option<String>),
    /// A notebook was made from an import: open it (by id).
    NewNotebook(String),
    /// A Folio backup was picked: restore it (the backups flow takes over).
    Restore(PathBuf),
    /// What went on with the column closed ended; `made`: there is a notebook to open.
    Ended { text: String, made: bool },
}

#[derive(Clone)]
pub enum Job {
    /// Export; `page` is the page the menu was opened on (id, title, has subpages).
    Export { page: Option<(String, String, bool)> },
    /// Import into the open notebook; `wrap`: under a new page (the notebook already has pages).
    Import { wrap: bool },
    /// Make a new notebook (in this data folder) from the import: the create screen's «Importar…».
    ImportNew { data: PathBuf },
    /// «Pasar a una libreta nueva…» of a section (id, title): a new notebook with its pages, then the section
    /// goes to this notebook's trash.
    SectionOut { id: String, title: String },
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Choose,
    Running,
    Done,
    /// «Folio anterior»: the old app's notebooks found on this machine.
    OldList,
    /// «Folio anterior»: the password of the chosen one, and the options.
    OldUnlock,
    /// A Notion export with several teamspaces: which ones, and as sections or notebooks.
    Teamspaces,
    /// Into an open notebook only loose pages go: what was chosen is a whole notebook (OneNote, a Notion
    /// or Obsidian export, a folder…), offered as a new notebook instead (decided by the owner, 2026-12-19).
    IsNotebook,
    /// How to take the notes out of the application chosen (`ImpexView::source`), and the button.
    Steps,
    /// Notion: connect, or an exported ZIP.
    NotionWays,
    /// «Conectar con Notion» (`notion.rs`): the permission, what to bring, and the copy.
    Connect,
    Pick,
    Copying,
}

/// A file that enters an open notebook as a page (anything else is a notebook of its own).
fn loose_page(p: &std::path::Path) -> bool {
    folio_store::fs::is_file(&p) && p.file_name().and_then(|n| n.to_str()).is_some_and(folio_interop::loose_page)
}

/// A running old-notebook migration, shared with its worker thread.
#[derive(Default)]
struct OldRun {
    /// The password was accepted (the worker goes on with the import).
    unlocked: AtomicBool,
    cancel: AtomicBool,
    /// (stage text, done, total)
    state: Mutex<(String, usize, usize)>,
}

impl OldRun {
    fn set(&self, stage: &str, done: usize, total: usize) {
        if let Ok(mut g) = self.state.lock() {
            *g = (stage.to_string(), done, total);
        }
    }
}

enum OldOutcome {
    Wrong,
    Done(Result<(folio_store::ImportReport, String, String, bool), String>),
}

pub struct ImpexView {
    job: Job,
    phase: Phase,
    presence: Presence,
    /// The app is behind (not the first use).
    pub over_app: bool,
    db: PathBuf,
    writer: Option<WriterHandle>,
    notebook: String,
    encrypted: bool,
    /// Export: 0 this page, 1 with subpages, 2 the whole notebook.
    scope: usize,
    format: usize,
    zip: bool,
    progress: Arc<Progress>,
    /// Title and lines of the summary (or the error).
    summary: Option<(String, Vec<String>, bool)>,
    open_after: Option<String>,
    open_notebook: Option<String>,
    task: Option<Task<()>>,
    /// The data folder new notebooks go to (the old-notebook migration always makes one).
    data: Option<PathBuf>,
    /// Where the old app's notebooks were looked for, and what was found.
    old_dirs: Vec<PathBuf>,
    old: Vec<OldVault>,
    old_sel: usize,
    old_pw: Entity<TextField>,
    /// Encrypt the new notebook with the old password (on by default).
    old_encrypt: bool,
    old_error: Option<String>,
    /// The password is being checked before an export.
    checking: bool,
    old_run: Option<Arc<OldRun>>,
    /// Focus the password field when next drawn.
    focus_pw: bool,
    /// The Notion teamspaces of the chosen sources (and whether each is chosen), and those sources.
    teamspaces: Vec<(folio_interop::Teamspace, bool)>,
    ts_sources: Vec<PathBuf>,
    /// Each teamspace in its own new notebook (instead of a section each).
    ts_own: bool,
    /// The application the notes come from.
    source: Source,
    far: notion::Far,
    _subs: Vec<Subscription>,
}

impl EventEmitter<ImpexEvent> for ImpexView {}

fn tally_lines(title: &str, t: &Tally, out: &mut Vec<String>) {
    if t.is_empty() {
        return;
    }
    out.push(title.to_string());
    out.extend(t.lines().into_iter().map(|l| format!("  · {l}")));
}

fn size(b: u64) -> String {
    if b < 1_000_000 { format!("{} KB", b.div_ceil(1000)) } else { format!("{} MB", folio_i18n::decimal(b as f64 / 1e6, 1)) }
}

fn secs(d: Duration) -> String {
    if d.as_millis() < 100 { folio_i18n::tr!("data-impex-under-tenth") } else { format!("{} s", folio_i18n::decimal(d.as_secs_f64(), 1)) }
}

/// «3 páginas · 40 bloques · 1 adjunto».
fn counts_line(pages: usize, blocks: usize, attachments: usize) -> String {
    format!(
        "{} · {} · {}",
        folio_i18n::tr!("data-impex-n-pages", count = pages as i64),
        folio_i18n::tr!("data-impex-n-blocks", count = blocks as i64),
        folio_i18n::tr!("data-impex-n-attachments", count = attachments as i64)
    )
}

fn env_path(var: &str) -> Option<std::ffi::OsString> {
    if cfg!(debug_assertions) { std::env::var_os(var) } else { None }
}

impl ImpexView {
    pub fn new(job: Job, db: PathBuf, writer: Option<WriterHandle>, notebook: String, cx: &mut Context<Self>) -> Self {
        let encrypted = crate::keys::is_encrypted(&db);
        let scope = match &job {
            Job::Export { page: Some((_, _, true)) } => 1,
            Job::Export { page: Some(_) } => 0,
            _ => 2,
        };
        let mut presence = Presence::new(false);
        presence.set(true, tokens(cx).motion_base, cx);
        let out = matches!(job, Job::Export { .. });
        let hint = if out { String::new() } else { folio_i18n::tr!("data-impex-old-pw-placeholder") };
        let old_pw = cx.new(|cx| TextField::secret("old-pw", &hint, cx));
        let subs = vec![cx.subscribe(&old_pw, |this, _, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit if matches!(this.job, Job::Export { .. }) => this.ask_then_export(cx),
            FieldEvent::Submit => this.start_old_import(cx),
            FieldEvent::Changed => {
                this.old_error = None;
                cx.notify();
            }
            FieldEvent::Escape => {}
        })];
        let far_field = cx.new(|cx| TextField::secret("notion-token", &folio_i18n::tr!("data-impex-notion-paste"), cx));
        let mut subs = subs;
        subs.push(cx.subscribe(&far_field, |this, _, ev: &FieldEvent, cx| {
            if matches!(ev, FieldEvent::Submit) {
                this.far_ask(cx)
            }
        }));
        let data = match &job {
            Job::ImportNew { data } => Some(data.clone()),
            _ => None,
        };
        Self {
            data,
            old_dirs: Vec::new(),
            old: Vec::new(),
            old_sel: 0,
            old_pw,
            old_encrypt: true,
            old_error: None,
            checking: false,
            old_run: None,
            focus_pw: false,
            teamspaces: Vec::new(),
            ts_sources: Vec::new(),
            ts_own: false,
            source: Source::Files,
            far: notion::Far::new(far_field),
            _subs: subs,
            job,
            phase: Phase::Choose,
            presence,
            over_app: false,
            db,
            writer,
            notebook,
            encrypted,
            scope,
            format: 0,
            zip: false,
            progress: Arc::new(Progress::new()),
            summary: None,
            open_after: None,
            open_notebook: None,
            task: None,
        }
    }

    /// Where new notebooks go (for the «Folio anterior» migration from an open notebook).
    pub fn with_data(mut self, data: Option<PathBuf>) -> Self {
        if self.data.is_none() {
            self.data = data;
        }
        self
    }

    /// Show again (the last summary, or a new job).
    pub fn reopen(&mut self, cx: &mut Context<Self>) {
        self.presence.set(true, tokens(cx).motion_base, cx);
        cx.notify();
    }

    pub fn is_open(&self) -> bool {
        self.presence.mounted()
    }

    pub fn has_summary(&self) -> bool {
        self.phase == Phase::Done
    }

    /// An import or export, or an old-notebook migration, is under way.
    pub fn is_running(&self) -> bool {
        self.phase == Phase::Running || self.old_run.is_some() || self.far.busy
    }

    pub(crate) fn close(&mut self, cx: &mut Context<Self>) {
        if self.is_running() {
            // What comes from Notion goes on with the column closed.
            if self.far.busy && self.over_app {
                self.presence.set(false, tokens(cx).motion_base, cx);
                cx.notify();
            }
            return;
        }
        if matches!(self.phase, Phase::Connect | Phase::Pick) {
            self.far_stop(cx);
            self.far_leave(true, cx);
        }
        self.old_pw.update(cx, |f, cx| f.clear(cx));
        self.presence.set(false, tokens(cx).motion_base, cx);
        if let Some(id) = self.open_after.take() {
            cx.emit(ImpexEvent::Imported(Some(id)));
        }
        if let Some(id) = self.open_notebook.take() {
            cx.emit(ImpexEvent::NewNotebook(id));
        }
        cx.notify();
    }

    fn page_title(&self) -> String {
        match &self.job {
            Job::Export { page: Some((_, t, _)) } if !t.trim().is_empty() => t.clone(),
            Job::Export { page: Some(_) } => folio_i18n::tr!("common-untitled"),
            _ => self.notebook.clone(),
        }
    }

    // -- export -------------------------------------------------------------------------------

    /// What comes out of an encrypted notebook is not encrypted: whoever takes it out shows first that it is theirs.
    fn ask_then_export(&mut self, cx: &mut Context<Self>) {
        if self.checking {
            return;
        }
        if !self.encrypted {
            return self.start_export(cx);
        }
        if self.old_pw.read(cx).is_empty() {
            self.old_pw.update(cx, |f, cx| f.fail(cx));
            return;
        }
        let pw = Zeroizing::new(self.old_pw.read(cx).value().to_string());
        let db = self.db.clone();
        self.checking = true;
        self.old_error = None;
        cx.notify();
        self.task = Some(cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::keys::verify_password(&db, &pw) }).await;
            this.update(cx, |this, cx| {
                this.checking = false;
                match res {
                    Ok(()) => {
                        this.old_pw.update(cx, |f, cx| f.clear(cx));
                        this.start_export(cx);
                    }
                    Err(e) => {
                        crate::diag::info("export: the password was not accepted", &[("error", crate::diag::err(&e))]);
                        this.old_error = Some(match e.downcast_ref::<folio_store::CryptoError>() {
                            Some(folio_store::CryptoError::WrongPassword) => folio_i18n::tr!("data-security-dlg-wrong-pw"),
                            Some(folio_store::CryptoError::LockedOut { retry_after_ms }) => folio_i18n::tr!("data-security-dlg-too-many", secs = crate::keys::countdown_secs(*retry_after_ms) as i64),
                            _ => folio_i18n::tr!("data-security-dlg-failed", error = format!("{e:#}").as_str()),
                        });
                        this.old_pw.update(cx, |f, cx| f.fail(cx));
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn start_export(&mut self, cx: &mut Context<Self>) {
        let Some(format) = exporters().get(self.format).map(|(_, f)| *f) else { return };
        let page = match &self.job {
            Job::Export { page } => page.clone(),
            _ => return,
        };
        let scope = match (self.scope, page) {
            (0, Some((id, _, _))) => ExportScope::Page(id),
            (1, Some((id, _, _))) => ExportScope::PageTree(id),
            _ => ExportScope::Notebook,
        };
        let single = matches!(scope, ExportScope::Page(_));
        let zip = self.zip;
        // A file for one page or a ZIP; a folder (a new subfolder is made in it) otherwise.
        let stem = folio_interop::names::safe_stem(&if single { self.page_title() } else { self.notebook.clone() }, "Folio");
        let file_name = format!("{stem}{}", if zip { ".zip" } else { format.ext() });
        let wants_file = single || zip;
        let forced = env_path("FOLIO_EXPORT_DIR").map(|d| if wants_file { PathBuf::from(d).join(&file_name) } else { PathBuf::from(d) });
        #[allow(deprecated)]
        let home = std::env::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let start = Some(home.join("Documents")).filter(|d| folio_store::fs::is_dir(&d)).unwrap_or(home);
        let ask_file = (forced.is_none() && wants_file).then(|| crate::picker::new_path(cx, &start, Some(&file_name)));
        let ask_dir = (forced.is_none() && !wants_file).then(|| {
            crate::picker::paths(cx, PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some(folio_i18n::tr!("data-impex-export-here").into()),
            })
        });
        let (db, writer, notebook) = (self.db.clone(), self.writer.clone(), self.notebook.clone());
        self.task = Some(cx.spawn(async move |this, cx| {
            let dest = match (forced, ask_file, ask_dir) {
                (Some(p), _, _) => Some(p),
                (None, Some(rx), _) => rx.await.ok().and_then(|r| r.ok()).flatten(),
                (None, None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten().and_then(|v| v.into_iter().next()),
                _ => None,
            };
            let Some(dest) = dest else { return };
            if let Err(e) = crate::paths::guard_not_old_app_data(&dest) {
                this.update(cx, |this, cx| {
                    this.summary = Some((folio_i18n::tr!("data-impex-export-failed"), vec![e], true));
                    this.phase = Phase::Done;
                    cx.notify();
                })
                .ok();
                return;
            }
            let progress = Arc::new(Progress::new());
            this.update(cx, |this, cx| {
                this.progress = progress.clone();
                this.phase = Phase::Running;
                cx.notify();
            })
            .ok();
            let p = progress.clone();
            let work = cx.background_spawn(async move {
                if let Some(w) = writer {
                    w.flush(Duration::from_secs(30));
                }
                let store = crate::opener::open_reader(&db).map_err(|e| format!("{e:#}"))?;
                folio_interop::export(&store, &ExportOptions { format, scope, dest, zip, notebook_name: notebook }, &p).map_err(|e| {
                    if e.is::<folio_interop::Cancelled>() { String::new() } else { format!("{e:#}") }
                })
            });
            let poll = Self::poll(this.clone(), cx);
            let res = work.await;
            drop(poll);
            this.update(cx, |this, cx| {
                this.summary = Some(match res {
                    Ok(r) => {
                        let mut lines = vec![
                            format!(
                                "{} · {}",
                                counts_line(r.pages as usize, r.blocks as usize, r.attachments as usize),
                                folio_i18n::tr!("data-impex-size-in-time", size = size(r.bytes).as_str(), time = secs(r.elapsed).as_str())
                            ),
                            folio_i18n::tr!("data-impex-saved-to", path = r.output.display().to_string().as_str()),
                        ];
                        tally_lines(&folio_i18n::tr!("data-impex-export-approx"), &r.approximations, &mut lines);
                        tally_lines(&folio_i18n::tr!("data-impex-export-skipped"), &r.skipped, &mut lines);
                        (folio_i18n::tr!("data-impex-export-done"), lines, false)
                    }
                    Err(e) if e.is_empty() => (folio_i18n::tr!("data-impex-export-cancelled"), vec![folio_i18n::tr!("data-impex-no-half-file")], true),
                    Err(e) => (folio_i18n::tr!("data-impex-export-failed"), vec![e, folio_i18n::tr!("data-impex-no-half-file")], true),
                });
                this.phase = Phase::Done;
                cx.notify();
            })
            .ok();
        }));
    }

    // -- import -------------------------------------------------------------------------------

    fn pick_sources(&mut self, folders: bool, cx: &mut Context<Self>) {
        let forced: Option<Vec<PathBuf>> = env_path("FOLIO_IMPORT_PATHS").map(|v| std::env::split_paths(&v).collect());
        let ask = forced.is_none().then(|| {
            crate::picker::paths(cx, PathPromptOptions {
                files: !folders,
                directories: folders,
                multiple: true,
                prompt: Some(folio_i18n::tr!("data-impex-import-title-plain").into()),
            })
        });
        self.task = Some(cx.spawn(async move |this, cx| {
            let sources = match (forced, ask) {
                (Some(v), _) => Some(v),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten(),
                _ => None,
            };
            let Some(sources) = sources.filter(|s| !s.is_empty()) else { return };
            // A Folio backup goes to its own flow (restore), whichever importer the registry names for it.
            let backup = sources
                .iter()
                .find(|p| p.file_name().and_then(|n| n.to_str()).and_then(|n| registry().importer_for_file(n)).is_some_and(|i| i.id == ids::IMPORT_BACKUP))
                .cloned();
            this.update(cx, |this, cx| match backup {
                Some(b) => {
                    this.presence.set(false, tokens(cx).motion_base, cx);
                    cx.emit(ImpexEvent::Restore(b));
                }
                None if matches!(this.job, Job::Import { .. }) && !sources.iter().all(|p| loose_page(p)) => {
                    this.ts_sources = sources;
                    this.phase = Phase::IsNotebook;
                    cx.notify();
                }
                None => this.check_teamspaces(sources, cx),
            })
            .ok();
        }));
    }

    /// «Crear una libreta nueva» from [`Phase::IsNotebook`]: the same sources, as the create screen's import.
    fn import_as_new(&mut self, cx: &mut Context<Self>) {
        let Some(data) = self.data.clone() else { return };
        self.job = Job::ImportNew { data };
        let sources = std::mem::take(&mut self.ts_sources);
        self.phase = Phase::Choose;
        self.check_teamspaces(sources, cx);
    }

    fn is_notebook_text(&self, t: &folio_ui::Tokens) -> Vec<AnyElement> {
        let name = match self.ts_sources.as_slice() {
            [one] => format!("“{}”", one.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
            _ => folio_i18n::tr!("data-impex-what-you-chose"),
        };
        vec![
            div()
                .text_color(t.text)
                .child(folio_i18n::tr!("data-impex-is-notebook", name = name.as_str()))
                .into_any_element(),
            div()
                .text_size(t.text_sm)
                .text_color(t.text_muted)
                .child(folio_i18n::tr!("data-impex-only-loose"))
                .into_any_element(),
        ]
    }

    /// A Notion export with two or more teamspaces asks which ones and where; anything else is imported now.
    fn check_teamspaces(&mut self, sources: Vec<PathBuf>, cx: &mut Context<Self>) {
        let list = sources.clone();
        let work = cx.background_spawn(async move { folio_interop::notion_teamspaces(&list, &folio_interop::Limits::default()).unwrap_or_default() });
        self.task = Some(cx.spawn(async move |this, cx| {
            let found = work.await;
            this.update(cx, |this, cx| {
                this.ts_own = false;
                if found.len() < 2 {
                    this.teamspaces.clear();
                    return this.start_import(sources, cx);
                }
                this.teamspaces = found.into_iter().map(|t| (t, true)).collect();
                this.ts_sources = sources;
                this.phase = Phase::Teamspaces;
                cx.notify();
            })
            .ok();
        }));
    }

    fn start_import(&mut self, sources: Vec<PathBuf>, cx: &mut Context<Self>) {
        let wrap = matches!(self.job, Job::Import { wrap: true });
        let name = sources
            .first()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| folio_i18n::tr!("data-impex-default-name"));
        let progress = Arc::new(Progress::new());
        self.progress = progress.clone();
        self.phase = Phase::Running;
        cx.notify();
        let chosen: Vec<String> = self.teamspaces.iter().filter(|t| t.1).map(|t| t.0.name.clone()).collect();
        let own = self.ts_own && !chosen.is_empty();
        let mut opts = ImportOptions { sources, wrapper_title: wrap.then(|| folio_i18n::tr!("data-impex-wrapper-title", name = name.as_str())), ..Default::default() };
        if !self.teamspaces.is_empty() {
            opts.teamspaces = Some(chosen.clone());
        }
        let name = if own { chosen.join("”, “") } else { name };
        let p = progress.clone();
        let rx: Receiver<Result<(folio_interop::ImportReport, Option<String>), String>> = match (&self.job, self.writer.clone()) {
            (_, _) if own => {
                let Some(data) = self.data.clone() else { return };
                let (tx, rx) = crate::threads::channel();
                let _ = crate::threads::Builder::new().name("importar-teamspaces".into()).spawn(move || {
                    let _ = tx.send(import_teamspace_notebooks(&data, &opts.sources, &chosen, &p).map_err(|e| format!("{e:#}")));
                });
                rx
            }
            (Job::ImportNew { data }, _) => {
                // A new notebook made from the import; removed again if the import fails or is cancelled.
                let (data, name) = (data.clone(), name.clone());
                let (tx, rx) = crate::threads::channel();
                let _ = crate::threads::Builder::new().name("importar-libreta-nueva".into()).spawn(move || {
                    let r = make_notebook(&data, &name, |store, _| folio_interop::import(store, &opts, &p)).map(|(r, id)| (r, Some(id)));
                    let _ = tx.send(r.map_err(|e| format!("{e:#}")));
                });
                rx
            }
            (_, Some(writer)) => {
                // Reading and parsing happen here; only the insert runs on the writer thread, so
                // typing in the open page is not held up by a long import.
                let (tx, rx) = crate::threads::channel();
                let _ = crate::threads::Builder::new().name("importar".into()).spawn(move || {
                    let r = match folio_interop::import::prepare(&opts, &p) {
                        Ok(prep) => {
                            let limits = opts.limits.clone();
                            let p2 = p.clone();
                            writer
                                .run_job("import", move |store| folio_interop::import::commit(store, prep, &limits, &p2).map(|r| (r, None)))
                                .recv()
                                .unwrap_or_else(|_| Err(folio_i18n::tr!("data-impex-writer-stopped")))
                        }
                        Err(e) => Err(format!("{e:#}")),
                    };
                    let _ = tx.send(r);
                });
                rx
            }
            _ => return,
        };
        self.task = Some(cx.spawn(async move |this, cx| {
            let poll = Self::poll(this.clone(), cx);
            let res = loop {
                match rx.try_recv() {
                    Ok(r) => break r,
                    Err(TryRecvError::Empty) => cx.background_executor().timer(Duration::from_millis(100)).await,
                    Err(TryRecvError::Disconnected) => break Err(folio_i18n::tr!("data-impex-writer-stopped")),
                }
            };
            drop(poll);
            this.update(cx, |this, cx| {
                let cancelled = this.progress.is_cancelled();
                let nothing = if matches!(this.job, Job::ImportNew { .. }) || own { folio_i18n::tr!("data-impex-no-notebook-made") } else { folio_i18n::tr!("data-impex-no-page-made") };
                this.summary = Some(match res {
                    Ok((r, notebook)) => {
                        let mut lines = import_lines(&r);
                        if r.sections > 0 {
                            lines.push(folio_i18n::tr!("data-impex-n-sections", count = r.sections as i64));
                        }
                        if notebook.is_some() && own {
                            lines.push(folio_i18n::tr!("data-impex-per-teamspace", name = name.as_str()));
                            this.open_notebook = notebook;
                        } else if notebook.is_some() {
                            lines.push(folio_i18n::tr!("data-impex-new-notebook-plain", name = name.as_str()));
                            this.open_notebook = notebook;
                        } else {
                            this.open_after = r.first_page.clone();
                        }
                        (folio_i18n::tr!("data-impex-import-done"), lines, false)
                    }
                    Err(_) if cancelled => (folio_i18n::tr!("data-impex-import-cancelled"), vec![nothing], true),
                    Err(e) => (folio_i18n::tr!("data-impex-import-failed"), vec![e, nothing], true),
                });
                this.phase = Phase::Done;
                cx.notify();
            })
            .ok();
        }));
    }

    /// Repaint while a job runs (the progress lives in atomics).
    fn poll(this: gpui::WeakEntity<Self>, cx: &mut gpui::AsyncApp) -> Task<()> {
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(120)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
    }

    // -- «Folio anterior» ---------------------------------------------------------------------

    /// List the old app's notebooks in `dirs` (its standard folders, or one the user picked).
    fn show_old(&mut self, dirs: Vec<PathBuf>, cx: &mut Context<Self>) {
        let mut found: Vec<OldVault> = Vec::new();
        for d in &dirs {
            for v in folio_store::oldvault::find_old_vaults(d) {
                if !found.iter().any(|f| f.dir == v.dir) {
                    found.push(v);
                }
            }
        }
        self.old_dirs = dirs;
        self.old = found;
        self.old_sel = 0;
        self.old_error = None;
        self.phase = Phase::OldList;
        cx.notify();
    }

    fn open_old(&mut self, cx: &mut Context<Self>) {
        // Debug builds can point at a fixture folder instead of the real one.
        self.show_old(crate::first_run::old_app_dirs(), cx);
    }

    /// Start on «Folio anterior» (the first use's «Traer»): the notebooks in `dirs`, and, when
    /// `select` is one of them, straight to its password step (back goes to the list).
    pub fn open_old_at(&mut self, dirs: Vec<PathBuf>, select: Option<PathBuf>, cx: &mut Context<Self>) {
        self.show_old(dirs, cx);
        if let Some(i) = select.and_then(|d| self.old.iter().position(|v| v.dir == d)) {
            self.old_sel = i;
            self.phase = Phase::OldUnlock;
            self.old_encrypt = true;
            self.old_pw.update(cx, |f, cx| f.clear(cx));
            // focused on the next frame (no window here)
            self.focus_pw = true;
        }
        cx.notify();
    }

    fn pick_old_folder(&mut self, cx: &mut Context<Self>) {
        let rx = crate::picker::paths(cx, PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some(folio_i18n::tr!("data-impex-search-here").into()) });
        self.task = Some(cx.spawn(async move |this, cx| {
            let Some(dir) = rx.await.ok().and_then(|r| r.ok()).flatten().and_then(|v| v.into_iter().next()) else { return };
            this.update(cx, |this, cx| this.show_old(vec![dir], cx)).ok();
        }));
    }

    fn to_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.old.get(self.old_sel).is_none() {
            return;
        }
        self.phase = Phase::OldUnlock;
        self.old_error = None;
        self.old_encrypt = true;
        self.old_pw.update(cx, |f, cx| f.clear(cx));
        self.old_pw.update(cx, |f, cx| f.focus(window, cx));
        cx.notify();
    }

    fn back_to_list(&mut self, cx: &mut Context<Self>) {
        if self.old_run.is_some() {
            return;
        }
        self.old_pw.update(cx, |f, cx| f.clear(cx));
        self.phase = Phase::OldList;
        self.old_error = None;
        cx.notify();
    }

    /// Check the password (one Argon2id derivation), then make the new notebook and import.
    fn start_old_import(&mut self, cx: &mut Context<Self>) {
        if self.phase != Phase::OldUnlock || self.old_run.is_some() {
            return;
        }
        let (Some(old), Some(data)) = (self.old.get(self.old_sel).cloned(), self.data.clone()) else { return };
        if old.encrypted && self.old_pw.read(cx).is_empty() {
            self.old_pw.update(cx, |f, cx| f.fail(cx));
            return;
        }
        let pw = Zeroizing::new(self.old_pw.read(cx).value().to_string());
        self.old_pw.update(cx, |f, cx| {
            f.clear(cx);
            f.set_disabled(true, cx);
        });
        let encrypt = old.encrypted && self.old_encrypt;
        let run = Arc::new(OldRun::default());
        run.set(&if old.encrypted { folio_i18n::tr!("data-impex-stage-checking-pw") } else { folio_i18n::tr!("data-impex-stage-preparing") }, 0, 0);
        self.old_run = Some(run.clone());
        self.old_error = None;
        cx.notify();
        let (tx, rx) = crate::threads::channel::<OldOutcome>();
        let _ = crate::threads::Builder::new().name("importar-antigua".into()).spawn(move || {
            let key = if old.encrypted {
                match folio_store::oldvault::unlock_old_vault(&old, &pw) {
                    Ok(k) => Some(k),
                    Err(OldVaultError::WrongPassword) => {
                        crate::diag::info("import: wrong password for the old-app notebook", &[]);
                        let _ = tx.send(OldOutcome::Wrong);
                        return;
                    }
                    Err(e) => {
                        crate::diag::error("import: could not open the old-app notebook", &[("error", crate::diag::err(&e))]);
                        let _ = tx.send(OldOutcome::Done(Err(e.to_string())));
                        return;
                    }
                }
            } else {
                None
            };
            run.unlocked.store(true, Ordering::Relaxed);
            if encrypt {
                run.set(&folio_i18n::tr!("data-impex-stage-prep-encrypt"), 0, 0);
            }
            let r2 = run.clone();
            let res = crate::opener::import_old_notebook(&data, &old, key.as_ref(), encrypt.then_some(pw.as_str()), &mut |st, done, total| {
                let text = match st {
                    OldStage::Reading => folio_i18n::tr!("data-impex-stage-reading"),
                    OldStage::Pages => folio_i18n::tr!("data-impex-stage-pages"),
                    OldStage::Attachments => folio_i18n::tr!("data-impex-stage-attachments"),
                };
                r2.set(&text, done, total);
                !r2.cancel.load(Ordering::Relaxed)
            });
            drop(key);
            let out = res.map(|(info, rep)| (rep, info.id, info.name, encrypt)).map_err(|e| {
                if e.is::<folio_store::Cancelled>() { String::new() } else { format!("{e:#}") }
            });
            let _ = tx.send(OldOutcome::Done(out));
        });
        self.task = Some(cx.spawn(async move |this, cx| {
            let poll = Self::poll(this.clone(), cx);
            let res = loop {
                if let Ok(r) = rx.try_recv() {
                    break r;
                }
                let gone = this
                    .update(cx, |this, cx| {
                        if this.phase == Phase::OldUnlock && this.old_run.as_ref().is_some_and(|r| r.unlocked.load(Ordering::Relaxed)) {
                            this.phase = Phase::Running;
                            cx.notify();
                        }
                    })
                    .is_err();
                if gone {
                    return;
                }
                cx.background_executor().timer(Duration::from_millis(80)).await;
            };
            drop(poll);
            this.update(cx, |this, cx| this.old_finished(res, cx)).ok();
        }));
    }

    fn old_finished(&mut self, res: OldOutcome, cx: &mut Context<Self>) {
        self.old_run = None;
        self.old_pw.update(cx, |f, cx| f.set_disabled(false, cx));
        let res = match res {
            OldOutcome::Wrong => {
                self.phase = Phase::OldUnlock;
                self.old_error = Some(folio_i18n::tr!("data-impex-old-wrong-pw").into());
                self.old_pw.update(cx, |f, cx| f.fail(cx));
                cx.notify();
                return;
            }
            OldOutcome::Done(r) => r,
        };
        let kept = folio_i18n::tr!("data-impex-old-kept");
        self.summary = Some(match res {
            Ok((r, id, name, encrypted)) => {
                let att = r.attachments.clone().unwrap_or_default();
                let mut lines = vec![
                    format!("{} · {}", counts_line(r.pages as usize, r.blocks as usize, att.files as usize), secs(r.elapsed)),
                    if encrypted {
                        folio_i18n::tr!("data-impex-old-new-encrypted", name = name.as_str())
                    } else {
                        folio_i18n::tr!("data-impex-new-notebook-plain", name = name.as_str())
                    },
                    kept,
                    folio_i18n::tr!("data-impex-old-brought"),
                ];
                let mut approx = Vec::new();
                if r.duplicate_or_empty_block_ids > 0 {
                    approx.push(format!("  · {}", folio_i18n::tr!("data-impex-old-dup-ids", count = r.duplicate_or_empty_block_ids as i64)));
                }
                if r.tree_json_unreadable {
                    approx.push(format!("  · {}", folio_i18n::tr!("data-impex-old-tree-unreadable")));
                }
                if !approx.is_empty() {
                    lines.push(folio_i18n::tr!("data-impex-import-approx"));
                    lines.extend(approx);
                }
                let mut left: Vec<String> = r.left_behind.iter().map(|(what, n)| format!("  · {n} × {what}")).collect();
                if r.pages_load_failed > 0 {
                    left.push(format!("  · {}", folio_i18n::tr!("data-impex-old-pages-failed", count = r.pages_load_failed as i64)));
                }
                if att.missing_files > 0 {
                    left.push(format!("  · {}", folio_i18n::tr!("data-impex-old-att-missing", count = att.missing_files as i64)));
                }
                if att.failed > 0 {
                    left.push(format!("  · {}", folio_i18n::tr!("data-impex-old-att-failed", count = att.failed as i64)));
                }
                if !left.is_empty() {
                    lines.push(folio_i18n::tr!("data-impex-old-left-behind"));
                    lines.extend(left);
                }
                self.open_notebook = Some(id);
                (folio_i18n::tr!("data-impex-old-done"), lines, false)
            }
            Err(e) if e.is_empty() => (folio_i18n::tr!("data-impex-import-cancelled"), vec![folio_i18n::tr!("data-impex-no-notebook-made"), kept], true),
            Err(e) => (folio_i18n::tr!("data-impex-import-failed"), vec![e, folio_i18n::tr!("data-impex-no-notebook-made"), kept], true),
        });
        self.phase = Phase::Done;
        cx.notify();
    }

    fn old_list(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = vec![Callout::new().tone(CalloutTone::Info).icon(IconName::ShieldCheck).text(folio_i18n::tr!("data-impex-old-readonly")).into_any_element()];
        if self.old.is_empty() {
            out.push(
                div()
                    .text_color(t.text_secondary)
                    .child(if self.old_dirs.is_empty() {
                        folio_i18n::tr!("data-impex-old-no-folder")
                    } else {
                        folio_i18n::tr!("data-impex-old-none")
                    })
                    .into_any_element(),
            );
        } else {
            let mut list = div().id("old-list").flex().flex_col().gap(t.space_2).max_h(px(300.)).overflow_y_scroll();
            for (i, v) in self.old.iter().enumerate() {
                let mut desc = vec![if v.encrypted { folio_i18n::tr!("data-impex-old-encrypted") } else { folio_i18n::tr!("data-impex-old-plain") }];
                desc.push(size(v.bytes));
                if let Some(ms) = v.modified_ms {
                    let iso = folio_core::calendar::date::iso(ms.div_euclid(86_400_000));
                    let p: Vec<&str> = iso.split('-').collect();
                    if p.len() == 3 {
                        desc.push(folio_i18n::tr!("data-impex-old-changed", day = p[2], month = p[1], year = p[0]));
                    }
                }
                let mut card = RadioCard::new(SharedString::from(format!("old-{i}")), if v.encrypted { IconName::Lock } else { IconName::BookOpen }, v.label(), desc.join(" · "), self.old_sel == i)
                    .on_select(cx.listener(move |this, _, _, cx| {
                        this.old_sel = i;
                        cx.notify();
                    }));
                if v.format == folio_store::oldvault::OldFormat::Monolithic {
                    card = card.chip(folio_i18n::tr!("data-impex-old-format"));
                }
                list = list.child(div().flex_none().child(card));
            }
            out.push(list.into_any_element());
        }
        if let Some(d) = self.old_dirs.first() {
            out.push(div().text_size(t.text_sm).text_color(t.text_muted).child(folio_i18n::tr!("data-impex-searched-in", path = d.display().to_string().as_str())).into_any_element());
        }
        out
    }

    fn old_unlock(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(v) = self.old.get(self.old_sel) else { return Vec::new() };
        let busy = self.old_run.is_some();
        let mut out = Vec::new();
        if v.encrypted {
            out.push(div().text_color(t.text_secondary).child(folio_i18n::tr!("data-impex-old-type-pw")).into_any_element());
            out.push(self.old_pw.clone().into_any_element());
            if let Some(e) = &self.old_error {
                out.push(div().text_size(t.text_sm).text_color(t.danger_text).child(e.clone()).into_any_element());
            }
            if busy {
                out.push(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.space_1)
                        .child(div().text_size(t.text_sm).text_color(t.text_secondary).child(folio_i18n::tr!("data-impex-old-checking")))
                        .child(ProgressBar::new(0.0).animated("old-kdf"))
                        .into_any_element(),
                );
            }
            out.push(
                CheckRow::new("old-encrypt", self.old_encrypt, folio_i18n::tr!("data-impex-old-encrypt-new"))
                    .detail(folio_i18n::tr!("data-impex-old-encrypt-new-detail"))
                    .on_change({
                        let me = cx.entity().downgrade();
                        move |on, _, cx| {
                            me.update(cx, |this, cx| {
                                this.old_encrypt = on;
                                cx.notify();
                            })
                            .ok();
                        }
                    })
                    .into_any_element(),
            );
        } else {
            out.push(div().text_color(t.text_secondary).child(folio_i18n::tr!("data-impex-old-not-encrypted")).into_any_element());
        }
        out.push(
            div()
                .flex()
                .flex_col()
                .gap(t.space_1)
                .text_size(t.text_sm)
                .text_color(t.text_muted)
                .child(folio_i18n::tr!("data-impex-old-will-bring"))
                .child(folio_i18n::tr!("data-impex-old-wont-bring"))
                .child(folio_i18n::tr!("data-impex-old-untouched"))
                .into_any_element(),
        );
        out
    }

    // -- rendering ----------------------------------------------------------------------------

    fn choose_export(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let has_page = matches!(self.job, Job::Export { page: Some(_) });
        let has_kids = matches!(self.job, Job::Export { page: Some((_, _, true)) });
        let label = |s: String| div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_secondary).child(s);
        let mut scopes = div().flex().flex_col().gap(t.space_2);
        let opts: [(usize, IconName, String, String, bool); 3] = [
            (0, IconName::FileText, folio_i18n::tr!("data-impex-scope-page"), folio_i18n::tr!("data-impex-scope-page-detail", title = self.page_title().as_str()), has_page),
            (1, IconName::Layers, folio_i18n::tr!("data-impex-scope-tree"), folio_i18n::tr!("data-impex-scope-tree-detail"), has_kids),
            (2, IconName::BookOpen, folio_i18n::tr!("data-impex-scope-all"), folio_i18n::tr!("data-impex-scope-all-detail", name = self.notebook.as_str()), true),
        ];
        for (i, icon, title, desc, on) in opts {
            if !on {
                continue;
            }
            scopes = scopes.child(RadioCard::new(SharedString::from(format!("exp-scope-{i}")), icon, title, desc, self.scope == i).on_select(cx.listener(
                move |this, _, _, cx| {
                    this.scope = i;
                    cx.notify();
                },
            )));
        }
        out.push(div().flex().flex_col().gap(t.space_2).child(label(folio_i18n::tr!("data-impex-what-export"))).child(scopes).into_any_element());
        out.push(
            div()
                .flex()
                .flex_col()
                .gap(t.space_2)
                .child(label(folio_i18n::tr!("data-impex-format")))
                .child(
                    Segmented::new(
                        "exp-format",
                        exporters().iter().map(|(e, _)| (SharedString::from(e.label.clone()), Some(exporter_icon(&e.id)))).collect(),
                        self.format,
                    )
                    .on_select({
                        let me = cx.entity().downgrade();
                        move |i, _, cx| {
                            me.update(cx, |this, cx| {
                                this.format = i;
                                cx.notify();
                            })
                            .ok();
                        }
                    }),
                )
                .child(div().text_size(t.text_sm).text_color(t.text_muted).child(SharedString::from(
                    exporters().get(self.format).map(|(e, _)| e.description.clone()).unwrap_or_default(),
                )))
                .into_any_element(),
        );
        out.push(
            CheckRow::new("exp-zip", self.zip, folio_i18n::tr!("data-impex-zip"))
                .detail(folio_i18n::tr!("data-impex-zip-detail"))
                .on_change({
                    let me = cx.entity().downgrade();
                    move |v, _, cx| {
                        me.update(cx, |this, cx| {
                            this.zip = v;
                            cx.notify();
                        })
                        .ok();
                    }
                })
                .into_any_element(),
        );
        let warn = if self.encrypted {
            folio_i18n::tr!("data-impex-warn-encrypted")
        } else {
            folio_i18n::tr!("data-impex-warn-plain")
        };
        out.push(Callout::new().tone(if self.encrypted { CalloutTone::Warning } else { CalloutTone::Info }).icon(IconName::ShieldCheck).text(warn).into_any_element());
        if self.encrypted {
            out.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_2)
                    .child(label(folio_i18n::tr!("data-impex-export-pw")))
                    .child(self.old_pw.clone())
                    .children(self.old_error.clone().map(|e| div().text_size(t.text_sm).text_color(t.danger).child(e)))
                    .into_any_element(),
            );
        }
        out
    }

    /// «Importar páginas»: what can enter an open notebook.
    fn loose_pages(&self, t: &folio_ui::Tokens) -> Vec<AnyElement> {
        vec![
            div()
                .flex()
                .items_start()
                .gap(t.space_3)
                .child(Icon::new(IconName::FileText).size(t.icon_lg).color(t.accent_text))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_color(t.text_strong).font_weight(FontWeight::MEDIUM).child(folio_i18n::tr!("data-impex-loose-pages")))
                        .child(div().text_size(t.text_sm).text_color(t.text_muted).child(folio_i18n::tr!("data-impex-loose-pages-detail"))),
                )
                .into_any_element(),
            div().text_size(t.text_sm).text_color(t.text_muted).child(folio_i18n::tr!("data-impex-note-pages")).into_any_element(),
        ]
    }

    fn running(&self, t: &folio_ui::Tokens) -> Vec<AnyElement> {
        let (done, total, stage) = match &self.old_run {
            Some(r) => r.state.lock().map(|g| (g.1, g.2, g.0.clone())).unwrap_or_default(),
            None => self.progress.snapshot(),
        };
        let cancelled = self.progress.is_cancelled() || self.old_run.as_ref().is_some_and(|r| r.cancel.load(Ordering::Relaxed));
        let note = if cancelled {
            folio_i18n::tr!("data-impex-cancelling")
        } else if self.old_run.is_some() {
            folio_i18n::tr!("data-impex-cancel-note-old")
        } else {
            folio_i18n::tr!("data-impex-cancel-note")
        };
        let frac = if total > 0 { (done as f32 / total as f32).min(1.0) } else { 0.0 };
        vec![
            div()
                .flex()
                .justify_between()
                .text_size(t.text_sm)
                .child(div().text_color(t.text_secondary).child(if stage.is_empty() { folio_i18n::tr!("data-impex-preparing") } else { format!("{stage}…") }))
                .child(div().text_color(t.text_muted).child(if total > 0 { folio_i18n::tr!("data-impex-progress-of", done = done as i64, total = total as i64) } else { String::new() }))
                .into_any_element(),
            ProgressBar::new(frac).animated("impex-progress").into_any_element(),
            div()
                .text_size(t.text_sm)
                .text_color(t.text_muted)
                .child(note)
                .into_any_element(),
        ]
    }

    fn done(&self, t: &folio_ui::Tokens) -> Vec<AnyElement> {
        let Some((_, lines, _)) = &self.summary else { return Vec::new() };
        let list = div().id("impex-summary").flex().flex_col().gap(t.space_1).max_h(px(320.)).overflow_y_scroll().children(lines.iter().map(|l| {
            let sub = l.starts_with("  ");
            div()
                .flex_none()
                .text_size(if sub { t.text_sm } else { t.text_md })
                .text_color(if sub { t.text_muted } else { t.text_secondary })
                .child(l.clone())
        }));
        vec![list.into_any_element()]
    }
}

fn new_store(db: &std::path::Path) -> anyhow::Result<folio_store::Store> {
    let opts = folio_store::StoreOptions { synchronous: folio_store::Synchronous::Normal, actor: "folio-app".into(), cache_kib: 64 * 1024, ..Default::default() };
    folio_store::Store::create(db, opts)
}

/// What came, what changed on the way and what did not come.
fn import_lines(r: &folio_interop::ImportReport) -> Vec<String> {
    let mut lines = vec![format!(
        "{}{} · {}",
        counts_line(r.pages as usize, r.blocks as usize, r.attachments as usize),
        if r.databases > 0 { format!(" · {}", folio_i18n::tr!("data-impex-n-databases", count = r.databases as i64)) } else { String::new() },
        secs(r.elapsed)
    )];
    if r.notion {
        lines.push(folio_i18n::tr!("data-impex-is-notion"));
    }
    if r.onenote > 0 {
        lines.push(folio_i18n::tr!("data-impex-n-onenote", count = r.onenote as i64));
    }
    if r.evernote > 0 {
        lines.push(folio_i18n::tr!("data-impex-n-evernote", count = r.evernote as i64));
    }
    if r.obsidian {
        lines.push(folio_i18n::tr!("data-impex-is-obsidian"));
        lines.extend(r.vault_notes.iter().cloned());
    }
    if r.canvases > 0 {
        lines.push(folio_i18n::tr!("data-impex-n-canvases", count = r.canvases as i64));
    }
    tally_lines(&folio_i18n::tr!("data-impex-import-approx"), &r.approximations, &mut lines);
    tally_lines(&folio_i18n::tr!("data-impex-import-skipped"), &r.skipped, &mut lines);
    lines
}

/// A new notebook in `data` made by `fill`; removed again if that fails or is cancelled.
fn make_notebook(data: &std::path::Path, name: &str, fill: impl FnOnce(&mut folio_store::Store, &crate::notebooks::NotebookInfo) -> anyhow::Result<folio_interop::ImportReport>) -> anyhow::Result<(folio_interop::ImportReport, String)> {
    crate::paths::guard_not_old_app_data(data).map_err(anyhow::Error::msg)?;
    let info = crate::notebooks::create(data, name.trim())?;
    let res = (|| {
        let mut store = new_store(&info.db)?;
        let rep = fill(&mut store, &info)?;
        store.checkpoint()?;
        Ok(rep)
    })();
    match res {
        Ok(rep) => Ok((rep, info.id)),
        Err(e) => {
            if let Err(r) = folio_store::fs::remove_dir_all(&info.dir) {
                crate::diag::warn("import: could not delete the half-made notebook", &[("dir", info.dir.as_path().into()), ("error", crate::diag::err(&r))]);
            }
            Err(e)
        }
    }
}

/// «Cada teamspace en su propia libreta»: a new notebook in `data` per teamspace, with its pages at the top (the
/// ZIP is extracted once). All or nothing: a failure or a cancel removes the notebooks made so far. The
/// reports added up, and the first notebook.
fn import_teamspace_notebooks(data: &std::path::Path, sources: &[PathBuf], names: &[String], p: &Progress) -> anyhow::Result<(folio_interop::ImportReport, Option<String>)> {
    crate::paths::guard_not_old_app_data(data).map_err(anyhow::Error::msg)?;
    let unpacked = folio_interop::unpack(sources, &folio_interop::Limits::default(), None, p)?;
    let mut made: Vec<crate::notebooks::NotebookInfo> = Vec::new();
    let res = (|| -> anyhow::Result<folio_interop::ImportReport> {
        let mut total = folio_interop::ImportReport::default();
        for name in names {
            let info = crate::notebooks::create(data, name.trim())?;
            made.push(info.clone());
            let mut store = new_store(&info.db)?;
            let opts = ImportOptions { sources: unpacked.roots.clone(), teamspaces: Some(vec![name.clone()]), teamspaces_flat: true, ..Default::default() };
            let r = folio_interop::import(&mut store, &opts, p)?;
            store.checkpoint()?;
            total.pages += r.pages;
            total.blocks += r.blocks;
            total.attachments += r.attachments;
            total.databases += r.databases;
            total.notion |= r.notion;
            total.elapsed += r.elapsed;
            total.approximations.merge(r.approximations);
            total.skipped.merge(r.skipped);
        }
        Ok(total)
    })();
    match res {
        Ok(r) => Ok((r, made.first().map(|i| i.id.clone()))),
        Err(e) => {
            for info in &made {
                if let Err(r) = folio_store::fs::remove_dir_all(&info.dir) {
                    crate::diag::warn("import: could not delete the half-made notebook", &[("dir", info.dir.as_path().into()), ("error", crate::diag::err(&r))]);
                }
            }
            Err(e)
        }
    }
}

impl ImpexView {
    // -- teamspaces and sections --------------------------------------------------------------

    fn teamspace_choice(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut list = div().id("ts-list").flex().flex_col().gap(t.space_1).max_h(px(220.)).overflow_y_scroll();
        for (i, (ts, on)) in self.teamspaces.iter().enumerate() {
            let me = cx.entity().downgrade();
            let pages = folio_i18n::tr!("data-impex-n-pages", count = ts.pages as i64);
            list = list.child(div().flex_none().child(CheckRow::new(SharedString::from(format!("ts-{i}")), *on, ts.name.clone()).detail(pages).on_change(move |v, _, cx| {
                me.update(cx, |this, cx| {
                    if let Some(x) = this.teamspaces.get_mut(i) {
                        x.1 = v;
                    }
                    cx.notify();
                })
                .ok();
            })));
        }
        let new = matches!(self.job, Job::ImportNew { .. });
        let mut out = vec![list.into_any_element()];
        out.push(
            RadioCard::new("ts-sections", IconName::Layers, if new { folio_i18n::tr!("data-impex-ts-sections-new") } else { folio_i18n::tr!("data-impex-ts-sections-here") }, folio_i18n::tr!("data-impex-ts-sections-detail"), !self.ts_own)
                .on_select(cx.listener(|this, _, _, cx| {
                    this.ts_own = false;
                    cx.notify();
                }))
                .into_any_element(),
        );
        if self.data.is_some() {
            out.push(
                RadioCard::new("ts-own", IconName::BookOpen, folio_i18n::tr!("data-impex-ts-own"), folio_i18n::tr!("data-impex-ts-own-detail"), self.ts_own)
                    .on_select(cx.listener(|this, _, _, cx| {
                        this.ts_own = true;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        out
    }

    fn import_teamspaces(&mut self, cx: &mut Context<Self>) {
        if !self.teamspaces.iter().any(|t| t.1) {
            return;
        }
        let sources = std::mem::take(&mut self.ts_sources);
        self.start_import(sources, cx);
    }

    fn section_out_text(&self, t: &folio_ui::Tokens) -> Vec<AnyElement> {
        let Job::SectionOut { title, .. } = &self.job else { return Vec::new() };
        vec![
            div()
                .flex()
                .flex_col()
                .gap(t.space_2)
                .text_color(t.text_secondary)
                .child(folio_i18n::tr!("data-impex-section-new", title = title.as_str()))
                .child(folio_i18n::tr!("data-impex-section-trash"))
                .into_any_element(),
            Callout::new()
                .tone(if self.encrypted { CalloutTone::Warning } else { CalloutTone::Info })
                .icon(IconName::ShieldCheck)
                .text(if self.encrypted {
                    folio_i18n::tr!("data-impex-section-warn-enc")
                } else {
                    folio_i18n::tr!("data-impex-section-warn-plain")
                })
                .into_any_element(),
        ]
    }

    /// Copy the section's pages to a new notebook; only when that worked, the section goes to the trash.
    fn start_section_out(&mut self, cx: &mut Context<Self>) {
        let Job::SectionOut { id, title } = self.job.clone() else { return };
        let (Some(data), Some(writer)) = (self.data.clone(), self.writer.clone()) else { return };
        let db = self.db.clone();
        let progress = Arc::new(Progress::new());
        self.progress = progress.clone();
        self.phase = Phase::Running;
        cx.notify();
        let p = progress.clone();
        let (tx, rx) = crate::threads::channel();
        let _ = crate::threads::Builder::new().name("seccion-a-libreta".into()).spawn(move || {
            let r = (|| -> anyhow::Result<(folio_interop::ImportReport, String, Result<(), String>)> {
                crate::paths::guard_not_old_app_data(&data).map_err(anyhow::Error::msg)?;
                writer.flush(Duration::from_secs(30));
                let reader = crate::opener::open_reader(&db)?;
                let info = crate::notebooks::create(&data, title.trim())?;
                let copied = (|| {
                    let mut store = new_store(&info.db)?;
                    let r = folio_interop::copy_children(&reader, &id, &mut store, None, &p)?;
                    store.checkpoint()?;
                    Ok(r)
                })();
                drop(reader);
                let rep = match copied {
                    Ok(r) => r,
                    Err(e) => {
                        if let Err(r) = folio_store::fs::remove_dir_all(&info.dir) {
                            crate::diag::warn("section: could not delete the half-made notebook", &[("dir", info.dir.as_path().into()), ("error", crate::diag::err(&r))]);
                        }
                        return Err(e);
                    }
                };
                let trashed = writer.run_job("section-out", move |s| s.delete_section(&id, None)).recv().unwrap_or_else(|_| Err(folio_i18n::tr!("data-impex-writer-stopped")));
                Ok((rep, info.id, trashed))
            })();
            let _ = tx.send(r.map_err(|e| format!("{e:#}")));
        });
        self.task = Some(cx.spawn(async move |this, cx| {
            let poll = Self::poll(this.clone(), cx);
            let res = loop {
                match rx.try_recv() {
                    Ok(r) => break r,
                    Err(TryRecvError::Empty) => cx.background_executor().timer(Duration::from_millis(100)).await,
                    Err(TryRecvError::Disconnected) => break Err(folio_i18n::tr!("data-impex-process-stopped")),
                }
            };
            drop(poll);
            this.update(cx, |this, cx| {
                let cancelled = this.progress.is_cancelled();
                let kept = folio_i18n::tr!("data-impex-section-kept");
                this.summary = Some(match res {
                    Ok((r, nb, trashed)) => {
                        let mut lines = vec![format!("{} · {}", counts_line(r.pages as usize, r.blocks as usize, r.attachments as usize), secs(r.elapsed))];
                        match trashed {
                            Ok(()) => {
                                lines.push(folio_i18n::tr!("data-impex-section-trashed"));
                                cx.emit(ImpexEvent::Imported(None));
                            }
                            Err(e) => lines.push(folio_i18n::tr!("data-impex-section-trash-failed", error = e.to_string().as_str())),
                        }
                        tally_lines(&folio_i18n::tr!("data-impex-copy-approx"), &r.approximations, &mut lines);
                        tally_lines(&folio_i18n::tr!("data-impex-copy-skipped"), &r.skipped, &mut lines);
                        this.open_notebook = Some(nb);
                        (folio_i18n::tr!("data-impex-section-done"), lines, false)
                    }
                    Err(_) if cancelled => (folio_i18n::tr!("data-impex-cancelled"), vec![kept], true),
                    Err(e) => (folio_i18n::tr!("data-impex-section-failed"), vec![e, kept], true),
                });
                this.phase = Phase::Done;
                cx.notify();
            })
            .ok();
        }));
    }
}

impl Render for ImpexView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        if std::mem::take(&mut self.focus_pw) && self.phase == Phase::OldUnlock {
            self.old_pw.update(cx, |f, cx| f.focus(window, cx));
        }
        if std::mem::take(&mut self.far.focus) && self.phase == Phase::Connect {
            self.far.field.update(cx, |f, cx| f.focus(window, cx));
        }
        let export = matches!(self.job, Job::Export { .. });
        let (title, sub, icon, danger) = match (self.phase, &self.summary) {
            (Phase::Done, Some((title, _, bad))) => (title.clone(), None, if *bad { IconName::CircleAlert } else { IconName::CircleCheck }, *bad),
            (Phase::Running, _) => (if export { folio_i18n::tr!("data-impex-exporting") } else { folio_i18n::tr!("data-impex-importing") }, None, if export { IconName::Upload } else { IconName::Download }, false),
            (Phase::OldList, _) => (folio_i18n::tr!("data-impex-prev-folio"), Some(folio_i18n::tr!("data-impex-pick-notebook")), IconName::History, false),
            (Phase::OldUnlock, _) => {
                let name = self.old.get(self.old_sel).map(|v| v.label()).unwrap_or_default();
                let enc = self.old.get(self.old_sel).is_some_and(|v| v.encrypted);
                (if enc { folio_i18n::tr!("data-impex-unlock-title", name = name.as_str()) } else { folio_i18n::tr!("data-impex-import-title", name = name.as_str()) }, Some(folio_i18n::tr!("data-impex-old-to-new")), if enc { IconName::Lock } else { IconName::History }, false)
            }
            (Phase::Teamspaces, _) => (
                folio_i18n::tr!("data-impex-notion-title"),
                Some(folio_i18n::tr!("data-impex-notion-sub", count = self.teamspaces.len() as i64)),
                IconName::Download,
                false,
            ),
            _ if matches!(self.job, Job::SectionOut { .. }) => {
                let busy = self.phase == Phase::Running;
                (if busy { folio_i18n::tr!("data-impex-moving") } else { folio_i18n::tr!("data-impex-move") }, None, IconName::BookOpen, false)
            }
            _ if export => (folio_i18n::tr!("data-impex-export-title"), Some(folio_i18n::tr!("data-impex-export-sub", formats = spoken_list(exporters().iter().map(|(e, _)| e.label.as_str())).as_str())), IconName::Upload, false),
            (Phase::IsNotebook, _) => (folio_i18n::tr!("data-impex-is-nb-title"), None, IconName::BookOpen, false),
            _ if matches!(self.job, Job::Import { .. }) => (folio_i18n::tr!("data-impex-pages-title"), Some(folio_i18n::tr!("data-impex-pages-sub", name = self.notebook.as_str())), IconName::Download, false),
            (Phase::Steps | Phase::NotionWays | Phase::Connect | Phase::Pick | Phase::Copying, _) => (String::new(), None, IconName::Download, false), // (its own heading: `from.rs`)
            _ => (folio_i18n::tr!("data-impex-from-title"), Some(folio_i18n::tr!("data-impex-from-sub")), IconName::Download, false),
        };
        let body = match self.phase {
            Phase::Choose if export => self.choose_export(&t, cx),
            Phase::Choose if matches!(self.job, Job::SectionOut { .. }) => self.section_out_text(&t),
            Phase::Teamspaces => self.teamspace_choice(&t, cx),
            Phase::IsNotebook => self.is_notebook_text(&t),
            Phase::Choose if matches!(self.job, Job::Import { .. }) => self.loose_pages(&t),
            Phase::Choose => self.sources(&t, cx),
            Phase::Steps => self.steps(&t, cx),
            Phase::NotionWays => self.notion_ways(&t, cx),
            Phase::Connect => self.connect(&t, cx),
            Phase::Pick => self.pick(&t, cx),
            Phase::Copying => self.copying(&t, cx),
            Phase::Running => self.running(&t),
            Phase::Done => self.done(&t),
            Phase::OldList => self.old_list(&t, cx),
            Phase::OldUnlock => self.old_unlock(&t, cx),
        };
        let own_heading = title.is_empty();
        let mut d = Dialog::new(title);
        if !own_heading {
            d = d.icon(icon, danger);
        }
        d = d
            .width(px(520.))
            .leaving(!self.presence.is_open())
            .epoch(self.presence.epoch() * 16 + self.phase as usize)
            .children(body);
        if let Some(s) = sub {
            d = d.subtitle(s);
        }
        d = match self.phase {
            Phase::Choose if export => d
                .action(DialogButton::new(folio_i18n::tr!("common-cancel")).on_click(cx.listener(|this, _, _, cx| this.close(cx))))
                .action(DialogButton::new(folio_i18n::tr!("data-impex-export-btn")).kind(DialogButtonKind::Primary).on_click(cx.listener(|this, _, _, cx| this.ask_then_export(cx)))),
            Phase::Choose if matches!(self.job, Job::SectionOut { .. }) => d
                .action(DialogButton::new(folio_i18n::tr!("common-cancel")).on_click(cx.listener(|this, _, _, cx| this.close(cx))))
                .action(DialogButton::new(folio_i18n::tr!("data-impex-move")).kind(DialogButtonKind::Primary).on_click(cx.listener(|this, _, _, cx| this.start_section_out(cx)))),
            Phase::Teamspaces => d
                .action(DialogButton::new(folio_i18n::tr!("common-back")).on_click(cx.listener(|this, _, _, cx| {
                    this.teamspaces.clear();
                    this.phase = Phase::Choose;
                    cx.notify();
                })))
                .action(DialogButton::new(folio_i18n::tr!("data-impex-import-title-plain")).kind(DialogButtonKind::Primary).on_click(cx.listener(|this, _, _, cx| this.import_teamspaces(cx)))),
            Phase::IsNotebook => {
                let d = d.action(DialogButton::new(folio_i18n::tr!("common-back")).on_click(cx.listener(|this, _, _, cx| {
                    this.ts_sources.clear();
                    this.phase = Phase::Choose;
                    cx.notify();
                })));
                if self.data.is_some() { d.action(DialogButton::new(folio_i18n::tr!("data-impex-create-notebook")).kind(DialogButtonKind::Primary).on_click(cx.listener(|this, _, _, cx| this.import_as_new(cx)))) } else { d }
            }
            Phase::Choose if matches!(self.job, Job::Import { .. }) => {
                let d = d.action(DialogButton::new(folio_i18n::tr!("common-cancel")).on_click(cx.listener(|this, _, _, cx| this.close(cx))));
                let d = if let Some(data) = self.data.clone() {
                    d.action(DialogButton::new(folio_i18n::tr!("data-impex-import-notebook")).on_click(cx.listener(move |this, _, _, cx| {
                        this.job = Job::ImportNew { data: data.clone() };
                        cx.notify();
                    })))
                } else {
                    d
                };
                d.action(DialogButton::new(folio_i18n::tr!("data-impex-pick-files")).kind(DialogButtonKind::Primary).on_click(cx.listener(|this, _, _, cx| this.pick_sources(false, cx))))
            }
            Phase::Choose | Phase::NotionWays => d.action(DialogButton::new(folio_i18n::tr!("common-cancel")).on_click(cx.listener(|this, _, _, cx| this.close(cx)))),
            Phase::Steps => {
                let folders = self.source.folders();
                d.action(DialogButton::new(folio_i18n::tr!("common-cancel")).on_click(cx.listener(|this, _, _, cx| this.close(cx)))).action(
                    DialogButton::new(if folders { folio_i18n::tr!("data-impex-pick-folder") } else { folio_i18n::tr!("data-impex-pick-files") })
                        .kind(DialogButtonKind::Primary)
                        .on_click(cx.listener(move |this, _, _, cx| this.pick_sources(folders, cx))),
                )
            }
            Phase::Connect => {
                let cancel = if self.far_half() {
                    DialogButton::new(folio_i18n::tr!("data-impex-notion-discard")).on_click(cx.listener(|this, _, _, cx| {
                        this.far_leave(false, cx);
                        this.close(cx)
                    }))
                } else {
                    DialogButton::new(folio_i18n::tr!("common-cancel")).on_click(cx.listener(|this, _, _, cx| this.close(cx)))
                };
                d.action(cancel).action(DialogButton::new(folio_i18n::tr!("common-continue")).kind(DialogButtonKind::Primary).on_click(cx.listener(|this, _, _, cx| this.far_ask(cx))))
            }
            Phase::Pick => d
                .action(DialogButton::new(folio_i18n::tr!("common-cancel")).on_click(cx.listener(|this, _, _, cx| this.close(cx))))
                .action(DialogButton::new(folio_i18n::tr!("data-impex-notion-bring")).kind(DialogButtonKind::Primary).on_click(cx.listener(|this, _, _, cx| this.far_bring(cx)))),
            Phase::Copying => {
                let d = d.action(DialogButton::new(folio_i18n::tr!("data-impex-notion-stop")).on_click(cx.listener(|this, _, _, cx| this.far_stop(cx))));
                if self.over_app { d.action(DialogButton::new(folio_i18n::tr!("data-impex-notion-behind")).kind(DialogButtonKind::Primary).on_click(cx.listener(|this, _, _, cx| this.close(cx)))) } else { d }
            }
            Phase::Running => d.action(DialogButton::new(folio_i18n::tr!("common-cancel")).kind(DialogButtonKind::Danger).on_click(cx.listener(|this, _, _, cx| {
                this.progress.cancel();
                if let Some(r) = &this.old_run {
                    r.cancel.store(true, Ordering::Relaxed);
                }
                cx.notify();
            }))),
            Phase::OldList => {
                let d = d
                    .action(DialogButton::new(folio_i18n::tr!("common-back")).on_click(cx.listener(|this, _, _, cx| {
                        this.phase = Phase::Choose;
                        cx.notify();
                    })))
                    .action(DialogButton::new(folio_i18n::tr!("data-impex-other-folder")).on_click(cx.listener(|this, _, _, cx| this.pick_old_folder(cx))));
                if self.old.is_empty() { d } else { d.action(DialogButton::new(folio_i18n::tr!("common-continue")).kind(DialogButtonKind::Primary).on_click(cx.listener(|this, _, window, cx| this.to_unlock(window, cx)))) }
            }
            Phase::OldUnlock => d
                .action(DialogButton::new(folio_i18n::tr!("common-back")).on_click(cx.listener(|this, _, _, cx| this.back_to_list(cx))))
                .action(
                    DialogButton::new(if self.old_run.is_some() { folio_i18n::tr!("data-impex-checking") } else { folio_i18n::tr!("data-impex-import-title-plain") })
                        .kind(DialogButtonKind::Primary)
                        .on_click(cx.listener(|this, _, _, cx| this.start_old_import(cx))),
                ),
            Phase::Done => self.far_revoke().into_iter().fold(d, |d, b| d.action(b)).action(DialogButton::new(if self.open_notebook.is_some() { folio_i18n::tr!("data-impex-open-notebook") } else { folio_i18n::tr!("common-close") }).kind(DialogButtonKind::Primary).on_click(cx.listener(|this, _, _, cx| this.close(cx)))),
        };
        if !self.is_running() || self.far.busy {
            d = d.on_backdrop_click(cx.listener(|this, _, _, cx| this.close(cx)));
        }
        let d = crate::ask::aside(d, self.over_app, &t);
        div().absolute().top_0().left_0().size_full().child(d).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dialog_lists_the_registered_formats() {
        let labels: Vec<&str> = exporters().iter().map(|(e, _)| e.label.as_str()).collect();
        assert_eq!(labels, ["Markdown", "HTML", "PDF", "Texto"]);
        assert_eq!(exporters()[0].1, ExportFormat::Markdown);
        assert_eq!(spoken_list(labels.into_iter()), "Markdown, HTML, PDF o Texto");
        assert_eq!(spoken_list(["A"].into_iter()), "A");
        assert_eq!(spoken_list(["A", "B"].into_iter()), "A o B");
        assert_eq!(registry().importers().count(), 6);
        assert!(registry().exporters().all(|e| exporter_icon(&e.id) != IconName::Puzzle));
    }
}
