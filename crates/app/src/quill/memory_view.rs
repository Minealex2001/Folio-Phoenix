//! Quill › Memoria (mockup `crates/ui/mockup/quill/index.html`, frame f-mem; docs/QUILL_ARQUITECTURA.md, «Memoria»):
//! what Quill remembers of the open notebook, each memory with its origin and date. Search, filter by origin,
//! edit in place (Intro guarda, Esc cancela), pin, delete with undo, add one by hand, import from another AI
//! (`memory_import.rs`) and the per-source switches. Wide: the list grows to hundreds, so it shows pages of
//! [`PAGE`] memories with «Mostrar más».
//!
//! Reads open the notebook for a moment on the background executor; writes are jobs of the notebook's writer.
//! Nothing here logs memory text.

use folio_i18n::tr;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use web_time::Duration;

use folio_llm::{CancelToken, Embedder, ProviderKind};
use folio_quill::memory::{MAX_MEMORY_CHARS, MemorySourceKind};
use folio_quill::reach::{self, Reach, Via};
use folio_store::{MEMORY_SRC_CHAT, MEMORY_SRC_MANUAL, MEMORY_SRC_MEETING, MEMORY_SRC_PAGE, QuillMemory, QuillMemoryFilter, QuillNewMemory, Store};
use folio_ui::motion::{Edge, Presence, anim, blend, fade_in, leave, present, replay_id, slide_in};
use folio_ui::prelude::*;
use folio_ui::surfaces::{CalloutTone, EmptyState};
use gpui::prelude::*;
use gpui::{AnimationExt, AnyElement, Context, Entity, FontWeight, ScrollHandle, SharedString, Subscription, Task, Window, div, px, relative};

use super::learn::{Learnt, is_local, memory_kind};
use super::memory_import::ImportState;
use super::service::{QuillEvent, QuillHub};
use crate::field::{FieldEvent, TextField};
use crate::opener::open_reader;

/// `quill_memories.source_kind` of a memory imported from another AI (`source_label` = the AI's name).
pub use folio_store::MEMORY_SRC_IMPORT;
/// Memories drawn at first; «Mostrar más» adds as many again.
pub const PAGE: usize = 100;
/// Memories read from the notebook at most (the screen filters and searches in the store).
const LOAD_LIMIT: usize = 5000;
/// How long «Deshacer» stays after a delete.
const UNDO_FOR: Duration = Duration::from_secs(8);
/// A memory changed in the last week is «Reciente».
const RECENT_MS: i64 = 7 * 86_400_000;

/// The origin filter of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Filter {
    All,
    Chat,
    Page,
    Meeting,
    Import,
    Manual,
    Pinned,
}

impl Filter {
    pub const ALL: [Filter; 7] = [Filter::All, Filter::Chat, Filter::Page, Filter::Meeting, Filter::Import, Filter::Manual, Filter::Pinned];

    pub fn label(self) -> &'static str {
        use folio_i18n::tr_static;
        match self {
            Filter::All => tr_static!("quillui-memory-f-all"),
            Filter::Chat => tr_static!("quillui-memory-f-chat"),
            Filter::Page => tr_static!("quillui-memory-f-page"),
            Filter::Meeting => tr_static!("quillui-memory-f-meeting"),
            Filter::Import => tr_static!("quillui-memory-f-import"),
            Filter::Manual => tr_static!("quillui-memory-f-manual"),
            Filter::Pinned => tr_static!("quillui-memory-f-pinned"),
        }
    }

    pub fn icon(self) -> Option<IconName> {
        match self {
            Filter::All => None,
            Filter::Pinned => Some(IconName::Pin),
            f => f.kind().map(kind_icon),
        }
    }

    /// The `source_kind` it keeps (`None`: every kind).
    pub fn kind(self) -> Option<&'static str> {
        match self {
            Filter::Chat => Some(MEMORY_SRC_CHAT),
            Filter::Page => Some(MEMORY_SRC_PAGE),
            Filter::Meeting => Some(MEMORY_SRC_MEETING),
            Filter::Import => Some(MEMORY_SRC_IMPORT),
            Filter::Manual => Some(MEMORY_SRC_MANUAL),
            Filter::All | Filter::Pinned => None,
        }
    }

    /// The store query for this filter and the search box.
    pub fn query(self, search: &str) -> QuillMemoryFilter {
        QuillMemoryFilter { query: search.trim().to_string(), source_kind: self.kind().map(str::to_string), pinned_only: self == Filter::Pinned, limit: LOAD_LIMIT }
    }

    /// How many memories it holds, from the counts per kind.
    pub fn count(self, c: &Counts) -> i64 {
        match self {
            Filter::All => c.total,
            Filter::Pinned => c.pinned,
            f => f.kind().and_then(|k| c.by_kind.get(k)).copied().unwrap_or(0),
        }
    }
}

pub fn kind_icon(kind: &str) -> IconName {
    match kind {
        MEMORY_SRC_CHAT => IconName::MessageSquare,
        MEMORY_SRC_PAGE => IconName::FileText,
        MEMORY_SRC_MEETING => IconName::Video,
        MEMORY_SRC_IMPORT => IconName::Download,
        _ => IconName::Pencil,
    }
}

/// The origin chip of a memory: «De un chat», «De “Plan”», «De una reunión», «Importado de ChatGPT», «Añadido a mano».
pub fn origin_label(m: &QuillMemory) -> String {
    let label = m.source_label.trim();
    match m.source_kind.as_str() {
        MEMORY_SRC_CHAT => tr!("quillui-memory-o-chat"),
        MEMORY_SRC_PAGE if !label.is_empty() => tr!("quillui-memory-o-page-named", label = label),
        MEMORY_SRC_PAGE => tr!("quillui-memory-o-page"),
        MEMORY_SRC_MEETING => tr!("quillui-memory-o-meeting"),
        MEMORY_SRC_IMPORT if !label.is_empty() => tr!("quillui-memory-o-import-named", label = label),
        MEMORY_SRC_IMPORT => tr!("quillui-memory-o-import"),
        _ => tr!("quillui-memory-o-manual"),
    }
}

/// «Aprendido con Ollama», from the provider stored on the memory (`None` for memories added by hand).
pub fn learnt_with(m: &QuillMemory) -> Option<String> {
    let id = m.provider.as_deref()?;
    let name = match ProviderKind::from_id(id) {
        Some(ProviderKind::Fake) => tr!("quillui-memory-fake-provider"),
        Some(k) => k.label().to_string(),
        None => id.to_string(),
    };
    Some(if m.source_kind == MEMORY_SRC_IMPORT { tr!("quillui-memory-learnt-extracted", name = name.as_str()) } else { tr!("quillui-memory-learnt", name = name.as_str()) })
}

/// «hoy», «ayer», «28 nov».
pub fn day_label(ms: i64, clock: &crate::clock::Clock) -> String {
    let day = (ms + clock.offset_ms).div_euclid(crate::clock::DAY_MS);
    match clock.today() - day {
        0 => tr!("quillui-memory-day-today"),
        1 => tr!("quillui-memory-day-yesterday"),
        _ => crate::clock::compact_date(day, folio_store::queries::civil_from_days(clock.today()).0),
    }
}

/// Memories per kind, pinned and total (the filter chips and the side card).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counts {
    pub by_kind: HashMap<String, i64>,
    pub pinned: i64,
    pub total: i64,
}

/// Keep the list as the store orders it after a local change: pinned first, then newest change.
pub fn sort_list(v: &mut [QuillMemory]) {
    v.sort_by(|a, b| b.pinned.cmp(&a.pinned).then(b.updated_at.cmp(&a.updated_at)).then(b.id.cmp(&a.id)));
}

/// The three groups of the list: «Fijados», «Recientes» (changed in the last week) and «Anteriores».
pub fn groups(v: &[QuillMemory], now_ms: i64) -> Vec<(&'static str, Vec<&QuillMemory>)> {
    let pinned: Vec<&QuillMemory> = v.iter().filter(|m| m.pinned).collect();
    let recent: Vec<&QuillMemory> = v.iter().filter(|m| !m.pinned && now_ms - m.updated_at < RECENT_MS).collect();
    let older: Vec<&QuillMemory> = v.iter().filter(|m| !m.pinned && now_ms - m.updated_at >= RECENT_MS).collect();
    [(folio_i18n::tr_static!("quillui-memory-g-pinned"), pinned), (folio_i18n::tr_static!("quillui-memory-g-recent"), recent), (folio_i18n::tr_static!("quillui-memory-g-older"), older)].into_iter().filter(|g| !g.1.is_empty()).collect()
}

/// The memory screen's state (a field of the hub).
pub struct MemState {
    /// Quill › Memoria is the page shown in Quill's full screen (instead of the conversation).
    pub shown: bool,
    /// Replays the screen's entrance.
    pub epoch: usize,
    /// On a phone the cards of the side are a sheet, opened next to «Añadir».
    pub options: Presence,
    pub query: Entity<TextField>,
    pub add_field: Entity<TextField>,
    pub edit_field: Entity<TextField>,
    pub filter: Filter,
    pub list: Vec<QuillMemory>,
    pub counts: Counts,
    pub loaded: bool,
    pub editing: Option<i64>,
    pub adding: bool,
    /// The memory a citation asked for: scrolled to and highlighted.
    pub focus: Option<i64>,
    pending_scroll: Option<i64>,
    /// Learnt or imported in this session: marked «Nuevo».
    pub fresh: HashSet<i64>,
    /// «Quill aprendió N cosas nuevas…» on top of the list.
    pub bar: Option<String>,
    pub bar_epoch: usize,
    /// Memories playing their leave animation before the delete is written.
    pub leaving: HashSet<i64>,
    /// Per memory, bumped when it moves (pin, undo): replays its entrance.
    pub moved: HashMap<i64, usize>,
    pub limit: usize,
    /// The last delete, for «Deshacer».
    pub undo: Option<i64>,
    pub undo_presence: Presence,
    undo_seq: u64,
    /// Per-source switch waiting for the «sale del equipo» warning.
    pub warn: Option<MemorySourceKind>,
    pub scroll: ScrollHandle,
    pub import: ImportState,
    load_seq: u64,
    load_task: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl MemState {
    pub fn new(cx: &mut Context<QuillHub>) -> Self {
        let query = cx.new(|cx| TextField::plain("quill-mem-search", &tr!("quillui-memory-ph-search"), cx).icon(IconName::Search).max_chars(120));
        let add_field = cx.new(|cx| TextField::plain("quill-mem-add", &tr!("quillui-memory-ph-add"), cx).max_chars(MAX_MEMORY_CHARS));
        let edit_field = cx.new(|cx| TextField::plain("quill-mem-edit", &tr!("quillui-memory-ph-edit"), cx).max_chars(MAX_MEMORY_CHARS));
        let subs = vec![
            cx.subscribe(&query, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Changed => this.memory_reload(cx),
                FieldEvent::Escape => this.mem.query.update(cx, |f, cx| f.clear(cx)),
                FieldEvent::Submit => {}
            }),
            cx.subscribe(&add_field, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.memory_add_now(cx),
                FieldEvent::Escape => {
                    this.mem.adding = false;
                    cx.notify();
                }
                FieldEvent::Changed => {}
            }),
            cx.subscribe(&edit_field, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.memory_save_edit(cx),
                FieldEvent::Escape => {
                    this.mem.editing = None;
                    cx.notify();
                }
                FieldEvent::Changed => {}
            }),
        ];
        Self {
            shown: false,
            epoch: 0,
            options: Presence::new(false),
            query,
            add_field,
            edit_field,
            filter: Filter::All,
            list: Vec::new(),
            counts: Counts::default(),
            loaded: false,
            editing: None,
            adding: false,
            focus: None,
            pending_scroll: None,
            fresh: HashSet::new(),
            bar: None,
            bar_epoch: 0,
            leaving: HashSet::new(),
            moved: HashMap::new(),
            limit: PAGE,
            undo: None,
            undo_presence: Presence::new(false),
            undo_seq: 0,
            warn: None,
            scroll: ScrollHandle::new(),
            import: ImportState::default(),
            load_seq: 0,
            load_task: None,
            _subs: subs,
        }
    }
}

/// The memory given with a question (hook for backend.rs, on the question's thread): the user's profile
/// (restrictions, preferences, current facts; always, for the system prompt) and, as sources of kind «memoria»
/// (numbered with the others), pinned memories and the closest to the question within `budget_chars`.
/// Empty for the temporary chat, without a notebook, or if the memory cannot be read.
pub fn memory_for(db: &Path, embedder: Option<&dyn Embedder>, question: &str, temporary: bool, budget_chars: usize, cancel: &CancelToken) -> folio_quill::memory::MemoryContext {
    if temporary || budget_chars == 0 {
        return Default::default();
    }
    let qv = embedder.and_then(|e| match folio_quill::retrieve::query_vector(e, question, cancel) {
        Ok(v) => Some(v),
        Err(err) => {
            if err.kind != folio_llm::ErrorKind::Cancelled {
                crate::diag::warn("quill: memory: embedding model failed, choosing by text", &[("message", crate::diag::text(&err.message)), ("detail", err.detail.as_deref().map(crate::diag::text).into())]);
            }
            None
        }
    });
    match open_reader(db).and_then(|s| folio_quill::memory::select(&s, qv.as_ref(), question, budget_chars)) {
        Ok(v) => v,
        Err(e) => {
            crate::diag::warn("quill: memory: could not pick the memory for the question", &[("error", crate::diag::err(&e))]);
            Default::default()
        }
    }
}


/// The character budget for memories given the model's context (tokens): about a tenth of it, 800..4000.
pub fn memory_budget(context_tokens: usize) -> usize {
    (context_tokens * 4 / 10 / 4).clamp(800, 4000)
}

fn read_all(db: &Path, f: QuillMemoryFilter) -> anyhow::Result<(Vec<QuillMemory>, Counts)> {
    let s = open_reader(db)?;
    let list = s.quill_memory_list(&f)?;
    let (by_kind, total) = s.quill_memory_counts()?;
    let pinned = s.quill_memories_pinned()?.len() as i64;
    Ok((list, Counts { by_kind: by_kind.into_iter().collect(), pinned, total }))
}

impl QuillHub {
    pub(crate) fn mem_job<T: Send + 'static>(&self, cx: &mut Context<Self>, f: impl FnOnce(&mut Store) -> anyhow::Result<T> + Send + 'static) -> Task<anyhow::Result<T>> {
        let writer = self.nb.as_ref().map(|n| n.writer.clone());
        cx.background_spawn(async move {
            let w = writer.ok_or_else(|| anyhow::anyhow!(tr!("quillui-memory-err-no-notebook")))?;
            w.run_job_now("quill-memory", f).recv_timeout(Duration::from_secs(20)).map_err(|_| anyhow::anyhow!(tr!("quillui-memory-err-timeout")))?.map_err(|e| anyhow::anyhow!(e))
        })
    }

    fn mem_fail(&mut self, what: &str, e: anyhow::Error, cx: &mut Context<Self>) {
        crate::diag::warn("quill: memory: a screen operation failed", &[("op", match what { "corregir el recuerdo" => "edit", "fijar el recuerdo" => "pin", "borrar el recuerdo" => "delete", "recuperar el recuerdo" => "restore", "añadir el recuerdo" => "add", _ => "other" }.into()), ("error", crate::diag::err(&e))]);
        cx.emit(QuillEvent::Toast { message: match what { "corregir el recuerdo" => tr!("quillui-memory-fail-edit"), "fijar el recuerdo" => tr!("quillui-memory-fail-pin"), "borrar el recuerdo" => tr!("quillui-memory-fail-delete"), "recuperar el recuerdo" => tr!("quillui-memory-fail-restore"), "añadir el recuerdo" => tr!("quillui-memory-fail-add"), _ => tr!("quillui-memory-fail-other") }, error: true });
        self.memory_reload(cx);
    }

    /// Read the list again (search box and filter as they are).
    pub(crate) fn memory_reload(&mut self, cx: &mut Context<Self>) {
        let Some(nb) = self.nb.clone() else { return };
        let f = self.mem.filter.query(self.mem.query.read(cx).value());
        self.mem.load_seq += 1;
        let seq = self.mem.load_seq;
        let task = cx.background_spawn(async move { read_all(&nb.db, f) });
        self.mem.load_task = Some(cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| {
                if this.mem.load_seq != seq {
                    return;
                }
                match res {
                    Ok((list, counts)) => {
                        if let Some(id) = this.mem.focus
                            && let Some(ix) = list.iter().position(|m| m.id == id)
                        {
                            this.mem.limit = this.mem.limit.max((ix / PAGE + 1) * PAGE);
                            this.mem.pending_scroll = Some(id);
                        }
                        this.mem.list = list;
                        this.mem.counts = counts;
                    }
                    Err(e) => crate::diag::warn("quill: memory: could not read the list", &[("error", crate::diag::err(&e))]),
                }
                this.mem.loaded = true;
                cx.notify();
            })
            .ok();
        }));
    }

    /// Hook (service.rs `set_notebook`): another notebook has its own memory.
    pub(crate) fn memory_notebook_changed(&mut self, cx: &mut Context<Self>) {
        self.mem.list.clear();
        self.mem.counts = Counts::default();
        self.mem.loaded = false;
        self.mem.editing = None;
        self.mem.adding = false;
        self.mem.focus = None;
        self.mem.fresh.clear();
        self.mem.bar = None;
        self.mem.leaving.clear();
        self.mem.undo = None;
        self.mem.warn = None;
        self.mem.limit = PAGE;
        self.import_close(cx);
        if self.nb.is_none() {
            self.mem.shown = false;
        } else {
            self.memory_reload(cx);
        }
    }

    /// Open Quill › Memoria (`focus`: on that memory, e.g. from a citation). Hook for chat.rs/service.rs.
    pub fn open_memory(&mut self, focus: Option<i64>, cx: &mut Context<Self>) {
        if self.nb.is_none() {
            return;
        }
        self.flows_close();
        self.mem.shown = true;
        self.mem.epoch += 1;
        self.mem.focus = focus;
        self.mem.editing = None;
        self.panel_history = false;
        if focus.is_some() {
            self.mem.filter = Filter::All;
            self.mem.query.update(cx, |f, cx| f.clear(cx)); // reloads
        }
        self.memory_reload(cx);
        cx.emit(QuillEvent::GoFull);
        cx.notify();
    }

    /// «Ver» after Quill learnt: the memory screen with those memories marked.
    pub fn open_memory_fresh(&mut self, ids: Vec<i64>, cx: &mut Context<Self>) {
        self.mem.fresh.extend(ids.iter().copied());
        self.open_memory(ids.first().copied(), cx);
    }

    /// Back to the conversation (the nav entries and the conversation list call it).
    /// The memory is what the full screen shows.
    pub(crate) fn memory_shown(&self) -> bool {
        self.mem.shown
    }

    pub(crate) fn memory_close(&mut self, cx: &mut Context<Self>) {
        if self.flows.shown {
            self.flows_close();
            cx.notify();
        }
        if self.mem.shown {
            self.mem.options.set(false, Duration::ZERO, cx);
            self.mem.shown = false;
            self.mem.editing = None;
            self.mem.adding = false;
            cx.notify();
        }
    }

    /// Quill learnt (learn.rs): mark the new memories and refresh.
    pub(crate) fn memory_learnt(&mut self, l: &Learnt, cx: &mut Context<Self>) {
        let ids: Vec<i64> = l.report.added.iter().chain(l.report.updated.iter()).copied().collect();
        self.mem.fresh.extend(ids.iter().copied());
        let n = ids.len();
        let from = match l.kind {
            MemorySourceKind::Chat => tr!("quillui-memory-from-chat"),
            MemorySourceKind::Page if !l.label.trim().is_empty() => tr!("quillui-memory-from-page-named", label = l.label.trim()),
            MemorySourceKind::Page => tr!("quillui-memory-from-page"),
            MemorySourceKind::Meeting => tr!("quillui-memory-from-meeting"),
        };
        self.mem.bar = Some(tr!("quillui-memory-learnt-bar", count = n, from = from.as_str()));
        self.mem.bar_epoch += 1;
        self.memory_reload(cx);
    }

    fn set_filter(&mut self, f: Filter, cx: &mut Context<Self>) {
        if self.mem.filter != f {
            self.mem.filter = f;
            self.mem.limit = PAGE;
            self.mem.epoch += 1;
            self.memory_reload(cx);
        }
    }

    // -- edits ---------------------------------------------------------------------------------

    fn memory_start_edit(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.mem.list.iter().find(|m| m.id == id) else { return };
        let text = m.text.clone();
        self.mem.adding = false;
        self.mem.editing = Some(id);
        self.mem.edit_field.update(cx, |f, cx| {
            f.set_value(&text, cx);
            f.focus(window, cx);
        });
        cx.notify();
    }

    fn memory_save_edit(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.mem.editing else { return };
        let text = self.mem.edit_field.read(cx).value().split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            self.mem.edit_field.update(cx, |f, cx| f.fail(cx));
            return;
        }
        self.mem.editing = None;
        let Some(m) = self.mem.list.iter_mut().find(|m| m.id == id) else { return };
        if m.text == text {
            cx.notify();
            return;
        }
        m.text = text.clone();
        m.edited = true;
        let task = self.mem_job(cx, move |s| s.quill_memory_set_text(id, &text, true));
        cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| match res {
                Ok(_) => cx.emit(QuillEvent::Toast { message: tr!("quillui-memory-toast-edited"), error: false }),
                Err(e) => this.mem_fail("corregir el recuerdo", e, cx),
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn memory_toggle_pin(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(m) = self.mem.list.iter_mut().find(|m| m.id == id) else { return };
        let pinned = !m.pinned;
        m.pinned = pinned;
        self.mem.counts.pinned += if pinned { 1 } else { -1 };
        *self.mem.moved.entry(id).or_insert(0) += 1;
        if self.mem.filter == Filter::Pinned && !pinned {
            self.mem.list.retain(|m| m.id != id);
        }
        sort_list(&mut self.mem.list);
        let task = self.mem_job(cx, move |s| s.quill_memory_set_pinned(id, pinned));
        cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| match res {
                Ok(_) => cx.emit(QuillEvent::Toast {
                    message: if pinned { tr!("quillui-memory-toast-pinned") } else { tr!("quillui-memory-toast-unpinned") },
                    error: false,
                }),
                Err(e) => this.mem_fail("fijar el recuerdo", e, cx),
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn memory_delete(&mut self, id: i64, cx: &mut Context<Self>) {
        if !self.mem.leaving.insert(id) {
            return;
        }
        if self.mem.editing == Some(id) {
            self.mem.editing = None;
        }
        let t = tokens(cx).clone();
        let hold = if t.reduce_motion { t.motion_fast } else { t.motion_base };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold).await;
            this.update(cx, |this, cx| this.memory_delete_now(id, cx)).ok();
        })
        .detach();
        cx.notify();
    }

    fn memory_delete_now(&mut self, id: i64, cx: &mut Context<Self>) {
        self.mem.leaving.remove(&id);
        let Some(m) = self.mem.list.iter().find(|m| m.id == id).cloned() else { return };
        self.mem.list.retain(|x| x.id != id);
        self.mem.counts.total -= 1;
        if let Some(c) = self.mem.counts.by_kind.get_mut(&m.source_kind) {
            *c -= 1;
        }
        if m.pinned {
            self.mem.counts.pinned -= 1;
        }
        let task = self.mem_job(cx, move |s| s.quill_memory_delete(id));
        cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| {
                if let Err(e) = res {
                    this.mem_fail("borrar el recuerdo", e, cx);
                }
            })
            .ok();
        })
        .detach();
        self.mem.undo = Some(id);
        self.mem.undo_seq += 1;
        let seq = self.mem.undo_seq;
        let hold = tokens(cx).motion_base;
        self.mem.undo_presence.set(true, hold, cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(UNDO_FOR).await;
            this.update(cx, |this, cx| {
                if this.mem.undo_seq == seq {
                    this.mem.undo = None;
                    let hold = tokens(cx).motion_base;
                    this.mem.undo_presence.set(false, hold, cx);
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn memory_undo(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.mem.undo.take() else { return };
        self.mem.undo_seq += 1;
        let hold = tokens(cx).motion_base;
        self.mem.undo_presence.set(false, hold, cx);
        *self.mem.moved.entry(id).or_insert(0) += 1;
        let task = self.mem_job(cx, move |s| s.quill_memory_undelete(id));
        cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| match res {
                Ok(_) => this.memory_reload(cx),
                Err(e) => this.mem_fail("recuperar el recuerdo", e, cx),
            })
            .ok();
        })
        .detach();
    }

    fn memory_start_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mem.adding = true;
        self.mem.editing = None;
        self.mem.add_field.update(cx, |f, cx| {
            f.clear(cx);
            f.focus(window, cx);
        });
        cx.notify();
    }

    fn memory_add_now(&mut self, cx: &mut Context<Self>) {
        let text = self.mem.add_field.read(cx).value().split_whitespace().collect::<Vec<_>>().join(" ");
        if text.chars().count() < 3 {
            self.mem.add_field.update(cx, |f, cx| f.fail(cx));
            return;
        }
        self.mem.adding = false;
        let new = QuillNewMemory {
            text,
            source_kind: MEMORY_SRC_MANUAL.into(),
            source_id: None,
            source_label: String::new(),
            provider: None,
            model: None,
            pinned: false,
            extra: Default::default(),
        };
        let task = self.mem_job(cx, move |s| s.quill_memory_add(&new).map(|m| m.id));
        cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| match res {
                Ok(id) => {
                    this.mem.fresh.insert(id);
                    this.mem.add_field.update(cx, |f, cx| f.clear(cx));
                    cx.emit(QuillEvent::Toast { message: tr!("quillui-memory-toast-added"), error: false });
                    this.memory_reload(cx);
                }
                Err(e) => this.mem_fail("añadir el recuerdo", e, cx),
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// The origin chip: open the chat, the page or the meeting the memory came from.
    fn memory_open_origin(&mut self, m: &QuillMemory, cx: &mut Context<Self>) {
        let Some(id) = m.source_id.clone() else { return };
        match m.source_kind.as_str() {
            MEMORY_SRC_CHAT => {
                if !self.convs.iter().any(|c| c.id == id) && self.convs_loaded {
                    cx.emit(QuillEvent::Toast { message: tr!("quillui-memory-toast-no-chat"), error: true });
                    return;
                }
                self.memory_close(cx);
                self.open_conv(id, cx);
            }
            MEMORY_SRC_PAGE => cx.emit(QuillEvent::OpenBlock { page_id: id, block_id: None }),
            MEMORY_SRC_MEETING => {
                let Some(nb) = self.nb.clone() else { return };
                let task = cx.background_spawn(async move {
                    let s = open_reader(&nb.db)?;
                    Ok::<_, anyhow::Error>(s.meeting_blocks()?.into_iter().find(|r| r.block.id == id).map(|r| (r.page_id, r.block.id)))
                });
                cx.spawn(async move |this, cx| {
                    let res = task.await;
                    this.update(cx, |_, cx| match res {
                        Ok(Some((page_id, block))) => cx.emit(QuillEvent::OpenBlock { page_id, block_id: Some(block) }),
                        _ => cx.emit(QuillEvent::Toast { message: tr!("quillui-memory-toast-no-meeting"), error: true }),
                    })
                    .ok();
                })
                .detach();
            }
            _ => {}
        }
    }

    /// A per-source switch (memory screen and Ajustes › Quill). Turning notes or meetings on with a cloud
    /// provider first shows the warning ([`MemState::warn`]); `confirm` is its «Enviar a …» button.
    pub(crate) fn memory_switch(&mut self, kind: MemorySourceKind, on: bool, confirm: bool, cx: &mut Context<Self>) {
        let provider = memory_kind(&self.prefs);
        // The first time, with who gets it and how; then, a warning in its place.
        if on && let Some(p) = provider.filter(|p| !is_local(*p) && !self.prefs.has_consent(*p)) {
            let url = self.prefs.task_target(super::prefs::Task::Memory).map(|(c, _)| c.base_url());
            self.ask_consent_to(p, url, super::service::AfterConsent::Learn { model: None, kinds: vec![kind] }, cx);
            return;
        }
        if on && !confirm && self.prefs.memory.needs_warning(kind, provider) {
            self.mem.warn = Some(kind);
            cx.notify();
            return;
        }
        self.mem.warn = None;
        self.change_prefs(|p| p.memory.set(kind, on, provider), cx);
        let what = source_word(kind);
        cx.emit(QuillEvent::Toast {
            message: if on { tr!("quillui-memory-toast-learning-on", what = what) } else { tr!("quillui-memory-toast-learning-off", what = what) },
            error: false,
        });
    }

    // -- drawing -------------------------------------------------------------------------------

    /// The memory screen (the right side of Quill's full screen).
    pub(crate) fn render_memory(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        if !self.mem.loaded && self.nb.is_some() && self.mem.load_task.is_none() {
            self.memory_reload(cx);
        }
        let clock = crate::clock::Clock::now();
        let empty = self.mem.loaded && self.mem.counts.total == 0;
        // Every row is a direct child of the scroll column, so `scroll_to_item` can bring one into view.
        let mut kids: Vec<AnyElement> = Vec::new();
        // header
        let crumb = div()
            .flex()
            .items_center()
            .gap(t.space_1)
            .text_size(t.text_sm)
            .text_color(t.text_muted)
            .child(
                folio_ui::tap("quill-mem-crumb")
                    .flex()
                    .items_center()
                    .gap(t.space_1)
                    .px(t.space_1)
                    .rounded(t.radius_sm)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_hover).text_color(t.text))
                    .child(Icon::new(IconName::Sparkles).size(t.icon_xs).color(t.accent_text))
                    .child("Quill")
                    .on_click(cx.listener(|this, _, _, cx| this.memory_close(cx))),
            )
            .child(Icon::new(IconName::ChevronRight).size(t.icon_xs).color(t.text_faint))
            .child(div().text_color(t.text).child(tr!("quillui-memory-crumb")));
        let name = self.nb.as_ref().map(|n| n.name.clone()).unwrap_or_default();
        let head = div()
            .flex()
            .flex_col()
            .gap(t.space_1_5)
            .children(t.phone.is_none().then_some(crumb))
            .child(div().font_family(t.title_family()).text_size(t.text_title).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(tr!("quillui-memory-title")))
            .child(div().max_w(px(620.)).text_size(t.text_md).line_height(relative(t.line_relaxed)).text_color(t.text_muted).child(tr!("quillui-memory-intro", name = name.as_str())));
        kids.push(fade_in(head, replay_id("quill-mem-head", self.mem.epoch), &t).into_any_element());

        let phone = t.phone.is_some();
        if empty {
            kids.push(self.render_mem_empty(&t, cx));
        } else {
            kids.push(self.render_mem_tools(&t, cx));
            if let Some(bar) = self.mem.bar.clone() {
                let el = div()
                    .flex()
                    .items_center()
                    .gap(t.space_2_5)
                    .mt(t.space_3)
                    .px(t.space_3)
                    .py(t.space_2_5)
                    .rounded(t.radius_lg)
                    .bg(t.accent_faint)
                    .border_1()
                    .border_color(t.accent_border)
                    .text_size(t.text_md)
                    .child(Icon::new(IconName::Sparkles).size(t.icon_md).color(t.accent_text))
                    .child(div().flex_1().min_w_0().child(bar))
                    .child(IconButton::new("quill-mem-bar-x", IconName::X).sm().tooltip(folio_i18n::tr_static!("quillui-memory-close-notice")).on_click(cx.listener(|this, _, _, cx| {
                        this.mem.bar = None;
                        cx.notify();
                    })));
                kids.push(slide_in(el, replay_id("quill-mem-bar", self.mem.bar_epoch), &t, Edge::Top, px(6.), t.motion_slow).into_any_element());
            }
            if self.mem.adding {
                kids.push(self.render_mem_adding(&t, cx));
            }
            let q = self.mem.query.read(cx).value().trim().to_string();
            if self.mem.loaded && self.mem.list.is_empty() {
                let msg = if q.is_empty() {
                    tr!("quillui-memory-empty-filter", filter = self.mem.filter.label())
                } else if self.mem.filter != Filter::All {
                    tr!("quillui-memory-empty-search-filter", query = q.as_str())
                } else {
                    tr!("quillui-memory-empty-search", query = q.as_str())
                };
                kids.push(div().py(t.space_8).text_center().text_size(t.text_md).text_color(t.text_faint).child(msg).into_any_element());
            }
            let shown: Vec<QuillMemory> = self.mem.list.iter().take(self.mem.limit).cloned().collect();
            let mut scroll_to: Option<usize> = None;
            for (label, items) in groups(&shown, clock.now_ms) {
                let h = div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .mt(t.space_5)
                    .mb(t.space_1)
                    .px(t.space_3)
                    .text_size(t.text_xs)
                    .text_color(t.text_faint)
                    .child(label.to_uppercase())
                    .child(div().px(t.space_1_5).rounded(t.radius_full).bg(t.chip).text_size(t.text_2xs).child(items.len().to_string()));
                kids.push(h.into_any_element());
                for m in items {
                    if self.mem.pending_scroll == Some(m.id) {
                        scroll_to = Some(kids.len());
                    }
                    let row = self.render_mem_row(m, &clock, &t, window, cx);
                    kids.push(row);
                }
            }
            let rest = self.mem.list.len().saturating_sub(self.mem.limit);
            if rest > 0 {
                let more = div().flex().justify_center().pt(t.space_4).child(
                    Button::new("quill-mem-more", tr!("quillui-memory-show-more", rest = rest)).sm().outline().on_click(cx.listener(|this, _, _, cx| {
                        this.mem.limit += PAGE;
                        cx.notify();
                    })),
                );
                kids.push(more.into_any_element());
            }
            if let Some(i) = scroll_to {
                self.mem.scroll.scroll_to_item(i);
                self.mem.pending_scroll = None;
            }
        }

        let col = div()
            .id("quill-mem-scroll")
            .track_scroll(&self.mem.scroll)
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .px(if phone { t.space_4 } else { t.space_8 })
            .pt(if phone { t.space_4 } else { t.space_6 })
            .pb(t.space_10)
            .children(kids.into_iter().map(|k| div().flex_none().w_full().child(k)));
        let aside = (!phone).then(|| self.render_mem_aside(&t, cx));
        let status = {
            let total = self.mem.counts.total;
            let mut s = div()
                .flex_none()
                .flex()
                .items_center()
                .gap(t.space_2)
                .h(t.status_bar_height)
                .px(t.space_4)
                .border_t_1()
                .border_color(t.border_subtle)
                .text_size(t.text_xs)
                .text_color(t.text_faint)
                .child(Icon::new(IconName::Brain).size(t.icon_xs).color(t.text_faint))
                .child(tr!("quillui-memory-count", count = total));
            if self.learn_paused() {
                s = s.child(div().flex_1()).child(folio_ui::motion::fade_in(
                    div().flex().items_center().gap(t.space_1).child(Icon::new(IconName::Pause).size(t.icon_xs).color(t.text_faint)).child(tr!("quillui-memory-paused-busy")),
                    "quill-mem-pc-paused",
                    &t,
                ));
            } else if self.learner.busy {
                s = s.child(div().flex_1()).child(super::setup::busy_line(&t, folio_i18n::tr_static!("quillui-memory-learning")).text_size(t.text_xs));
            }
            s
        };
        // The undo bar sits over the list column, so it never covers the aside.
        let undo = self.render_mem_undo(&t, cx);
        let col = div().relative().flex_1().min_w_0().h_full().child(col).children(undo);
        let body = div().flex_1().min_h_0().flex().justify_center().child(div().w_full().max_w(px(1124.)).h_full().flex().gap(t.space_6).child(col).children(aside));
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(t.bg_content)
            .child(body)
            .children((!phone || self.learner.busy).then_some(status))
            .into_any_element()
    }

    /// (On a phone) opens the sheet with what stands at the side in a wide window.
    fn mem_options_button(&self, cx: &mut Context<Self>) -> IconButton {
        IconButton::new("quill-mem-options", IconName::SlidersHorizontal).tooltip(tr!("quillui-memory-options")).on_click(cx.listener(|this, _, _, cx| this.mem_options(true, cx)))
    }

    fn mem_options(&mut self, open: bool, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_slow;
        self.mem.options.set(open, hold, cx);
        cx.notify();
    }

    pub(crate) fn render_mem_options(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.mem.options.mounted() {
            return None;
        }
        let t = tokens(cx).clone();
        let sheet = folio_ui::overlays::Dialog::new(tr!("quillui-memory-options"))
            .icon(IconName::Brain, false)
            .leaving(!self.mem.options.is_open())
            .epoch(self.mem.options.epoch())
            .child(self.render_mem_cards(&t, cx))
            .action(Button::new("quill-mem-options-done", tr!("common-done")).primary().on_click(cx.listener(|this, _, _, cx| this.mem_options(false, cx))))
            .on_backdrop_click(cx.listener(|this, _, _, cx| this.mem_options(false, cx)));
        Some(div().absolute().top_0().left_0().size_full().child(sheet).into_any_element())
    }

    fn render_mem_tools(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let q = self.mem.query.read(cx).value().trim().to_string();
        let results = (!q.is_empty()).then(|| {
            let n = self.mem.list.len();
            div().flex_none().text_size(t.text_sm).text_color(t.text_faint).child(tr!("quillui-memory-results", count = n))
        });
        let options = t.phone.is_some().then(|| self.mem_options_button(cx));
        let search = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .child(div().flex_1().min_w_0().child(self.mem.query.clone()))
            .children(results)
            .when(!q.is_empty(), |d| {
                d.child(IconButton::new("quill-mem-clear", IconName::X).sm().tooltip(folio_i18n::tr_static!("quillui-memory-clear-search")).on_click(cx.listener(|this, _, window, cx| {
                    this.mem.query.update(cx, |f, cx| {
                        f.clear(cx);
                        f.focus(window, cx);
                    })
                })))
            })
            .children(options).child(Button::new("quill-mem-add-btn", folio_i18n::tr_static!("common-add")).sm().outline().icon(IconName::Plus).tooltip(folio_i18n::tr_static!("quillui-memory-add-btn-tip")).on_click(cx.listener(|this, _, window, cx| this.memory_start_add(window, cx))));
        let mut pills = div().flex().flex_wrap().gap(t.space_1_5).mt(t.space_3);
        for f in Filter::ALL {
            let n = f.count(&self.mem.counts);
            if n == 0 && !matches!(f, Filter::All | Filter::Chat | Filter::Page | Filter::Meeting) && self.mem.filter != f {
                continue; // «Importados», «A mano» and «Fijados» only once there is one
            }
            let on = self.mem.filter == f;
            let mut p = folio_ui::tap(SharedString::from(format!("quill-mem-f-{}", f.label())))
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .h(px(28.))
                .px(t.space_2_5)
                .rounded(t.radius_full)
                .border_1()
                .text_size(t.text_sm)
                .cursor_pointer()
                .when(on, |d| d.bg(t.accent_soft).border_color(t.accent_border).text_color(t.text_strong))
                .when(!on, |d| d.border_color(t.border_subtle).text_color(t.text_secondary).hover(|s| s.bg(t.surface_hover)))
                .on_click(cx.listener(move |this, _, _, cx| this.set_filter(f, cx)));
            if let Some(i) = f.icon() {
                p = p.child(Icon::new(i).size(t.icon_xs).color(if on { t.accent_text } else { t.text_faint }));
            }
            p = p.child(f.label()).child(div().text_size(t.text_xs).text_color(t.text_faint).child(n.to_string()));
            pills = pills.child(p);
        }
        div().flex().flex_col().mt(t.space_5).child(search).child(pills).into_any_element()
    }

    fn render_mem_adding(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let el = div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .mt(t.space_4)
            .p(t.space_3)
            .rounded(t.radius_lg)
            .bg(t.surface)
            .border_1()
            .border_color(t.accent_border)
            .child(div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(tr!("quillui-memory-add-title")))
            .child(self.mem.add_field.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .text_size(t.text_xs)
                    .text_color(t.text_faint)
                    .child(div().flex_1().min_w_0().child(tr!("quillui-memory-add-hint")))
                    .child(Button::new("quill-mem-add-cancel", folio_i18n::tr_static!("common-cancel")).sm().ghost().on_click(cx.listener(|this, _, _, cx| {
                        this.mem.adding = false;
                        cx.notify();
                    })))
                    .child(Button::new("quill-mem-add-save", folio_i18n::tr_static!("common-save")).sm().primary().on_click(cx.listener(|this, _, _, cx| this.memory_add_now(cx)))),
            );
        slide_in(el, "quill-mem-adding", t, Edge::Top, px(6.), t.motion_slow).into_any_element()
    }

    fn render_mem_row(&mut self, m: &QuillMemory, clock: &crate::clock::Clock, t: &Tokens, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let id = m.id;
        let phone = t.phone.is_some();
        let group: SharedString = format!("quill-mem-row-{id}").into();
        let fresh = self.mem.fresh.contains(&id);
        let focused = self.mem.focus == Some(id);
        let editing = self.mem.editing == Some(id);
        let moved = self.mem.moved.get(&id).copied().unwrap_or(0);
        let mc = m.clone();
        let origin = div()
            .id(("quill-mem-org", id as u64))
            .flex()
            .items_center()
            .gap(t.space_1)
            .h(px(22.))
            .pl(t.space_1_5)
            .pr(t.space_2)
            .rounded(t.radius_sm)
            .bg(t.chip)
            .text_size(t.text_xs)
            .text_color(t.text_secondary)
            .max_w(px(320.))
            .child(Icon::new(kind_icon(&m.source_kind)).size(t.icon_xs).color(t.text_faint))
            .child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(origin_label(m)))
            .when(m.source_id.is_some() && matches!(m.source_kind.as_str(), MEMORY_SRC_CHAT | MEMORY_SRC_PAGE | MEMORY_SRC_MEETING), |d| {
                let tip = match m.source_kind.as_str() {
                    MEMORY_SRC_CHAT if !m.source_label.trim().is_empty() => tr!("quillui-memory-open-chat", label = m.source_label.trim()),
                    MEMORY_SRC_MEETING if !m.source_label.trim().is_empty() => tr!("quillui-memory-open-meeting", label = m.source_label.trim()),
                    _ => tr!("quillui-memory-open-origin"),
                };
                d.cursor_pointer().hover(|s| s.bg(t.accent_soft).text_color(t.accent_text)).tooltip(Tooltip::text(tip)).on_click(cx.listener(move |this, _, _, cx| this.memory_open_origin(&mc, cx)))
            });
        let mut meta = div().flex().flex_wrap().items_center().gap(t.space_1_5).text_size(t.text_xs).text_color(t.text_faint).child(origin).child(day_label(m.created_at, clock));
        if let Some(w) = learnt_with(m) {
            // (in a phone it falls on a line of its own, where the dot joins nothing)
            meta = meta.child(if t.phone.is_some() { w.to_string() } else { format!("· {w}") });
        }
        if m.edited {
            meta = meta.child(div().italic().child(format!("· {}", tr!("quillui-memory-edited-by-you"))));
        }
        if fresh {
            meta = meta.child(div().px(t.space_1_5).rounded(t.radius_full).bg(t.accent).text_color(t.on_accent).text_size(t.text_2xs).font_weight(FontWeight::SEMIBOLD).child(tr!("quillui-memory-new")));
        }
        let body: AnyElement = if editing {
            fade_in(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_2)
                    .child(self.mem.edit_field.clone())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_1_5)
                            .text_size(t.text_xs)
                            .text_color(t.text_faint)
                            .child(tr!("quillui-memory-edit-hint"))
                            .child(div().flex_1())
                            .child(Button::new(("quill-mem-cancel", id as u64), folio_i18n::tr_static!("common-cancel")).sm().ghost().on_click(cx.listener(|this, _, _, cx| {
                                this.mem.editing = None;
                                cx.notify();
                            })))
                            .child(Button::new(("quill-mem-save", id as u64), folio_i18n::tr_static!("common-save")).sm().primary().on_click(cx.listener(|this, _, _, cx| this.memory_save_edit(cx)))),
                    ),
                ("quill-mem-edit", id as u64),
                t,
            )
            .into_any_element()
        } else {
            div().font_family(t.title_family()).text_size(t.text_body).line_height(relative(1.45)).text_color(t.text_strong).child(m.text.clone()).into_any_element()
        };
        let actions = div()
            .flex()
            .flex_none()
            .items_start()
            .gap(t.space_0_5)
            .when(!editing, |d| {
                d.child(
                    div().when(!m.pinned && !phone, |d| d.map(folio_ui::touch::hidden).group_hover(group.clone(), |s| s.visible())).child(
                        IconButton::new(("quill-mem-pin", id as u64), IconName::Pin)
                            .sm()
                            .selected(m.pinned)
                            .tooltip(if m.pinned { folio_i18n::tr_static!("quillui-memory-unpin") } else { folio_i18n::tr_static!("quillui-memory-pin") })
                            .on_click(cx.listener(move |this, _, _, cx| this.memory_toggle_pin(id, cx))),
                    ),
                )
                .child(
                    div()
                        .flex()
                        .gap(t.space_0_5)
                        .when(!phone, |d| d.map(folio_ui::touch::hidden))
                        .group_hover(group.clone(), |s| s.visible())
                        .child(IconButton::new(("quill-mem-ed", id as u64), IconName::Pencil).sm().tooltip(folio_i18n::tr_static!("quillui-memory-correct")).on_click(cx.listener(move |this, _, window, cx| this.memory_start_edit(id, window, cx))))
                        .child(IconButton::new(("quill-mem-del", id as u64), IconName::Trash2).sm().tooltip(folio_i18n::tr_static!("common-delete")).on_click(cx.listener(move |this, _, _, cx| this.memory_delete(id, cx)))),
                )
            });
        let row = div()
            .id(("quill-mem-row", id as u64))
            .group(group)
            .flex()
            .gap(t.space_3)
            .px(t.space_3)
            .py(t.space_2_5)
            .rounded(t.radius_lg)
            .border_1()
            .border_color(gpui::transparent_black())
            .when(editing, |d| d.bg(t.surface).border_color(t.accent_border))
            .when(!editing, |d| d.hover(|s| s.bg(t.surface).border_color(t.border_subtle)))
            .when(t.phone.is_some(), |d| d.flex_col().gap(t.space_1))
            .child(div().when(t.phone.is_none(), |d| d.flex_1()).min_w_0().flex().flex_col().gap(t.space_1_5).child(body).child(meta))
            .child(actions.when(t.phone.is_some(), |d| d.justify_end()));
        if self.mem.leaving.contains(&id) {
            return leave(row, ("quill-mem-leave", id as u64), t, Edge::Left, px(10.)).into_any_element();
        }
        let row: AnyElement = if fresh || focused {
            // New or asked-for memories glow for a moment, then settle.
            let (from, to) = (t.accent_soft, t.accent_soft.opacity(0.));
            row.with_animation(replay_id(format!("quill-mem-glow-{id}"), moved), anim(t, Duration::from_millis(2400), folio_ui::motion::Ease::Out), move |e, v| {
                e.bg(blend(from, to, v))
            })
            .into_any_element()
        } else {
            row.into_any_element()
        };
        slide_in(div().child(row), replay_id(format!("quill-mem-in-{id}"), moved), t, Edge::Bottom, px(4.), t.motion_base).into_any_element()
    }

    fn render_mem_empty(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let actions = div()
            .flex()
            .flex_wrap()
            .justify_center()
            .gap(t.space_2)
            .child(Button::new("quill-mem-e-chat", folio_i18n::tr_static!("quillui-memory-empty-chat")).primary().icon(IconName::Sparkles).on_click(cx.listener(|this, _, _, cx| this.memory_close(cx))))
            .child(Button::new("quill-mem-e-add", folio_i18n::tr_static!("quillui-memory-empty-add")).outline().icon(IconName::Plus).on_click(cx.listener(|this, _, window, cx| this.memory_start_add(window, cx))))
            .child(Button::new("quill-mem-e-imp", folio_i18n::tr_static!("quillui-memory-empty-import")).outline().icon(IconName::Download).on_click(cx.listener(|this, _, _, cx| { this.mem_options(false, cx); this.import_open(cx) })))
            .children(t.phone.is_some().then(|| self.mem_options_button(cx)));
        let mut el = div().flex().flex_col().mt(t.space_6).child(
            EmptyState::new(IconName::Brain, folio_i18n::tr_static!("quillui-memory-empty-title"))
                .description(folio_i18n::tr_static!("quillui-memory-empty-desc"))
                .action(actions),
        );
        if self.mem.adding {
            el = el.child(self.render_mem_adding(t, cx));
        }
        fade_in(el, replay_id("quill-mem-empty", self.mem.epoch), t).into_any_element()
    }

    /// What it learns from, importing, where it is kept and what it is used for.
    fn render_mem_cards(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let card = |title: &str| {
            div()
                .flex()
                .flex_col()
                .gap(t.space_2)
                .p(t.space_4)
                .rounded(t.radius_lg)
                .bg(t.surface)
                .border_1()
                .border_color(t.border_subtle)
                .child(div().text_size(t.text_sm).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(title.to_string()))
        };
        let p = |s: String| div().text_size(t.text_sm).line_height(relative(t.line_normal)).text_color(t.text_muted).child(s);
        let mut sources = card(folio_i18n::tr_static!("quillui-memory-card-learns")).child(p(tr!("quillui-memory-card-learns-desc")));
        sources = sources.child(self.render_source_switches(t, "quill-mem", cx));
        if !self.prefs.configured() {
            sources = sources.child(p(tr!("quillui-memory-learns-off")));
        }
        sources = sources.children(self.render_learn_help(t, "quill-mem", cx));
        let name = self.nb.as_ref().map(|n| n.name.clone()).unwrap_or_default();
        let import = card(folio_i18n::tr_static!("quillui-memory-card-import"))
            .child(p(tr!("quillui-memory-card-import-desc")))
            .child(div().child(Button::new("quill-mem-import", folio_i18n::tr_static!("quillui-memory-empty-import")).sm().outline().icon(IconName::Download).on_click(cx.listener(|this, _, _, cx| { this.mem_options(false, cx); this.import_open(cx) }))));
        let stored = card(folio_i18n::tr_static!("quillui-memory-card-stored")).child(p(tr!("quillui-memory-card-stored-desc", name = name.as_str())));
        let uses = card(folio_i18n::tr_static!("quillui-memory-card-uses"))
            .child(p(tr!("quillui-memory-card-uses-desc")))
            .child(div().child(Button::new("quill-mem-settings", folio_i18n::tr_static!("quillui-memory-settings-btn")).sm().ghost().icon(IconName::SlidersHorizontal).on_click(cx.listener(|this, _, _, cx| { this.mem_options(false, cx); cx.emit(QuillEvent::OpenSettings) }))));
        let reach = (!self.prefs.reach.is_empty()).then(|| {
            let mut c = card(folio_i18n::tr_static!("quillui-memory-reach")).child(p(tr!("quillui-memory-reach-desc")));
            for r in &self.prefs.reach {
                c = c.child(self.render_mem_reach(r, t, cx));
            }
            c
        });
        div().flex_none().flex().flex_col().gap(t.space_3_5).child(sources).children(reach).child(import).child(stored).child(uses).into_any_element()
    }

    /// A person, the application they are written by, and forgetting it.
    fn render_mem_reach(&self, r: &Reach, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let id = reach::key(&r.name);
        let (hub, was, who) = (cx.entity(), r.clone(), r.name.clone());
        let now = Via::ALL.iter().position(|v| *v == r.via).unwrap_or(0);
        let via = folio_ui::Dropdown::new(format!("quill-mem-via-{id}"), Via::ALL.iter().map(|v| v.label().into()).collect(), now)
            .on_select(move |i, _, cx| hub.update(cx, |h, cx| h.change_prefs(|p| reach::put(&mut p.reach, Reach { via: Via::ALL[i], ..was.clone() }), cx)));
        let row = div()
            .flex()
            .items_center()
            .gap(t.space_1)
            .child(div().flex_1().min_w_0().truncate().text_size(t.text_sm).text_color(t.text).child(r.name.clone()))
            .child(via)
            .child(IconButton::new(SharedString::from(format!("quill-mem-forget-{id}")), IconName::X).sm().tooltip(folio_i18n::tr_static!("quillui-memory-reach-forget")).on_click(cx.listener(move |this, _, _, cx| {
                this.change_prefs(
                    |p| {
                        reach::forget(&mut p.reach, &who);
                    },
                    cx,
                );
                cx.notify();
            })));
        let el = div().flex().flex_col().child(row).children(r.number.clone().map(|n| div().truncate().text_size(t.text_xs).text_color(t.text_faint).child(n)));
        fade_in(el, SharedString::from(format!("quill-mem-reach-{id}")), t).into_any_element()
    }

    fn render_mem_aside(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("quill-mem-aside")
            .w(px(284.))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .pt(t.space_6)
            .pb(t.space_6)
            .pr(t.space_4)
            .child(self.render_mem_cards(t, cx))
            .into_any_element()
    }

    /// The three switches «Chats», «Notas», «Reuniones» with the warning for a cloud provider. Shared with
    /// Ajustes › Quill (`settings_memory.rs`); `prefix` keeps the element ids apart.
    pub(crate) fn render_source_switches(&mut self, t: &Tokens, prefix: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let provider = memory_kind(&self.prefs);
        let hub = cx.entity();
        let mut col = div().flex().flex_col().gap(t.space_1);
        for (kind, icon, label, store_kind) in [
            (MemorySourceKind::Chat, IconName::MessageSquare, folio_i18n::tr_static!("quillui-memory-f-chat"), MEMORY_SRC_CHAT),
            (MemorySourceKind::Page, IconName::FileText, folio_i18n::tr_static!("quillui-memory-f-page"), MEMORY_SRC_PAGE),
            (MemorySourceKind::Meeting, IconName::Video, folio_i18n::tr_static!("quillui-memory-f-meeting"), MEMORY_SRC_MEETING),
        ] {
            let on = self.prefs.memory.source_on(kind, provider.or(Some(ProviderKind::Embedded)));
            let n = self.mem.counts.by_kind.get(store_kind).copied().unwrap_or(0);
            let h = hub.clone();
            let sub = match kind {
                _ if provider.is_some_and(|p| !is_local(p)) && !on => tr!("quillui-memory-src-off-cloud", provider = provider.map(|p| p.label()).unwrap_or_default()),
                _ => tr!("quillui-memory-count", count = n),
            };
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2_5)
                    .py(t.space_1)
                    .child(Icon::new(icon).size(t.icon_sm).color(t.text_muted))
                    .child(div().flex_1().min_w_0().flex().flex_col().child(div().text_size(t.text_md).text_color(t.text).child(label)).child(div().text_size(t.text_xs).text_color(t.text_faint).child(sub)))
                    .child(Switch::new(SharedString::from(format!("{prefix}-src-{}", kind.id())), on).on_change(move |v, _, cx| h.update(cx, |this, cx| this.memory_switch(kind, v, false, cx)))),
            );
            if self.mem.warn == Some(kind)
                && let Some(p) = provider
            {
                let what = source_word(kind);
                let warn = Callout::new()
                    .tone(CalloutTone::Warning)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.space_2)
                            .child(div().text_size(t.text_sm).child(tr!("quillui-memory-warn", what = what, provider = p.label())))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(t.space_1_5)
                                    .child(Button::new(SharedString::from(format!("{prefix}-warn-ok")), tr!("quillui-memory-warn-send", provider = p.label())).sm().primary().on_click(cx.listener(move |this, _, _, cx| this.memory_switch(kind, true, true, cx))))
                                    .child(Button::new(SharedString::from(format!("{prefix}-warn-no")), folio_i18n::tr_static!("common-cancel")).sm().ghost().on_click(cx.listener(|this, _, _, cx| {
                                        this.mem.warn = None;
                                        cx.notify();
                                    }))),
                            ),
                    );
                col = col.child(slide_in(div().child(warn), SharedString::from(format!("{prefix}-warn-{}", kind.id())), t, Edge::Top, px(4.), t.motion_slow));
            }
        }
        col.into_any_element()
    }

    /// Under the switches: what stands in the way of learning, and what to do about it. Nothing when it learns.
    pub(crate) fn render_learn_help(&mut self, t: &Tokens, prefix: &'static str, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.prefs.configured() {
            return None;
        }
        let text = |s: String| div().text_size(t.text_sm).line_height(relative(t.line_normal)).text_color(t.text_muted).child(s);
        if memory_kind(&self.prefs).is_none() {
            // The chat's model in the cloud, one click away (it asks first).
            let chat = self.prefs.active.clone().filter(|_| super::learn::effective_kind(&self.prefs).is_some_and(|k| !is_local(k)));
            let name = super::learn::effective_kind(&self.prefs).map(|k| k.label()).unwrap_or_default();
            let el = div().flex().flex_col().gap(t.space_2).child(text(if cfg!(target_arch = "wasm32") { tr!("quillui-memory-learns-needs-far") } else { tr!("quillui-memory-learns-no-model") })).child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(t.space_1_5)
                    .children(chat.map(|a| {
                        Button::new(SharedString::from(format!("{prefix}-learn-cloud")), tr!("quillui-memory-learn-with", name = name)).sm().outline().icon(IconName::Cloud).on_click(cx.listener(move |this, _, _, cx| {
                            this.choose_task(super::prefs::Task::Memory, super::prefs::TaskChoice::Use(a.clone()), cx)
                        }))
                    }))
                    .children(cfg!(not(target_arch = "wasm32")).then(|| Button::new(SharedString::from(format!("{prefix}-learn-local")), folio_i18n::tr_static!("quillset-tasks-add-local")).sm().ghost().icon(IconName::Plus).on_click(cx.listener(|this, _, _, cx| {
                        this.mem_options(false, cx);
                        this.open_add_connection(cx)
                    })))),
            );
            return Some(fade_in(el, SharedString::from(format!("{prefix}-learn-none")), t).into_any_element());
        }
        let why = self.learner.trouble.clone()?;
        Some(fade_in(div().child(Callout::new().tone(CalloutTone::Warning).text(tr!("quillui-memory-learn-trouble", error = why.as_str()))), SharedString::from(format!("{prefix}-learn-trouble")), t).into_any_element())
    }

    fn render_mem_undo(&mut self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let bar = div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .px(t.space_4)
            .py(t.space_2_5)
            .rounded(t.radius_lg)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border)
            .shadow_lg()
            .text_size(t.text_md)
            .text_color(t.text)
            .child(Icon::new(IconName::Trash2).size(t.icon_sm).color(t.text_muted))
            .child(tr!("quillui-memory-deleted"))
            .child(Button::new("quill-mem-undo", folio_i18n::tr_static!("common-undo")).sm().outline().icon(IconName::Undo2).on_click(cx.listener(|this, _, _, cx| this.memory_undo(cx))));
        let el = present(&self.mem.undo_presence, div().id("quill-mem-undo-bar").child(bar), "quill-mem-undo-p", t, Edge::Bottom, px(10.), cx)?;
        Some(div().absolute().bottom(t.space_4).left_0().right_0().flex().justify_center().child(el).into_any_element())
    }
}

fn source_word(kind: MemorySourceKind) -> &'static str {
    match kind {
        MemorySourceKind::Chat => folio_i18n::tr_static!("quillui-memory-what-chats"),
        MemorySourceKind::Page => folio_i18n::tr_static!("quillui-memory-what-pages"),
        MemorySourceKind::Meeting => folio_i18n::tr_static!("quillui-memory-what-meetings"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem(id: i64, kind: &str, label: &str, pinned: bool, updated: i64) -> QuillMemory {
        QuillMemory {
            id,
            text: format!("Recuerdo {id}"),
            source_kind: kind.into(),
            source_id: None,
            source_label: label.into(),
            created_at: updated,
            updated_at: updated,
            pinned,
            edited: false,
            deleted_at: None,
            provider: None,
            model: None,
            vec_model: None,
            extra: Default::default(),
        }
    }

    #[test]
    fn filters_map_to_the_store() {
        let f = Filter::Meeting.query("  faro ");
        assert_eq!((f.source_kind.as_deref(), f.query.as_str(), f.pinned_only), (Some("meeting"), "faro", false));
        assert!(Filter::Pinned.query("").pinned_only && Filter::Pinned.query("").source_kind.is_none());
        assert_eq!(Filter::Import.kind(), Some(MEMORY_SRC_IMPORT));
        let c = Counts { by_kind: [("chat".to_string(), 3), ("import".to_string(), 2)].into_iter().collect(), pinned: 1, total: 5 };
        assert_eq!(Filter::All.count(&c), 5);
        assert_eq!(Filter::Chat.count(&c), 3);
        assert_eq!(Filter::Page.count(&c), 0);
        assert_eq!(Filter::Pinned.count(&c), 1);
    }

    #[test]
    fn origins_in_spanish() {
        assert_eq!(origin_label(&mem(1, "chat", "Planes", false, 0)), "De un chat");
        assert_eq!(origin_label(&mem(1, "page", "Plan de migración", false, 0)), "De “Plan de migración”");
        assert_eq!(origin_label(&mem(1, "meeting", "Revisión", false, 0)), "De una reunión");
        assert_eq!(origin_label(&mem(1, "import", "ChatGPT", false, 0)), "Importado de ChatGPT");
        assert_eq!(origin_label(&mem(1, "manual", "", false, 0)), "Añadido a mano");
        let mut m = mem(1, "chat", "", false, 0);
        assert_eq!(learnt_with(&m), None);
        m.provider = Some("ollama".into());
        assert_eq!(learnt_with(&m).as_deref(), Some("Aprendido con Ollama"));
    }

    #[test]
    fn pinned_first_then_groups() {
        let now = 100 * 86_400_000;
        let mut v = vec![mem(1, "chat", "", false, now - 10 * 86_400_000), mem(2, "page", "", true, now - 20 * 86_400_000), mem(3, "page", "", false, now - 1000)];
        sort_list(&mut v);
        assert_eq!(v.iter().map(|m| m.id).collect::<Vec<_>>(), vec![2, 3, 1]);
        let g = groups(&v, now);
        assert_eq!(g.iter().map(|(l, x)| (*l, x.len())).collect::<Vec<_>>(), vec![("Fijados", 1), ("Recientes", 1), ("Anteriores", 1)]);
        assert_eq!(memory_budget(8192), 819);
        assert_eq!(memory_budget(2048), 800);
        assert_eq!(memory_budget(200_000), 4000);
    }

    #[test]
    fn day_labels() {
        let clock = crate::clock::Clock { now_ms: 20_000 * 86_400_000 + 3_600_000, offset_ms: 0 };
        assert_eq!(day_label(clock.now_ms, &clock), "hoy");
        assert_eq!(day_label(clock.now_ms - 86_400_000, &clock), "ayer");
        assert!(day_label(clock.now_ms - 30 * 86_400_000, &clock).chars().any(|c| c.is_ascii_digit()));
    }
}

impl QuillHub {
    /// Quill saved, updated or forgot a memory in the chat (host.rs): mark it, refresh the memory screen and say
    /// so at once (a toast with «Ver»; the memory screen shows its own bar).
    pub(crate) fn memory_from_chat(&mut self, turn: u64, m: super::host::MemoryMsg, cx: &mut Context<Self>) {
        use super::host::MemoryMsg;
        let (message, ids) = match m {
            MemoryMsg::Saved { id, text, replaced: Some(old) } => (format!("Quill actualizó un recuerdo: «{}» (antes «{}»)", short(&text), short(&old)), vec![id]),
            MemoryMsg::Saved { id, text, replaced: None } => (format!("Quill lo recordará: «{}»", short(&text)), vec![id]),
            MemoryMsg::Forgot { text, .. } => (format!("Quill olvidó: «{}»", short(&text)), Vec::new()),
        };
        self.mem.fresh.extend(ids.iter().copied());
        let ids_empty = ids.is_empty();
        // The «Quill aprendió…» bar under the turn, like the learning ones.
        if let Some(t) = self.chat.turns.iter_mut().find(|t| t.id == turn) {
            let epoch = t.memory.len() + 1;
            t.memory.push(super::learn::LearnNotice { count: ids.len(), message: Some(message), first: None, ids, epoch });
        }
        // the mascot is happy when it saves (or updates) a memory
        if !ids_empty {
            self.look_happy(cx);
        }
        self.memory_reload(cx);
        cx.notify();
    }
}

/// A memory cut for a toast (about one line).
fn short(s: &str) -> String {
    let s = s.trim();
    if s.chars().count() <= 70 { s.to_string() } else { format!("{}…", s.chars().take(69).collect::<String>().trim_end()) }
}
