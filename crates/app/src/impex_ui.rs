//! «Exportar…» and «Importar…»: one dialog with three phases (choose, running with progress and
//! «Cancelar», summary). The work is done by `folio-interop` off the UI thread: exports read
//! through their own connection (after the writer has flushed), imports run as one job on the
//! writer thread, in one transaction. The last summary stays available from the notebook menu.
//!
//! Debug builds take the destination from `FOLIO_EXPORT_DIR` and the sources from
//! `FOLIO_IMPORT_PATHS` (separated like `PATH`) instead of asking, for automated runs.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use folio_interop::{ExportFormat, ExportOptions, ExportScope, ImportOptions, Progress, Tally};
use folio_ui::forms::{CheckRow, RadioCard, Segmented};
use folio_ui::motion::Presence;
use folio_ui::overlays::{Dialog, DialogButton, DialogButtonKind};
use folio_ui::prelude::*;
use folio_ui::primitives::ProgressBar;
use folio_ui::surfaces::{Callout, CalloutTone};
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{AnyElement, Context, EventEmitter, FontWeight, PathPromptOptions, Render, SharedString, Task, Window, div, px};

use crate::writer::WriterHandle;

pub enum ImpexEvent {
    /// Pages were imported: reload the tree and open this page.
    Imported(Option<String>),
    /// A notebook was made from an import: open it (by id).
    NewNotebook(String),
    /// A Folio backup was picked: restore it (the backups flow takes over).
    Restore(PathBuf),
}

#[derive(Clone)]
pub enum Job {
    /// Export; `page` is the page the menu was opened on (id, title, has subpages).
    Export { page: Option<(String, String, bool)> },
    /// Import into the open notebook; `wrap`: under a new page (the notebook already has pages).
    Import { wrap: bool },
    /// Make a new notebook (in this data folder) from the import: the create screen's «Importar…».
    ImportNew { data: PathBuf },
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Choose,
    Running,
    Done,
}

pub struct ImpexView {
    job: Job,
    phase: Phase,
    presence: Presence,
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
    if b < 1_000_000 { format!("{} KB", b.div_ceil(1000)) } else { format!("{:.1} MB", b as f64 / 1e6) }
}

fn secs(d: Duration) -> String {
    format!("{:.1} s", d.as_secs_f64())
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
        Self {
            job,
            phase: Phase::Choose,
            presence,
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

    pub fn is_running(&self) -> bool {
        self.phase == Phase::Running
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if self.phase == Phase::Running {
            return;
        }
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
            Job::Export { page: Some(_) } => "Sin título".into(),
            _ => self.notebook.clone(),
        }
    }

    // -- export -------------------------------------------------------------------------------

    fn start_export(&mut self, cx: &mut Context<Self>) {
        let format = [ExportFormat::Markdown, ExportFormat::Html, ExportFormat::Pdf][self.format];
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
        let start = Some(home.join("Documents")).filter(|d| d.is_dir()).unwrap_or(home);
        let ask_file = (forced.is_none() && wants_file).then(|| cx.prompt_for_new_path(&start, Some(&file_name)));
        let ask_dir = (forced.is_none() && !wants_file).then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some("Exportar aquí".into()),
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
                    this.summary = Some(("No se pudo exportar".into(), vec![e], true));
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
                                "{} página{} · {} bloques · {} adjunto{} · {} en {}",
                                r.pages,
                                if r.pages == 1 { "" } else { "s" },
                                r.blocks,
                                r.attachments,
                                if r.attachments == 1 { "" } else { "s" },
                                size(r.bytes),
                                secs(r.elapsed)
                            ),
                            format!("Guardado en {}", r.output.display()),
                        ];
                        tally_lines("Lo que se exportó de forma aproximada:", &r.approximations, &mut lines);
                        tally_lines("Lo que no se pudo exportar:", &r.skipped, &mut lines);
                        ("Exportación terminada".into(), lines, false)
                    }
                    Err(e) if e.is_empty() => ("Exportación cancelada".into(), vec!["No se ha dejado ningún archivo a medias.".into()], true),
                    Err(e) => ("No se pudo exportar".into(), vec![e, "No se ha dejado ningún archivo a medias.".into()], true),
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
            cx.prompt_for_paths(PathPromptOptions {
                files: !folders,
                directories: folders,
                multiple: true,
                prompt: Some("Importar".into()),
            })
        });
        self.task = Some(cx.spawn(async move |this, cx| {
            let sources = match (forced, ask) {
                (Some(v), _) => Some(v),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten(),
                _ => None,
            };
            let Some(sources) = sources.filter(|s| !s.is_empty()) else { return };
            let backup = sources.iter().find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(folio_store::backup::BACKUP_EXT))).cloned();
            this.update(cx, |this, cx| match backup {
                Some(b) => {
                    this.presence.set(false, tokens(cx).motion_base, cx);
                    cx.emit(ImpexEvent::Restore(b));
                }
                None => this.start_import(sources, cx),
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
            .unwrap_or_else(|| "archivos".into());
        let progress = Arc::new(Progress::new());
        self.progress = progress.clone();
        self.phase = Phase::Running;
        cx.notify();
        let opts = ImportOptions { sources, wrapper_title: wrap.then(|| format!("Importado · {name}")), ..Default::default() };
        let p = progress.clone();
        let rx: Receiver<Result<(folio_interop::ImportReport, Option<String>), String>> = match (&self.job, self.writer.clone()) {
            (Job::ImportNew { data }, _) => {
                // A new notebook made from the import; removed again if the import fails or is cancelled.
                let (data, name) = (data.clone(), name.clone());
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let r = (|| -> anyhow::Result<(folio_interop::ImportReport, Option<String>)> {
                        crate::paths::guard_not_old_app_data(&data).map_err(anyhow::Error::msg)?;
                        let info = crate::notebooks::create(&data, name.trim())?;
                        let res = (|| {
                            let opts_s = folio_store::StoreOptions { synchronous: folio_store::Synchronous::Normal, actor: "folio-app".into(), cache_kib: 64 * 1024 };
                            let mut store = folio_store::Store::create(&info.db, opts_s)?;
                            let rep = folio_interop::import(&mut store, &opts, &p)?;
                            store.checkpoint()?;
                            Ok(rep)
                        })();
                        match res {
                            Ok(rep) => Ok((rep, Some(info.id))),
                            Err(e) => {
                                let _ = std::fs::remove_dir_all(&info.dir);
                                Err(e)
                            }
                        }
                    })();
                    let _ = tx.send(r.map_err(|e| format!("{e:#}")));
                });
                rx
            }
            (_, Some(writer)) => {
                // Reading and parsing happen here; only the insert runs on the writer thread, so
                // typing in the open page is not held up by a long import.
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let r = match folio_interop::import::prepare(&opts, &p) {
                        Ok(prep) => {
                            let limits = opts.limits.clone();
                            let p2 = p.clone();
                            writer
                                .run_job("import", move |store| folio_interop::import::commit(store, prep, &limits, &p2).map(|r| (r, None)))
                                .recv()
                                .unwrap_or_else(|_| Err("el proceso de escritura se ha detenido".into()))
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
                    Err(TryRecvError::Disconnected) => break Err("el proceso de escritura se ha detenido".into()),
                }
            };
            drop(poll);
            this.update(cx, |this, cx| {
                let cancelled = this.progress.is_cancelled();
                let nothing = if matches!(this.job, Job::ImportNew { .. }) { "No se ha creado ninguna libreta." } else { "No se ha creado ninguna página." };
                this.summary = Some(match res {
                    Ok((r, notebook)) => {
                        let mut lines = vec![format!(
                            "{} página{} · {} bloques · {} adjunto{}{} · {}",
                            r.pages,
                            if r.pages == 1 { "" } else { "s" },
                            r.blocks,
                            r.attachments,
                            if r.attachments == 1 { "" } else { "s" },
                            if r.databases > 0 { format!(" · {} base{} de datos", r.databases, if r.databases == 1 { "" } else { "s" }) } else { String::new() },
                            secs(r.elapsed)
                        )];
                        if r.notion {
                            lines.push("Reconocido como exportación de Notion (Markdown y CSV).".into());
                        }
                        tally_lines("Lo que se importó de forma aproximada:", &r.approximations, &mut lines);
                        tally_lines("Lo que no se importó:", &r.skipped, &mut lines);
                        if notebook.is_some() {
                            lines.push(format!("En la libreta nueva «{name}», sin cifrar: puedes cifrarla en Ajustes."));
                            this.open_notebook = notebook;
                        } else {
                            this.open_after = r.first_page.clone();
                        }
                        ("Importación terminada".into(), lines, false)
                    }
                    Err(_) if cancelled => ("Importación cancelada".into(), vec![nothing.into()], true),
                    Err(e) => ("No se pudo importar".into(), vec![e, nothing.into()], true),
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

    // -- rendering ----------------------------------------------------------------------------

    fn choose_export(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let has_page = matches!(self.job, Job::Export { page: Some(_) });
        let has_kids = matches!(self.job, Job::Export { page: Some((_, _, true)) });
        let label = |s: &'static str| div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_secondary).child(s);
        let mut scopes = div().flex().flex_col().gap(t.space_2);
        let opts: [(usize, IconName, &str, String, bool); 3] = [
            (0, IconName::FileText, "Esta página", format!("«{}», sin sus subpáginas.", self.page_title()), has_page),
            (1, IconName::Layers, "Esta página y sus subpáginas", "Una carpeta que reproduce el árbol de páginas.".into(), has_kids),
            (2, IconName::BookOpen, "Toda la libreta", format!("Todas las páginas de «{}».", self.notebook), true),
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
        out.push(div().flex().flex_col().gap(t.space_2).child(label("Qué exportar")).child(scopes).into_any_element());
        out.push(
            div()
                .flex()
                .flex_col()
                .gap(t.space_2)
                .child(label("Formato"))
                .child(
                    Segmented::new(
                        "exp-format",
                        vec![("Markdown".into(), Some(IconName::FileText)), ("HTML".into(), Some(IconName::Link)), ("PDF".into(), Some(IconName::File))],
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
                .child(div().text_size(t.text_sm).text_color(t.text_muted).child(match self.format {
                    0 => "El formato de referencia: se puede volver a importar en Folio sin perder bloques. Los adjuntos van a la carpeta «adjuntos».",
                    1 => "Una página web por página, con las imágenes dentro. Se abre en cualquier navegador.",
                    _ => "Un PDF por página, con texto seleccionable, enlaces e imágenes.",
                }))
                .into_any_element(),
        );
        out.push(
            CheckRow::new("exp-zip", self.zip, "Comprimir en un archivo ZIP")
                .detail("Un solo archivo, cómodo para guardar o enviar.")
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
            "Esta libreta está cifrada, pero lo exportado NO lo estará: cualquiera que tenga los archivos podrá leerlos."
        } else {
            "Lo exportado no está cifrado: cualquiera que tenga los archivos podrá leerlos."
        };
        out.push(Callout::new().tone(if self.encrypted { CalloutTone::Warning } else { CalloutTone::Info }).icon(IconName::ShieldCheck).text(warn).into_any_element());
        out
    }

    fn choose_import(&self, t: &folio_ui::Tokens, _cx: &mut Context<Self>) -> Vec<AnyElement> {
        let row = |icon: IconName, title: &str, detail: &str| {
            div()
                .flex()
                .items_start()
                .gap(t.space_3)
                .child(Icon::new(icon).size(t.icon_lg).color(t.accent_text))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_color(t.text_strong).font_weight(FontWeight::MEDIUM).child(title.to_string()))
                        .child(div().text_size(t.text_sm).text_color(t.text_muted).child(detail.to_string())),
                )
                .into_any_element()
        };
        let wrap = matches!(self.job, Job::Import { wrap: true });
        let new = matches!(self.job, Job::ImportNew { .. });
        vec![
            row(IconName::FileText, "Archivos Markdown", "Notas .md, .markdown o .txt, con sus imágenes y archivos enlazados."),
            row(IconName::Folder, "Una carpeta", "Una bóveda de Obsidian o una exportación de Folio: las carpetas se convierten en páginas y subpáginas."),
            row(IconName::Inbox, "Un ZIP de Notion", "La exportación «Markdown y CSV» de Notion; las bases de datos llegan como una tabla con sus páginas."),
            row(IconName::ShieldCheck, "Una copia de Folio", "Un archivo .foliobackup se restaura como libreta nueva, con su cifrado."),
            div()
                .text_size(t.text_sm)
                .text_color(t.text_muted)
                .child(if new {
                    "Se creará una libreta nueva con lo importado, sin cifrar (puedes cifrarla después en Ajustes). Nada se descarga de internet."
                } else if wrap {
                    "Todo llegará bajo una página nueva; no se cambia ni se sobrescribe nada de lo que ya tienes. Nada se descarga de internet."
                } else {
                    "Las páginas se añaden a esta libreta; no se sobrescribe nada. Nada se descarga de internet."
                })
                .into_any_element(),
        ]
    }

    fn running(&self, t: &folio_ui::Tokens) -> Vec<AnyElement> {
        let (done, total, stage) = self.progress.snapshot();
        let frac = if total > 0 { (done as f32 / total as f32).min(1.0) } else { 0.0 };
        vec![
            div()
                .flex()
                .justify_between()
                .text_size(t.text_sm)
                .child(div().text_color(t.text_secondary).child(if stage.is_empty() { "Preparando…".to_string() } else { format!("{stage}…") }))
                .child(div().text_color(t.text_muted).child(if total > 0 { format!("{done} de {total}") } else { String::new() }))
                .into_any_element(),
            ProgressBar::new(frac).animated("impex-progress").into_any_element(),
            div()
                .text_size(t.text_sm)
                .text_color(t.text_muted)
                .child(if self.progress.is_cancelled() { "Cancelando…" } else { "Puedes cancelar: no quedará nada a medias." })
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

impl Render for ImpexView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        let export = matches!(self.job, Job::Export { .. });
        let (title, sub, icon, danger) = match (self.phase, &self.summary) {
            (Phase::Done, Some((title, _, bad))) => (title.clone(), None, if *bad { IconName::CircleAlert } else { IconName::CircleCheck }, *bad),
            (Phase::Running, _) => (if export { "Exportando…" } else { "Importando…" }.to_string(), None, if export { IconName::Upload } else { IconName::Download }, false),
            _ if export => ("Exportar".to_string(), Some("Markdown, HTML o PDF, en tu equipo.".to_string()), IconName::Upload, false),
            _ => ("Importar".to_string(), Some("Trae tus notas a Folio.".to_string()), IconName::Download, false),
        };
        let body = match self.phase {
            Phase::Choose if export => self.choose_export(&t, cx),
            Phase::Choose => self.choose_import(&t, cx),
            Phase::Running => self.running(&t),
            Phase::Done => self.done(&t),
        };
        let mut d = Dialog::new(title)
            .icon(icon, danger)
            .width(px(520.))
            .leaving(!self.presence.is_open())
            .epoch(self.presence.epoch() * 4 + self.phase as usize)
            .children(body);
        if let Some(s) = sub {
            d = d.subtitle(s);
        }
        d = match self.phase {
            Phase::Choose if export => d
                .action(DialogButton::new("Cancelar").on_click(cx.listener(|this, _, _, cx| this.close(cx))))
                .action(DialogButton::new("Exportar…").kind(DialogButtonKind::Primary).on_click(cx.listener(|this, _, _, cx| this.start_export(cx)))),
            Phase::Choose => d
                .action(DialogButton::new("Cancelar").on_click(cx.listener(|this, _, _, cx| this.close(cx))))
                .action(DialogButton::new("Elegir carpeta…").on_click(cx.listener(|this, _, _, cx| this.pick_sources(true, cx))))
                .action(DialogButton::new("Elegir archivos…").kind(DialogButtonKind::Primary).on_click(cx.listener(|this, _, _, cx| this.pick_sources(false, cx)))),
            Phase::Running => d.action(DialogButton::new("Cancelar").kind(DialogButtonKind::Danger).on_click(cx.listener(|this, _, _, cx| {
                this.progress.cancel();
                cx.notify();
            }))),
            Phase::Done => d.action(DialogButton::new(if self.open_notebook.is_some() { "Abrir libreta" } else { "Cerrar" }).kind(DialogButtonKind::Primary).on_click(cx.listener(|this, _, _, cx| this.close(cx)))),
        };
        if self.phase != Phase::Running {
            d = d.on_backdrop_click(cx.listener(|this, _, _, cx| this.close(cx)));
        }
        div().absolute().top_0().left_0().size_full().child(d).into_any_element()
    }
}
