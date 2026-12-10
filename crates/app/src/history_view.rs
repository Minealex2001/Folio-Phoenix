//! Version history UI: the "Historial" tab of the side panel (`HistoryPanel`) and the
//! read-only preview of a version in the main area (`PreviewView`, with a diff mode).
//!
//! Reads go through short-lived read connections on the background executor; every change
//! (snapshot, pin, label, delete, restore) goes through the writer thread (`WriterHandle::run_job`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use folio_store::{SnapshotInfo, SnapshotReason, diff_blocks};
use folio_ui::motion::{Edge, Presence, fade_in, leave, replay_id, slide_in};
use folio_ui::prelude::*;
use folio_ui::{mix, tokens};
use gpui::{
    AnyElement, Context, Entity, EventEmitter, FontWeight, IntoElement, ListAlignment, ListOffset, ListState,
    ParentElement, Render, SharedString, Styled, Subscription, Task, Window, div, list, prelude::*, px,
};

use crate::editor::{EditorEvent, TextEditor};
use crate::history_model::{
    DiffCounts, RowMark, change_rows, clock_label, group_by_day, local_offset_ms, merged_rows, moment_label, older_counts,
    reason_label, size_hint, step_change,
};
use crate::model::{DocBlock, Kind, prepare_blocks};
use crate::opener::open_reader;
use crate::theme::Theme;
use crate::writer::WriterHandle;

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn off(t: i64) -> i64 {
    local_offset_ms(t)
}

/// How many of the newest snapshots get an exact diff summary in the list.
const SUMMARY_LIMIT: usize = 30;
/// The list is refreshed this often while it is visible (automatic snapshots appear by themselves).
pub const REFRESH_EVERY: Duration = Duration::from_secs(15);

// ===================================================================== panel

pub enum HistoryEvent {
    /// Show this snapshot in the main area.
    Open(i64),
    /// Something finished (shown as a toast).
    Notice(String),
    Failed(String),
    /// A snapshot was deleted (the preview of it must close).
    Deleted(i64),
}

enum Form {
    Save,
    Rename(i64),
}

struct Row {
    info: SnapshotInfo,
    counts: Option<DiffCounts>,
    older_blocks: Option<usize>,
    presence: Presence,
}

pub struct HistoryPanel {
    page_id: Option<String>,
    db: Option<PathBuf>,
    writer: Option<WriterHandle>,
    rows: Vec<Row>,
    loaded: bool,
    error: Option<String>,
    selected: Option<i64>,
    form: Option<Form>,
    editor: Option<Entity<TextEditor>>,
    confirm_delete: Option<i64>,
    busy: bool,
    active: bool,
    epoch: usize,
    generation: u64,
    summaries: HashMap<i64, DiffCounts>,
    pub last_refresh: Instant,
    task: Option<Task<()>>,
    diff_task: Option<Task<()>>,
    job_task: Option<Task<()>>,
    sub: Option<Subscription>,
}

impl EventEmitter<HistoryEvent> for HistoryPanel {}

impl HistoryPanel {
    pub fn new() -> Self {
        Self {
            page_id: None,
            db: None,
            writer: None,
            rows: Vec::new(),
            loaded: false,
            error: None,
            selected: None,
            form: None,
            editor: None,
            confirm_delete: None,
            busy: false,
            active: false,
            epoch: 0,
            generation: 0,
            summaries: HashMap::new(),
            last_refresh: Instant::now(),
            task: None,
            diff_task: None,
            job_task: None,
            sub: None,
        }
    }

    pub fn set_context(&mut self, db: Option<PathBuf>, writer: Option<WriterHandle>) {
        self.db = db;
        self.writer = writer;
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// The list is only read while the tab is visible.
    pub fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.active != active {
            self.active = active;
            if active {
                self.refresh(cx);
            }
        }
    }

    pub fn page_id(&self) -> Option<&str> {
        self.page_id.as_deref()
    }

    pub fn set_selected(&mut self, id: Option<i64>, cx: &mut Context<Self>) {
        if self.selected != id {
            self.selected = id;
            cx.notify();
        }
    }

    /// Show the history of `page` (None: no page).
    pub fn show_page(&mut self, page: Option<String>, cx: &mut Context<Self>) {
        if self.page_id == page {
            return;
        }
        self.page_id = page;
        self.rows.clear();
        self.summaries.clear();
        self.loaded = false;
        self.error = None;
        self.selected = None;
        self.form = None;
        self.confirm_delete = None;
        self.epoch += 1;
        self.refresh(cx);
        cx.notify();
    }

    /// Re-read the list of the current page.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.last_refresh = Instant::now();
        if !self.active {
            return;
        }
        let (Some(db), Some(page)) = (self.db.clone(), self.page_id.clone()) else { return };
        self.generation += 1;
        let generation = self.generation;
        let known: HashMap<i64, DiffCounts> = self.summaries.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let list = cx
                .background_spawn({
                    let page = page.clone();
                    async move { open_reader(&db).and_then(|s| s.list_snapshots(&page)).map_err(|e| format!("{e:#}")) }
                })
                .await;
            this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.loaded = true;
                match list {
                    Ok(list) => {
                        this.error = None;
                        let older = older_counts(&list);
                        let hold = tokens(cx).motion_base;
                        let _ = hold;
                        this.rows = list
                            .into_iter()
                            .zip(older)
                            .map(|(info, older_blocks)| Row {
                                counts: known.get(&info.id).copied(),
                                info,
                                older_blocks,
                                presence: Presence::new(true),
                            })
                            .collect();
                        this.compute_summaries(cx);
                    }
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Exact "+N −N ~N" summaries for the newest snapshots, computed off the UI thread.
    fn compute_summaries(&mut self, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        let pairs: Vec<(i64, i64)> = (0..self.rows.len().saturating_sub(1))
            .take(SUMMARY_LIMIT)
            .filter(|&i| self.rows[i].counts.is_none())
            .map(|i| (self.rows[i + 1].info.id, self.rows[i].info.id))
            .collect();
        if pairs.is_empty() {
            return;
        }
        let generation = self.generation;
        self.diff_task = Some(cx.spawn(async move |this, cx| {
            let out = cx
                .background_spawn(async move {
                    let Ok(store) = open_reader(&db) else { return Vec::new() };
                    pairs
                        .into_iter()
                        .filter_map(|(a, b)| {
                            let (sa, sb) = (store.load_snapshot(a).ok()??, store.load_snapshot(b).ok()??);
                            Some((b, crate::history_model::count_changes(&diff_blocks(&sa.blocks, &sb.blocks))))
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                for (id, c) in out {
                    this.summaries.insert(id, c);
                    if let Some(r) = this.rows.iter_mut().find(|r| r.info.id == id) {
                        r.counts = Some(c);
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    // -- actions -------------------------------------------------------------------------

    fn open_form(&mut self, form: Form, initial: String, window: &mut Window, cx: &mut Context<Self>) {
        let editor = cx.new(|cx| TextEditor::new(window, cx));
        editor.update(cx, |e, cx| {
            let n = initial.len();
            e.load(initial, n..n, window, cx);
            e.focus(window, cx);
        });
        self.sub = Some(cx.subscribe_in(&editor, window, |this, _, ev: &EditorEvent, _, cx| match ev {
            EditorEvent::Enter => this.submit_form(cx),
            EditorEvent::Escape => this.close_form(cx),
            _ => {}
        }));
        self.editor = Some(editor);
        self.form = Some(form);
        self.confirm_delete = None;
        cx.notify();
    }

    fn close_form(&mut self, cx: &mut Context<Self>) {
        self.form = None;
        self.editor = None;
        self.sub = None;
        cx.notify();
    }

    fn submit_form(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.clone() else { return };
        let text = editor.read(cx).text().trim().replace('\n', " ");
        let label = (!text.is_empty()).then_some(text);
        match self.form.take() {
            Some(Form::Save) => self.save_now(label, cx),
            Some(Form::Rename(id)) => self.set_label(id, label, cx),
            None => {}
        }
        self.editor = None;
        self.sub = None;
        cx.notify();
    }

    /// "Guardar versión ahora".
    pub fn save_now(&mut self, label: Option<String>, cx: &mut Context<Self>) {
        let (Some(w), Some(page)) = (self.writer.clone(), self.page_id.clone()) else { return };
        self.busy = true;
        let rx = w.run_job("snapshot", move |s| s.create_snapshot(&page, SnapshotReason::Manual, label.as_deref()));
        self.job_task = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(30)) }).await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match r {
                    Ok(Ok(_)) => {
                        cx.emit(HistoryEvent::Notice("Versión guardada".into()));
                        this.refresh(cx);
                    }
                    Ok(Err(e)) => cx.emit(HistoryEvent::Failed(format!("No se pudo guardar la versión: {e}"))),
                    Err(_) => cx.emit(HistoryEvent::Failed("No se pudo guardar la versión: tiempo agotado".into())),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn simple_job(
        &mut self,
        name: &'static str,
        what: &'static str,
        f: impl FnOnce(&mut folio_store::Store) -> anyhow::Result<bool> + Send + 'static,
        cx: &mut Context<Self>,
        after: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        let Some(w) = self.writer.clone() else { return };
        let rx = w.run_job(name, f);
        self.job_task = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(30)) }).await;
            this.update(cx, |this, cx| {
                match r {
                    Ok(Ok(_)) => after(this, cx),
                    Ok(Err(e)) => cx.emit(HistoryEvent::Failed(format!("{what}: {e}"))),
                    Err(_) => cx.emit(HistoryEvent::Failed(format!("{what}: tiempo agotado"))),
                }
                this.refresh(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    fn set_pinned(&mut self, id: i64, pinned: bool, cx: &mut Context<Self>) {
        self.simple_job("pin", "No se pudo cambiar el fijado", move |s| s.set_snapshot_pinned(id, pinned), cx, |_, _| {});
    }

    fn set_label(&mut self, id: i64, label: Option<String>, cx: &mut Context<Self>) {
        self.simple_job("label", "No se pudo cambiar la etiqueta", move |s| s.set_snapshot_label(id, label.as_deref()), cx, |_, _| {});
    }

    fn delete(&mut self, id: i64, cx: &mut Context<Self>) {
        self.confirm_delete = None;
        let hold = tokens(cx).motion_base;
        if let Some(r) = self.rows.iter_mut().find(|r| r.info.id == id) {
            r.presence.set(false, hold, cx);
        }
        self.summaries.clear();
        self.simple_job(
            "delete-snapshot",
            "No se pudo eliminar la versión",
            move |s| s.delete_snapshot(id),
            cx,
            move |_, cx| cx.emit(HistoryEvent::Deleted(id)),
        );
    }

    // -- render ----------------------------------------------------------------------------

    fn render_row(&self, r: &Row, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let id = r.info.id;
        let selected = self.selected == Some(id);
        let confirming = self.confirm_delete == Some(id);
        let eid = SharedString::from(format!("snap-{id}"));
        let mut line1 = div()
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .child(
                div()
                    .text_size(t.text_sm)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_strong)
                    .child(clock_label(r.info.created_at_ms, &off)),
            )
            .child(div().text_size(t.text_xs).text_color(t.text_faint).child(reason_label(r.info.reason)));
        if r.info.pinned {
            line1 = line1.child(Icon::new(IconName::Pin).size(t.icon_xs).color(t.accent));
        }
        let actions = div()
            .ml_auto()
            .flex()
            .items_center()
            .child(
                IconButton::new(SharedString::from(format!("snap-pin-{id}")), IconName::Pin)
                    .sm()
                    .selected(r.info.pinned)
                    .tooltip(if r.info.pinned { "Quitar el fijado" } else { "Fijar (no se borra nunca)" })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        let p = this.rows.iter().find(|r| r.info.id == id).map(|r| r.info.pinned).unwrap_or(false);
                        this.set_pinned(id, !p, cx);
                    })),
            )
            .child(
                IconButton::new(SharedString::from(format!("snap-ren-{id}")), IconName::Pencil)
                    .sm()
                    .tooltip("Poner etiqueta")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        let cur = this.rows.iter().find(|r| r.info.id == id).and_then(|r| r.info.label.clone()).unwrap_or_default();
                        this.open_form(Form::Rename(id), cur, window, cx);
                    })),
            )
            .child(
                IconButton::new(SharedString::from(format!("snap-del-{id}")), IconName::Trash2)
                    .sm()
                    .tooltip("Eliminar esta versión")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.confirm_delete = Some(id);
                        cx.notify();
                    })),
            );
        line1 = line1.child(actions);
        let mut hint: Vec<String> = Vec::new();
        if let Some(c) = r.counts.filter(|c| c.total() > 0) {
            hint.push(format!("{} {}", c.short(), if c.total() == 1 { "bloque" } else { "bloques" }));
        } else if let Some(h) = size_hint(r.info.n_blocks, r.older_blocks) {
            hint.push(h);
        }
        hint.push(format!("{} en total", r.info.n_blocks));
        let mut body = div()
            .id(eid.clone())
            .w_full()
            .flex()
            .flex_col()
            .gap(t.space_0_5)
            .px(t.space_2_5)
            .py(t.space_2)
            .rounded(t.radius_md)
            .cursor_pointer()
            .bg(if selected { t.accent_soft } else { t.bg_chrome })
            .hover(|s| s.bg(t.surface_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = Some(id);
                cx.emit(HistoryEvent::Open(id));
                cx.notify();
            }))
            .child(line1);
        if let Some(label) = r.info.label.clone().filter(|l| !l.trim().is_empty()) {
            body = body.child(
                div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.accent_text).child(label),
            );
        }
        body = body.child(div().text_size(t.text_xs).text_color(t.text_faint).child(hint.join(" · ")));
        if confirming {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .pt(t.space_1)
                    .child(div().flex_1().text_size(t.text_xs).text_color(t.danger_text).child("¿Eliminar esta versión?"))
                    .child(Button::new(SharedString::from(format!("snap-del-no-{id}")), "Cancelar").ghost().sm().on_click(
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.confirm_delete = None;
                            cx.notify();
                        }),
                    ))
                    .child(Button::new(SharedString::from(format!("snap-del-yes-{id}")), "Eliminar").danger().sm().on_click(
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.delete(id, cx);
                        }),
                    )),
            );
        }
        if r.presence.is_open() {
            body.into_any_element()
        } else {
            leave(body, replay_id(eid, r.presence.epoch()), t, Edge::Right, px(16.)).into_any_element()
        }
    }
}

impl Render for HistoryPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let mut col = div().w_full().flex().flex_col().gap(t.space_3);
        let can_save = self.page_id.is_some() && self.writer.is_some() && !self.busy;
        col = col.child(
            Button::new("hist-save", "Guardar versión ahora")
                .primary()
                .sm()
                .icon(IconName::History)
                .disabled(!can_save)
                .on_click(cx.listener(|this, _, window, cx| this.open_form(Form::Save, String::new(), window, cx))),
        );
        if let (Some(editor), Some(form)) = (self.editor.clone(), self.form.as_ref()) {
            let (hint, ok) = match form {
                Form::Save => ("Etiqueta opcional, p. ej. «Antes de la revisión»", "Guardar"),
                Form::Rename(_) => ("Etiqueta de la versión (vacía: sin etiqueta)", "Aceptar"),
            };
            let form_el = div()
                .flex()
                .flex_col()
                .gap(t.space_2)
                .child(div().text_size(t.text_xs).text_color(t.text_faint).child(hint))
                .child(InputShell::new("hist-label").icon(IconName::Tag).focused(true).content(editor))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(t.space_2)
                        .child(Button::new("hist-form-cancel", "Cancelar").ghost().sm().on_click(cx.listener(|this, _, _, cx| this.close_form(cx))))
                        .child(Button::new("hist-form-ok", ok).primary().sm().on_click(cx.listener(|this, _, _, cx| this.submit_form(cx)))),
                );
            col = col.child(slide_in(form_el, replay_id("hist-form", self.epoch), &t, Edge::Top, px(6.), t.motion_base));
        }
        let mut list_el = div().w_full().flex().flex_col().gap(t.space_1);
        if self.page_id.is_none() {
            list_el = list_el.child(div().text_size(t.text_sm).text_color(t.text_faint).child("Abre una página para ver sus versiones."));
        } else if let Some(e) = &self.error {
            list_el = list_el.child(div().text_size(t.text_sm).text_color(t.danger_text).child(format!("No se pudo leer el historial: {e}")));
        } else if !self.loaded {
            list_el = list_el.child(div().text_size(t.text_sm).text_color(t.text_faint).child("Cargando versiones…"));
        } else if self.rows.is_empty() {
            list_el = list_el.child(
                div()
                    .text_size(t.text_sm)
                    .line_height(gpui::relative(t.line_relaxed))
                    .text_color(t.text_faint)
                    .child("Esta página aún no tiene versiones. Se guardan solas mientras escribes, o puedes guardar una ahora."),
            );
        } else {
            let ts: Vec<i64> = self.rows.iter().map(|r| r.info.created_at_ms).collect();
            for g in group_by_day(&ts, now_ms(), &off) {
                list_el = list_el.child(
                    div()
                        .pt(t.space_2)
                        .pb(t.space_0_5)
                        .px(t.space_1)
                        .text_size(t.text_caption)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_muted)
                        .child(SharedString::from(g.heading.to_uppercase())),
                );
                for i in g.indices {
                    list_el = list_el.child(self.render_row(&self.rows[i], &t, cx));
                }
            }
            list_el = list_el.child(
                div()
                    .pt(t.space_3)
                    .px(t.space_1)
                    .text_size(t.text_xs)
                    .line_height(gpui::relative(t.line_normal))
                    .text_color(t.text_faint)
                    .child("Las versiones antiguas se aligeran solas: se conserva la última de cada día pasado el primero y se descartan las de más de 6 meses. Las fijadas se quedan siempre."),
            );
        }
        col.child(fade_in(list_el, replay_id("hist-list", self.epoch), &t))
    }
}

// ================================================================== preview

pub enum PreviewEvent {
    Restore(i64),
    Close,
}

/// What the background computation hands to the preview.
pub struct PreviewData {
    info: SnapshotInfo,
    version_title: String,
    title_changed: Option<String>,
    version_docs: Vec<DocBlock>,
    diff_docs: Vec<DocBlock>,
    marks: Vec<RowMark>,
    changes: Vec<usize>,
    counts: DiffCounts,
}

/// Load a version and the current page (after everything queued is written) and build both views.
pub fn compute_preview(db: &PathBuf, writer: Option<&WriterHandle>, id: i64) -> Result<PreviewData, String> {
    let work = || -> anyhow::Result<PreviewData> {
        if let Some(w) = writer {
            w.flush(Duration::from_secs(10));
        }
        let store = open_reader(db)?;
        let snap = store.load_snapshot(id)?.ok_or_else(|| anyhow::anyhow!("la versión ya no existe"))?;
        let current = store.load_blocks(&snap.info.page_id)?;
        let current_title = store.page_title(&snap.info.page_id)?;
        let (merged, marks) = merged_rows(&snap.blocks, &current);
        let mut counts = DiffCounts::default();
        for m in &marks {
            match m {
                RowMark::Added => counts.added += 1,
                RowMark::Removed => counts.removed += 1,
                RowMark::Changed { .. } => counts.changed += 1,
                RowMark::Moved => counts.moved += 1,
                RowMark::Same => {}
            }
        }
        let title_changed = current_title.filter(|c| *c != snap.meta.title);
        Ok(PreviewData {
            version_title: snap.meta.title.clone(),
            title_changed,
            changes: change_rows(&marks),
            version_docs: prepare_blocks(snap.blocks),
            diff_docs: prepare_blocks(merged),
            marks,
            counts,
            info: snap.info,
        })
    };
    work().map_err(|e| format!("{e:#}"))
}

pub struct PreviewView {
    snapshot: i64,
    db: PathBuf,
    writer: Option<WriterHandle>,
    data: Option<Rc<PreviewData>>,
    error: Option<String>,
    diff_mode: bool,
    current: Option<usize>,
    version_list: ListState,
    diff_list: ListState,
    busy: bool,
    task: Option<Task<()>>,
}

impl EventEmitter<PreviewEvent> for PreviewView {}

impl PreviewView {
    pub fn new(db: PathBuf, writer: Option<WriterHandle>, snapshot: i64, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            snapshot,
            db,
            writer,
            data: None,
            error: None,
            diff_mode: false,
            current: None,
            version_list: ListState::new(0, ListAlignment::Top, px(600.)),
            diff_list: ListState::new(0, ListAlignment::Top, px(600.)),
            busy: false,
            task: None,
        };
        this.load(cx);
        this
    }

    pub fn snapshot_id(&self) -> i64 {
        self.snapshot
    }

    pub fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy = busy;
        cx.notify();
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let (db, writer, id) = (self.db.clone(), self.writer.clone(), self.snapshot);
        let t0 = Instant::now();
        self.task = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { compute_preview(&db, writer.as_ref(), id) }).await;
            this.update(cx, |this, cx| {
                match r {
                    Ok(d) => {
                        crate::trace!(
                            "preview: version {} ({} blocks, {} rows in diff, {}) ready in {:.0} ms",
                            d.info.id,
                            d.version_docs.len(),
                            d.diff_docs.len(),
                            d.counts.summary(),
                            t0.elapsed().as_secs_f64() * 1e3
                        );
                        this.version_list = ListState::new(d.version_docs.len(), ListAlignment::Top, px(600.));
                        this.diff_list = ListState::new(d.diff_docs.len(), ListAlignment::Top, px(600.));
                        this.data = Some(Rc::new(d));
                    }
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    pub fn set_diff_mode(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.diff_mode != on {
            self.diff_mode = on;
            self.current = None;
            cx.notify();
        }
    }

    pub fn diff_mode(&self) -> bool {
        self.diff_mode
    }

    pub fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(d) = self.data.clone() else { return };
        if !self.diff_mode {
            self.diff_mode = true;
        }
        let pos = self.current.and_then(|row| d.changes.iter().position(|&c| c == row));
        if let Some(i) = step_change(&d.changes, pos, forward) {
            let row = d.changes[i];
            self.current = Some(row);
            self.diff_list.scroll_to(ListOffset { item_ix: row.saturating_sub(1), offset_in_item: px(0.) });
        }
        cx.notify();
    }

    fn banner(&self, d: &PreviewData, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let when = moment_label(d.info.created_at_ms, now_ms(), &off);
        let mut text = format!("Estás viendo la versión del {when}");
        if let Some(l) = d.info.label.as_deref().filter(|l| !l.trim().is_empty()) {
            text.push_str(&format!(" · «{l}»"));
        }
        let snap = d.info.id;
        let el = div()
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(t.space_3)
            .px(t.space_4)
            .py(t.space_2_5)
            .bg(t.accent_soft)
            .border_b_1()
            .border_color(t.accent_border)
            .child(Icon::new(IconName::History).size(t.icon_md).color(t.accent))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(t.text_md)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text_strong)
                    .truncate()
                    .child(text),
            )
            .child(
                Button::new("prev-back", "Volver a la actual")
                    .outline()
                    .sm()
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Close))),
            )
            .child(
                Button::new("prev-restore", "Restaurar esta versión")
                    .primary()
                    .sm()
                    .icon(IconName::Undo2)
                    .disabled(self.busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.busy = true;
                        cx.emit(PreviewEvent::Restore(snap));
                        cx.notify();
                    })),
            );
        slide_in(el, replay_id("preview-banner", 0), t, Edge::Top, px(12.), t.motion_slow).into_any_element()
    }

    fn bar(&self, d: &PreviewData, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut bar = div()
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(t.space_2)
            .px(t.space_4)
            .py(t.space_2)
            .border_b_1()
            .border_color(t.border_subtle)
            .child(
                Chip::new("Versión")
                    .selected(!self.diff_mode)
                    .into_element_clickable("prev-mode-version", cx.listener(|this, _, _, cx| this.set_diff_mode(false, cx))),
            )
            .child(
                Chip::new("Cambios respecto a la actual")
                    .icon(IconName::Layers)
                    .selected(self.diff_mode)
                    .into_element_clickable("prev-mode-diff", cx.listener(|this, _, _, cx| this.set_diff_mode(true, cx))),
            );
        if self.diff_mode {
            let pos = self.current.and_then(|r| d.changes.iter().position(|&c| c == r));
            let label = match (pos, d.changes.len()) {
                (_, 0) => d.counts.summary(),
                (Some(p), n) => format!("Cambio {} de {n} · {}", p + 1, d.counts.summary()),
                (None, n) => format!("{n} cambios · {}", d.counts.summary()),
            };
            bar = bar
                .child(div().flex_1().min_w_0().truncate().text_size(t.text_sm).text_color(t.text_secondary).child(label))
                .child(
                    IconButton::new("prev-change-up", IconName::ChevronUp)
                        .sm()
                        .tooltip("Cambio anterior")
                        .disabled(d.changes.is_empty())
                        .on_click(cx.listener(|this, _, _, cx| this.step(false, cx))),
                )
                .child(
                    IconButton::new("prev-change-down", IconName::ChevronDown)
                        .sm()
                        .tooltip("Cambio siguiente")
                        .disabled(d.changes.is_empty())
                        .on_click(cx.listener(|this, _, _, cx| this.step(true, cx))),
                );
        } else {
            bar = bar.child(
                div().flex_1().text_size(t.text_sm).text_color(t.text_faint).child("Solo lectura. Nada de esto cambia tu página hasta que restaures."),
            );
        }
        bar.into_any_element()
    }
}

/// `Chip` is display-only; this wraps it in a clickable frame.
trait ChipClick {
    fn into_element_clickable(self, id: &'static str, f: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static) -> AnyElement;
}

impl ChipClick for Chip {
    fn into_element_clickable(self, id: &'static str, f: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static) -> AnyElement {
        div().id(id).cursor_pointer().on_click(f).child(self).into_any_element()
    }
}

/// Short tag shown on changed rows.
fn mark_tag(m: &RowMark) -> Option<&'static str> {
    match m {
        RowMark::Same => None,
        RowMark::Added => Some("Añadido"),
        RowMark::Removed => Some("Eliminado"),
        RowMark::Changed { .. } => Some("Modificado"),
        RowMark::Moved => Some("Movido"),
    }
}

fn read_only_block(block: &DocBlock, theme: &Theme, struck: bool) -> AnyElement {
    let text = || crate::blocks::rich_text(block, theme, struck).0;
    let line_h = theme.body_line_height();
    let body: AnyElement = match &block.kind {
        Kind::H1 | Kind::H2 | Kind::H3 => {
            let (size, top) = match block.kind {
                Kind::H1 => (theme.h1_size, theme.heading_top[0]),
                Kind::H2 => (theme.h2_size, theme.heading_top[1]),
                _ => (theme.h3_size, theme.heading_top[2]),
            };
            div()
                .pt(top)
                .font_family(theme.heading.clone())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_strong)
                .text_size(size)
                .line_height(size * theme.heading_line_height)
                .child(text())
                .into_any_element()
        }
        Kind::Bullet => marker(theme, match block.depth % 3 {
            0 => "•".to_string(),
            1 => "◦".to_string(),
            _ => "▪".to_string(),
        }, text()),
        Kind::Numbered(n) => marker(theme, format!("{n}."), text()),
        Kind::Todo => div()
            .flex()
            .gap(theme.todo_gap)
            .child(
                div().mt((line_h - theme.checkbox_size) / 2.).flex_shrink_0().child(
                    Icon::new(if block.checked { IconName::SquareCheck } else { IconName::Square })
                        .size(theme.checkbox_size)
                        .color(if block.checked { theme.accent } else { theme.text_muted }),
                ),
            )
            .child(div().flex_1().min_w_0().child(text()))
            .into_any_element(),
        Kind::Quote => div()
            .flex()
            .border_l_2()
            .border_color(theme.accent)
            .pl(px(16.))
            .text_color(theme.text_muted)
            .child(text())
            .into_any_element(),
        Kind::Callout { icon } => div()
            .flex()
            .gap(px(12.))
            .px(px(16.))
            .py(px(12.))
            .rounded(theme.radius)
            .bg(theme.callout_bg)
            .border_1()
            .border_color(theme.callout_border)
            .child(match icon.clone() {
                Some(e) => div().child(SharedString::from(e.to_string())).into_any_element(),
                None => Icon::new(IconName::Info).size(theme.icon_size).color(theme.accent).into_any_element(),
            })
            .child(div().flex_1().min_w_0().child(text()))
            .into_any_element(),
        Kind::Divider => div().py(px(12.)).child(div().h(px(1.)).w_full().bg(theme.divider)).into_any_element(),
        Kind::Code { language } => div()
            .rounded(theme.radius)
            .bg(theme.code_bg)
            .border_1()
            .border_color(theme.border)
            .px(px(14.))
            .py(px(10.))
            .font_family(theme.mono.clone())
            .text_size(theme.code_size)
            .text_color(if struck { theme.text_faint } else { theme.text })
            .child(SharedString::from(format!(
                "{}{}",
                language.as_ref().map(|l| format!("{l}\n")).unwrap_or_default(),
                block.display()
            )))
            .into_any_element(),
        Kind::Toggle => div()
            .flex()
            .gap(px(8.))
            .child(Icon::new(IconName::ChevronRight).size(theme.icon_size).color(theme.text_muted))
            .child(div().flex_1().min_w_0().child(text()))
            .into_any_element(),
        Kind::Other(name) => div()
            .px(px(12.))
            .py(px(8.))
            .rounded(theme.radius)
            .bg(theme.surface)
            .border_1()
            .border_dashed()
            .border_color(theme.border)
            .text_size(theme.small_size)
            .text_color(theme.text_muted)
            .child(SharedString::from(format!("Bloque «{name}»")))
            .into_any_element(),
        Kind::Paragraph => text(),
    };
    div().w_full().py(theme.block_gap).pl(theme.indent_per_depth * block.depth as f32).child(body).into_any_element()
}

fn marker(theme: &Theme, glyph: String, text: AnyElement) -> AnyElement {
    div()
        .flex()
        .gap(px(6.))
        .child(div().w(px(22.)).flex_shrink_0().flex().justify_end().pr(px(4.)).text_color(theme.text_muted).child(glyph))
        .child(div().flex_1().min_w_0().child(text))
        .into_any_element()
}

fn preview_row(d: &PreviewData, diff: bool, ix: usize, selected: bool, t: &Tokens, theme: &Theme) -> AnyElement {
    let (docs, mark) = if diff { (&d.diff_docs, &d.marks[ix]) } else { (&d.version_docs, &RowMark::Same) };
    let block = &docs[ix];
    let (bar, fill) = match mark {
        RowMark::Same => (None, None),
        RowMark::Added => (Some(t.success), Some(mix(t.success, t.bg_content, 0.10))),
        RowMark::Removed => (Some(t.danger), Some(mix(t.danger, t.bg_content, 0.10))),
        RowMark::Changed { .. } => (Some(t.warning), Some(mix(t.warning, t.bg_content, 0.10))),
        RowMark::Moved => (Some(t.info), Some(mix(t.info, t.bg_content, 0.10))),
    };
    let mut content = div().flex_1().min_w_0().child(read_only_block(block, theme, matches!(mark, RowMark::Removed)));
    if let RowMark::Changed { before, fields } = mark {
        let line = if fields.contains(&"text") {
            let b: String = before.chars().take(240).collect();
            format!("Antes: {}", if b.trim().is_empty() { "(vacío)".to_string() } else { b })
        } else {
            format!("Cambió: {}", fields.join(", "))
        };
        content = content.child(div().pb(t.space_1).text_size(t.text_xs).text_color(t.text_faint).child(line));
    }
    let mut row = div().w_full().flex().rounded(t.radius_xs).overflow_hidden();
    if let Some(f) = fill {
        row = row.bg(f);
    }
    if selected {
        row = row.border_1().border_color(t.accent);
    }
    let strip = div().w(px(3.)).flex_none().mr(t.space_2).bg(bar.unwrap_or(gpui::transparent_black()));
    let tag = mark_tag(mark).map(|s| {
        div().flex_none().pl(t.space_2).pr(t.space_1).pt(t.space_1).text_size(t.text_2xs).text_color(bar.unwrap_or(t.text_faint)).child(s)
    });
    row.child(strip).child(content).children(tag).into_any_element()
}

impl Render for PreviewView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let mut root = div().flex_1().min_h_0().w_full().flex().flex_col().bg(t.bg_content);
        let Some(d) = self.data.clone() else {
            let msg = self.error.clone().map(|e| format!("No se pudo abrir la versión: {e}")).unwrap_or_else(|| "Cargando la versión…".into());
            return root
                .child(
                    div()
                        .w_full()
                        .flex_none()
                        .px(t.space_4)
                        .py(t.space_2_5)
                        .bg(t.accent_soft)
                        .child(Button::new("prev-back-err", "Volver a la actual").outline().sm().on_click(cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Close)))),
                )
                .child(div().p(t.space_6).text_size(t.text_md).text_color(if self.error.is_some() { t.danger_text } else { t.text_faint }).child(msg));
        };
        root = root.child(self.banner(&d, &t, cx)).child(self.bar(&d, &t, cx));
        let diff = self.diff_mode;
        let state = if diff { self.diff_list.clone() } else { self.version_list.clone() };
        let selected = if diff { self.current } else { None };
        let dd = d.clone();
        let tt = t.clone();
        let rows = list(state, move |ix, _w, cx| {
            let theme = cx.global::<Theme>();
            preview_row(&dd, diff, ix, selected == Some(ix), &tt, theme)
        })
        .flex_1()
        .size_full();
        let title = {
            let mut h = div().w_full().pt(t.space_5).pb(t.space_3).flex().flex_col().gap(t.space_1).child(
                div()
                    .font_family(t.title_family())
                    .text_size(t.text_h2 * 1.4)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_strong)
                    .child(if d.version_title.trim().is_empty() { "Sin título".to_string() } else { d.version_title.clone() }),
            );
            if let (true, Some(now)) = (diff, d.title_changed.clone()) {
                h = h.child(div().text_size(t.text_xs).text_color(t.warning).child(format!("Ahora el título es «{now}»")));
            }
            h
        };
        let column = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .max_w(t.content_max_width)
            .mx_auto()
            .px(t.space_6)
            .flex()
            .flex_col()
            .child(title)
            .child(div().flex_1().min_h_0().child(rows));
        let body = div().flex_1().min_h_0().w_full().flex().child(column);
        let mode_id = replay_id(if diff { "prev-body-diff" } else { "prev-body-ver" }, 0);
        root.child(fade_in(body, mode_id, &t))
    }
}
