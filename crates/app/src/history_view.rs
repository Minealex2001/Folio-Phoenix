//! Version history UI: the "Historial" tab of the side panel (`HistoryPanel`) and the
//! read-only preview of a version in the main area (`PreviewView`, with a diff mode).
//!
//! Reads go through short-lived read connections on the background executor; every change
//! (snapshot, pin, label, delete, restore) goes through the writer thread (`WriterHandle::run_job`).

use folio_i18n::tr;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use web_time::{Duration, Instant};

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
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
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
    /// The version being brought from the cloud.
    fetching: Option<i64>,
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
            fetching: None,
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

    pub fn set_fetching(&mut self, id: Option<i64>, cx: &mut Context<Self>) {
        self.fetching = id;
        cx.notify();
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
                    Err(e) => {
                        crate::diag::error("history: could not read the page history", &[("error", crate::diag::text(&e))]);
                        this.error = Some(e)
                    }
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

    /// folio_i18n::tr_static!("views-history-save-now").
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
                        cx.emit(HistoryEvent::Notice(folio_i18n::tr!("views-history-saved").into()));
                        this.refresh(cx);
                    }
                    Ok(Err(e)) => {
                        crate::diag::warn("history: could not save the version", &[("error", crate::diag::text(&e))]);
                        cx.emit(HistoryEvent::Failed(tr!("views-history-err-save", error = e.to_string())))
                    }
                    Err(_) => {
                        crate::diag::error("history: the writer did not respond while saving a version (30 s)", &[]);
                        cx.emit(HistoryEvent::Failed(folio_i18n::tr!("views-history-err-save-timeout").into()))
                    }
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
                    Ok(Err(e)) => {
                        crate::diag::warn("history: an action failed", &[("action", name.into()), ("error", crate::diag::text(&e))]);
                        cx.emit(HistoryEvent::Failed(tr!("views-history-err-job", what = what, error = e.to_string())))
                    }
                    Err(_) => {
                        crate::diag::error("history: the writer did not respond (30 s)", &[("action", name.into())]);
                        cx.emit(HistoryEvent::Failed(tr!("views-history-err-job-timeout", what = what)))
                    }
                }
                this.refresh(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    fn set_pinned(&mut self, id: i64, pinned: bool, cx: &mut Context<Self>) {
        self.simple_job("pin", folio_i18n::tr_static!("views-history-err-pin"), move |s| s.set_snapshot_pinned(id, pinned), cx, |_, _| {});
    }

    fn set_label(&mut self, id: i64, label: Option<String>, cx: &mut Context<Self>) {
        self.simple_job("label", folio_i18n::tr_static!("views-history-err-label"), move |s| s.set_snapshot_label(id, label.as_deref()), cx, |_, _| {});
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
            folio_i18n::tr_static!("views-history-err-delete"),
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
        // In another computer: it is the cloud's, and only looked at here until it is brought.
        let (elsewhere, only_there) = (r.info.origin.clone(), id < 0);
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
                    .tooltip(if r.info.pinned { folio_i18n::tr_static!("views-history-unpin") } else { folio_i18n::tr_static!("views-history-pin") })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        let p = this.rows.iter().find(|r| r.info.id == id).map(|r| r.info.pinned).unwrap_or(false);
                        this.set_pinned(id, !p, cx);
                    })),
            )
            .child(
                IconButton::new(SharedString::from(format!("snap-ren-{id}")), IconName::Pencil)
                    .sm()
                    .tooltip(folio_i18n::tr_static!("views-history-set-label"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        let cur = this.rows.iter().find(|r| r.info.id == id).and_then(|r| r.info.label.clone()).unwrap_or_default();
                        this.open_form(Form::Rename(id), cur, window, cx);
                    })),
            )
            .children(r.info.origin.is_none().then(|| {
                IconButton::new(SharedString::from(format!("snap-del-{id}")), IconName::Trash2)
                    .sm()
                    .tooltip(folio_i18n::tr_static!("views-history-delete-version"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.confirm_delete = Some(id);
                        cx.notify();
                    }))
            }));
        line1 = if self.fetching == Some(id) {
            line1.child(div().ml_auto().child(Icon::new(IconName::LoaderCircle).size(t.icon_sm).color(t.text_muted).spin(true)))
        } else if only_there {
            line1
        } else {
            line1.child(actions)
        };
        let mut hint: Vec<String> = Vec::new();
        if let Some(c) = r.counts.filter(|c| c.total() > 0) {
            hint.push(tr!("views-history-blocks-noun", changes = c.short(), count = c.total()));
        } else if let Some(h) = size_hint(r.info.n_blocks, r.older_blocks) {
            hint.push(h);
        }
        hint.push(tr!("views-history-total", count = r.info.n_blocks));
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
        if let Some(label) = r.info.label.as_deref().filter(|l| !l.trim().is_empty()).map(display_label) {
            body = body.child(
                div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.accent_text).child(label),
            );
        }
        let mut foot = div().flex().items_center().gap(t.space_1).text_size(t.text_xs).text_color(t.text_faint);
        if let Some(device) = elsewhere {
            foot = foot
                .child(Icon::new(IconName::Cloud).size(t.icon_xs).color(t.text_faint))
                .child(div().flex_shrink(1.).min_w_0().truncate().child(if device.is_empty() { folio_i18n::tr!("views-history-elsewhere") } else { device }))
                .child("·");
        }
        body = body.child(foot.child(div().flex_none().child(hint.join(" · "))));
        if confirming {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .pt(t.space_1)
                    .child(div().flex_1().text_size(t.text_xs).text_color(t.danger_text).child(folio_i18n::tr_static!("views-history-delete-confirm")))
                    .child(Button::new(SharedString::from(format!("snap-del-no-{id}")), folio_i18n::tr_static!("common-cancel")).ghost().sm().on_click(
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.confirm_delete = None;
                            cx.notify();
                        }),
                    ))
                    .child(Button::new(SharedString::from(format!("snap-del-yes-{id}")), folio_i18n::tr_static!("common-delete")).danger().sm().on_click(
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
            Button::new("hist-save", folio_i18n::tr_static!("views-history-save-now"))
                .primary()
                .sm()
                .icon(IconName::History)
                .disabled(!can_save)
                .on_click(cx.listener(|this, _, window, cx| this.open_form(Form::Save, String::new(), window, cx))),
        );
        if let (Some(editor), Some(form)) = (self.editor.clone(), self.form.as_ref()) {
            let (hint, ok) = match form {
                Form::Save => (folio_i18n::tr_static!("views-history-form-save-hint"), folio_i18n::tr_static!("common-save")),
                Form::Rename(_) => (folio_i18n::tr_static!("views-history-form-rename-hint"), folio_i18n::tr_static!("common-ok")),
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
                        .child(Button::new("hist-form-cancel", folio_i18n::tr_static!("common-cancel")).ghost().sm().on_click(cx.listener(|this, _, _, cx| this.close_form(cx))))
                        .child(Button::new("hist-form-ok", ok).primary().sm().on_click(cx.listener(|this, _, _, cx| this.submit_form(cx)))),
                );
            col = col.child(slide_in(form_el, replay_id("hist-form", self.epoch), &t, Edge::Top, px(6.), t.motion_base));
        }
        let mut list_el = div().w_full().flex().flex_col().gap(t.space_1);
        if self.page_id.is_none() {
            list_el = list_el.child(div().text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr_static!("views-history-open-hint")));
        } else if let Some(e) = &self.error {
            list_el = list_el.child(div().text_size(t.text_sm).text_color(t.danger_text).child(tr!("views-history-err-read", error = e.to_string())));
        } else if !self.loaded {
            list_el = list_el.child(div().text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr_static!("views-history-loading")));
        } else if self.rows.is_empty() {
            list_el = list_el.child(
                div()
                    .text_size(t.text_sm)
                    .line_height(gpui::relative(t.line_relaxed))
                    .text_color(t.text_faint)
                    .child(folio_i18n::tr_static!("views-history-empty")),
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
                    .child(folio_i18n::tr_static!("views-history-prune-note")),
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
    version_docs: Vec<DocBlock>,
    /// The version against the page as it is now.
    vs_current: DiffSet,
    /// The version against the version just before it (None for the oldest one).
    vs_previous: Option<DiffSet>,
}

/// What to compare the previewed version with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DiffBase {
    Current,
    Previous,
}

/// One comparison, ready to draw: merged rows, their marks and the rows that differ.
pub struct DiffSet {
    docs: Vec<DocBlock>,
    marks: Vec<RowMark>,
    changes: Vec<usize>,
    counts: DiffCounts,
    /// Note under the title when the page title differs in this comparison.
    title_note: Option<String>,
}

fn build_diff(old: &[folio_core::Block], new: &[folio_core::Block], title_note: Option<String>) -> DiffSet {
    let (merged, marks) = merged_rows(old, new);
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
    DiffSet { changes: change_rows(&marks), docs: prepare_blocks(merged), marks, counts, title_note }
}

/// Load a version and the current page (after everything queued is written) and build both views.
impl PreviewData {
    /// The comparison for `base` (the previous one falls back to the current page when there is none).
    fn diff(&self, base: DiffBase) -> &DiffSet {
        match base {
            DiffBase::Previous => self.vs_previous.as_ref().unwrap_or(&self.vs_current),
            DiffBase::Current => &self.vs_current,
        }
    }
}

pub fn compute_preview(db: &PathBuf, writer: Option<&WriterHandle>, id: i64) -> Result<PreviewData, String> {
    let work = || -> anyhow::Result<PreviewData> {
        if let Some(w) = writer {
            w.flush(Duration::from_secs(10));
        }
        let store = open_reader(db)?;
        let snap = store.load_snapshot(id)?.ok_or_else(|| anyhow::anyhow!(folio_i18n::tr!("views-history-err-gone")))?;
        let current = store.load_blocks(&snap.info.page_id)?;
        let current_title = store.page_title(&snap.info.page_id)?;
        let title_note = current_title.filter(|c| *c != snap.meta.title).map(|c| tr!("views-history-title-now", title = c));
        let vs_current = build_diff(&snap.blocks, &current, title_note);
        // The version before this one (the list is newest first).
        let all = store.list_snapshots(&snap.info.page_id)?;
        let prev_id = all.iter().position(|i| i.id == id).and_then(|p| all.get(p + 1)).map(|i| i.id);
        let vs_previous = match prev_id.map(|p| store.load_snapshot(p)).transpose()?.flatten() {
            Some(prev) => {
                let note = (prev.meta.title != snap.meta.title).then(|| tr!("views-history-title-before", title = prev.meta.title.as_str()));
                Some(build_diff(&prev.blocks, &snap.blocks, note))
            }
            None => None,
        };
        Ok(PreviewData {
            version_title: snap.meta.title.clone(),
            version_docs: prepare_blocks(snap.blocks),
            vs_current,
            vs_previous,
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
    base: DiffBase,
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
            base: DiffBase::Current,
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
                            d.vs_current.docs.len(),
                            d.vs_current.counts.summary(),
                            t0.elapsed().as_secs_f64() * 1e3
                        );
                        this.version_list = ListState::new(d.version_docs.len(), ListAlignment::Top, px(600.));
                        this.diff_list = ListState::new(d.vs_current.docs.len(), ListAlignment::Top, px(600.));
                        this.data = Some(Rc::new(d));
                    }
                    Err(e) => {
                        crate::diag::warn("history: could not compute a version preview", &[("error", crate::diag::text(&e))]);
                        this.error = Some(e)
                    }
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

    /// Switch what the diff compares with (rebuilds the row list; the scroll starts again).
    pub fn set_base(&mut self, base: DiffBase, cx: &mut Context<Self>) {
        let Some(d) = self.data.clone() else { return };
        if (self.base == base && self.diff_mode) || (base == DiffBase::Previous && d.vs_previous.is_none()) {
            return;
        }
        self.base = base;
        self.current = None;
        self.diff_mode = true;
        self.diff_list = ListState::new(d.diff(base).docs.len(), ListAlignment::Top, px(600.));
        cx.notify();
    }

    pub fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(d) = self.data.clone() else { return };
        if !self.diff_mode {
            self.diff_mode = true;
        }
        let ds = d.diff(self.base);
        let pos = self.current.and_then(|row| ds.changes.iter().position(|&c| c == row));
        if let Some(i) = step_change(&ds.changes, pos, forward) {
            let row = ds.changes[i];
            self.current = Some(row);
            self.diff_list.scroll_to(ListOffset { item_ix: row.saturating_sub(1), offset_in_item: px(0.) });
        }
        cx.notify();
    }

    fn banner(&self, d: &PreviewData, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let when = moment_label(d.info.created_at_ms, now_ms(), &off);
        let mut text = tr!("views-history-viewing", when = when.as_str());
        if let Some(l) = d.info.label.as_deref().filter(|l| !l.trim().is_empty()).map(display_label) {
            text.push_str(&format!(" · “{l}”"));
        }
        let snap = d.info.id;
        let top = div()
            .w_full()
            .flex()
            .items_center()
            .gap(t.space_3)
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
                Button::new("prev-back", folio_i18n::tr_static!("views-history-back-current"))
                    .outline()
                    .sm()
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Close))),
            )
            .child(
                Button::new("prev-restore", folio_i18n::tr_static!("views-history-restore"))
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
        let el = div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .px(t.space_4)
            .py(t.space_2_5)
            .bg(t.accent_soft)
            .border_b_1()
            .border_color(t.accent_border)
            .child(top)
            .child(div().pl(t.space_6).child(self.compare_toggle(d, t, cx)));
        slide_in(el, replay_id("preview-banner", 0), t, Edge::Top, px(12.), t.motion_slow).into_any_element()
    }

    /// "Comparar con: Actual | Anterior" (picking one shows the changes against it).
    fn compare_toggle(&self, d: &PreviewData, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let on = |b: DiffBase| self.diff_mode && self.base == b;
        let mut row = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .child(div().text_size(t.text_sm).text_color(t.text_secondary).child(folio_i18n::tr_static!("views-history-compare-with")))
            .child(
                Chip::new(folio_i18n::tr_static!("views-history-cmp-current"))
                    .selected(on(DiffBase::Current)).solid(true)
                    .into_element_clickable("prev-base-current", cx.listener(|this, _, _, cx| this.set_base(DiffBase::Current, cx))),
            );
        if d.vs_previous.is_some() {
            row = row.child(
                Chip::new(folio_i18n::tr_static!("views-history-cmp-previous"))
                    .selected(on(DiffBase::Previous)).solid(true)
                    .into_element_clickable("prev-base-previous", cx.listener(|this, _, _, cx| this.set_base(DiffBase::Previous, cx))),
            );
        }
        row.into_any_element()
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
                Chip::new(folio_i18n::tr_static!("views-history-tab-version"))
                    .selected(!self.diff_mode)
                    .into_element_clickable("prev-mode-version", cx.listener(|this, _, _, cx| this.set_diff_mode(false, cx))),
            )
            .child(
                Chip::new(folio_i18n::tr_static!("views-history-tab-changes"))
                    .icon(IconName::Layers)
                    .selected(self.diff_mode)
                    .into_element_clickable("prev-mode-diff", cx.listener(|this, _, _, cx| this.set_diff_mode(true, cx))),
            );
        if self.diff_mode {
            let ds = d.diff(self.base);
            let pos = self.current.and_then(|r| ds.changes.iter().position(|&c| c == r));
            let label = match (pos, ds.changes.len()) {
                (_, 0) => ds.counts.summary(),
                (Some(p), n) => tr!("views-history-change-pos", n = p + 1, total = n, summary = ds.counts.summary()),
                (None, 1) => tr!("views-history-change-one", summary = ds.counts.summary()),
                (None, n) => tr!("views-history-change-n", count = n, summary = ds.counts.summary()),
            };
            bar = bar
                .child(div().flex_1().min_w_0().truncate().text_size(t.text_sm).text_color(t.text_secondary).child(label))
                .child(
                    IconButton::new("prev-change-up", IconName::ChevronUp)
                        .sm()
                        .tooltip(folio_i18n::tr_static!("views-history-prev-change"))
                        .disabled(ds.changes.is_empty())
                        .on_click(cx.listener(|this, _, _, cx| this.step(false, cx))),
                )
                .child(
                    IconButton::new("prev-change-down", IconName::ChevronDown)
                        .sm()
                        .tooltip(folio_i18n::tr_static!("views-history-next-change"))
                        .disabled(ds.changes.is_empty())
                        .on_click(cx.listener(|this, _, _, cx| this.step(true, cx))),
                );
        } else {
            bar = bar.child(
                div().flex_1().text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr_static!("views-history-readonly-note")),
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

/// The label to show: the store writes English labels for the snapshots it takes itself.
fn display_label(label: &str) -> String {
    match label {
        "before restore" => folio_i18n::tr!("views-history-label-before-restore").into(),
        "before undo" => folio_i18n::tr!("views-history-label-before-undo").into(),
        other => other.to_string(),
    }
}

/// Short tag shown on changed rows.
fn mark_tag(m: &RowMark) -> Option<&'static str> {
    match m {
        RowMark::Same => None,
        RowMark::Added => Some(folio_i18n::tr_static!("views-history-mark-added")),
        RowMark::Removed => Some(folio_i18n::tr_static!("views-history-mark-removed")),
        RowMark::Changed { .. } => Some(folio_i18n::tr_static!("views-history-mark-changed")),
        RowMark::Moved => Some(folio_i18n::tr_static!("views-history-mark-moved")),
    }
}

pub(crate) fn read_only_block(block: &DocBlock, theme: &Theme, struck: bool) -> AnyElement {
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
                Some(e) => folio_ui::Glyph::new(e.to_string()).size(theme.icon_size).into_any_element(),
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
        Kind::Table => read_only_table(block, theme, struck),
        Kind::Image => div()
            .px(px(12.))
            .py(px(10.))
            .rounded(theme.radius)
            .bg(theme.surface)
            .border_1()
            .border_color(theme.border)
            .flex()
            .gap(px(8.))
            .items_center()
            .text_size(theme.small_size)
            .text_color(theme.text_muted)
            .child(Icon::new(IconName::Image).size(theme.icon_size).color(theme.text_muted))
            .child(SharedString::from(tr!("views-history-image-block", name = block.display().to_string())))
            .into_any_element(),
        Kind::Other(name) if &**name == "drive" => div()
            .px(px(12.))
            .py(px(10.))
            .rounded(theme.radius)
            .bg(theme.surface)
            .border_1()
            .border_color(theme.border)
            .flex()
            .gap(px(8.))
            .items_center()
            .text_size(theme.small_size)
            .text_color(theme.text_muted)
            .child(Icon::new(IconName::FolderOpen).size(theme.icon_size).color(theme.text_muted))
            .child(SharedString::from(match crate::drive_data::DriveData::parse(&block.source) {
                Some(d) => tr!("views-history-drive-block", summary = d.summary()),
                None => folio_i18n::tr!("views-history-drive-block-plain").to_string(),
            }))
            .into_any_element(),
        Kind::Other(name) if folio_interop::composite::is_composite(name) => crate::composite_view::read_only(name, &block.source, theme),
        Kind::Other(name) if &**name == crate::page_embed_data::KIND => div()
            .px(px(12.))
            .py(px(10.))
            .rounded(theme.radius)
            .bg(theme.surface)
            .border_1()
            .border_color(theme.border)
            .flex()
            .gap(px(8.))
            .items_center()
            .text_size(theme.small_size)
            .text_color(theme.text_muted)
            .child(Icon::new(IconName::BookOpen).size(theme.icon_size).color(theme.text_muted))
            .child(SharedString::from(crate::page_embed_glue::history_label(&block.source)))
            .into_any_element(),
        Kind::Other(_) if crate::formula_view::is_source_kind(&block.kind) => crate::formula_view::history_row(block, theme, struck),
        Kind::Other(name) if &**name == "canvas" => crate::canvas_preview::canvas_read_only(&block.source, theme),
        Kind::Other(name) if &**name == "database" => crate::canvas_preview::database_read_only(&block.source, theme),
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
            .child(SharedString::from(crate::registry::registry().block_label(name).to_string()))
            .into_any_element(),
        Kind::Paragraph => text(),
    };
    div()
        .w_full()
        .py(theme.block_gap)
        .pl(theme.indent_per_depth * block.depth as f32)
        .font_family(theme.sans.clone())
        .text_size(theme.body_size)
        .line_height(line_h)
        .text_color(if struck { theme.text_faint } else { theme.text })
        .child(body)
        .into_any_element()
}

/// A table drawn without editing hooks, with the same column widths as the page.
fn read_only_table(block: &DocBlock, theme: &Theme, struck: bool) -> AnyElement {
    use crate::table::{Align, CellMetrics};
    let t = block.table().clone();
    let m = CellMetrics::for_body(f32::from(theme.body_size), f32::from(theme.body_line_height()));
    let widths = crate::table::column_widths(&t, &m);
    let total: f32 = widths.iter().sum::<f32>() + 1.;
    let mut grid = div().flex().flex_col().flex_none().w(px(total)).border_t_1().border_l_1().border_color(theme.border);
    for r in 0..t.row_count() {
        let header = t.header && r == 0;
        let mut row = div().flex().flex_none();
        for c in 0..t.cols {
            let cell = div()
                .flex_none()
                .w(px(widths[c]))
                .min_w_0()
                .px(px(m.pad_x))
                .py(px(m.pad_y))
                .border_r_1()
                .border_b_1()
                .border_color(theme.border)
                .when(header, |d| d.bg(theme.surface).font_weight(FontWeight::SEMIBOLD).text_color(theme.text_strong))
                .when(struck, |d| d.text_color(theme.text_faint).line_through())
                .map(|d| match t.align(c) {
                    Align::Center => d.text_center(),
                    Align::Right => d.text_right(),
                    _ => d,
                })
                .child(crate::blocks::inline_text(t.cell(r, c), theme).0);
            row = row.child(cell);
        }
        grid = grid.child(row);
    }
    // Wide tables scroll sideways (Shift + wheel, or a horizontal wheel) instead of being clipped.
    div()
        .w_full()
        .mt(px(4.))
        .child(div().id(("prev-table", block.uid as usize)).w_full().map(folio_ui::touch::sideways).child(grid))
        .into_any_element()
}

fn marker(theme: &Theme, glyph: String, text: AnyElement) -> AnyElement {
    div()
        .flex()
        .gap(px(6.))
        .child(div().w(px(22.)).flex_shrink_0().flex().justify_end().pr(px(4.)).text_color(theme.text_muted).child(glyph))
        .child(div().flex_1().min_w_0().child(text))
        .into_any_element()
}

fn preview_row(d: &PreviewData, diff: Option<DiffBase>, ix: usize, selected: bool, t: &Tokens, theme: &Theme) -> AnyElement {
    let (docs, mark) = match diff {
        Some(b) => (&d.diff(b).docs, &d.diff(b).marks[ix]),
        None => (&d.version_docs, &RowMark::Same),
    };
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
        let drive = (fields.contains(&"text") && matches!(&block.kind, Kind::Other(n) if &**n == "drive")).then(|| crate::drive_extra::history_change(before, &block.source)).flatten();
        let line = if let Some(drive) = drive {
            drive
        } else if fields.contains(&"text") {
            let readable = match &block.kind {
                Kind::Other(k) => crate::canvas_preview::before_line(k, before),
                _ => None,
            };
            let b: String = readable.as_deref().unwrap_or(before).chars().take(240).collect();
            tr!("views-history-before", what = if b.trim().is_empty() { tr!("views-drive-raw-empty") } else { b })
        } else {
            tr!("views-history-changed-fields", fields = fields.join(", "))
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
        let mut root = div().size_full().flex().flex_col().bg(t.bg_content);
        let Some(d) = self.data.clone() else {
            let msg = self.error.clone().map(|e| tr!("views-history-err-open", error = e.to_string())).unwrap_or_else(|| folio_i18n::tr!("views-history-loading-version").into());
            return root
                .child(
                    div()
                        .w_full()
                        .flex_none()
                        .px(t.space_4)
                        .py(t.space_2_5)
                        .bg(t.accent_soft)
                        .child(Button::new("prev-back-err", folio_i18n::tr_static!("views-history-back-current")).outline().sm().on_click(cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Close)))),
                )
                .child(div().p(t.space_6).text_size(t.text_md).text_color(if self.error.is_some() { t.danger_text } else { t.text_faint }).child(msg));
        };
        root = root.child(self.banner(&d, &t, cx)).child(self.bar(&d, &t, cx));
        let diff = self.diff_mode;
        let base = diff.then_some(self.base);
        let state = if diff { self.diff_list.clone() } else { self.version_list.clone() };
        let selected = if diff { self.current } else { None };
        let dd = d.clone();
        let tt = t.clone();
        let rows = list(state, move |ix, _w, cx| {
            let theme = cx.global::<Theme>();
            preview_row(&dd, base, ix, selected == Some(ix), &tt, theme)
        })
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let title = {
            let mut h = div().w_full().pt(t.space_5).pb(t.space_3).flex().flex_col().gap(t.space_1).child(
                div()
                    .font_family(t.title_family())
                    .text_size(t.text_h2 * 1.4)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_strong)
                    .child(if d.version_title.trim().is_empty() { folio_i18n::tr!("common-untitled").to_string() } else { d.version_title.clone() }),
            );
            if let (true, Some(note)) = (diff, d.diff(self.base).title_note.clone()) {
                h = h.child(div().text_size(t.text_xs).text_color(t.warning).child(note));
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
            .child(div().flex_1().min_h_0().relative().child(rows));
        let body = div().flex_1().min_h_0().w_full().flex().child(column);
        let mode_id = replay_id(if diff { "prev-body-diff" } else { "prev-body-ver" }, 0);
        root.child(fade_in(body, mode_id, &t))
    }
}
