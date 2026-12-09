//! Root view: sidebar + page pane + status line, overlays (search, trash
//! confirmation), and everything that talks to the store.
//!
//! Reading happens on the background executor through short-lived read
//! connections; every change goes through the single writer thread
//! (`writer.rs`). Nothing here blocks on the disk except at quit.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use folio_core::PageTreeEntry;
use folio_store::Store;
use gpui::{
    App, Context, Entity, FocusHandle, Global, IntoElement, KeyBinding, MouseButton, Render,
    SharedString, Task, UniformListScrollHandle, Window, actions, canvas, div, prelude::*, px,
};

use crate::model::{DocBlock, prepare_blocks};
use crate::opener::{OpenedNotebook, Source, Startup, open_notebook, open_reader};
use crate::page::{PageEvent, PageState, PageView};
use crate::perf::Perf;
use crate::search::{SearchEvent, SearchView};
use crate::stress::stress_blocks;
use crate::theme::Theme;
use crate::writer::{SaveState, WriterHandle};

actions!(
    folio_app,
    [
        NewPage,
        OpenSearch,
        TrashSelected,
        SidebarUp,
        SidebarDown,
        SidebarOpen,
        ConfirmTrash,
        CancelTrash
    ]
);

/// `--bench-open`: how many times the synthetic page is opened.
const BENCH_ROUNDS: u32 = 3;

pub const ROOT_CONTEXT: &str = "FolioRoot";
pub const SIDEBAR_CONTEXT: &str = "FolioSidebar";
const CONFIRM_CONTEXT: &str = "FolioConfirm";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-n", NewPage, Some(ROOT_CONTEXT)),
        KeyBinding::new("ctrl-k", OpenSearch, Some(ROOT_CONTEXT)),
        KeyBinding::new("ctrl-p", OpenSearch, Some(ROOT_CONTEXT)),
        KeyBinding::new("delete", TrashSelected, Some(SIDEBAR_CONTEXT)),
        KeyBinding::new("up", SidebarUp, Some(SIDEBAR_CONTEXT)),
        KeyBinding::new("down", SidebarDown, Some(SIDEBAR_CONTEXT)),
        KeyBinding::new("enter", SidebarOpen, Some(SIDEBAR_CONTEXT)),
        KeyBinding::new("enter", ConfirmTrash, Some(CONFIRM_CONTEXT)),
        KeyBinding::new("escape", CancelTrash, Some(CONFIRM_CONTEXT)),
    ]);
}

/// The running writer, reachable from the window-close and quit hooks.
#[derive(Default)]
pub struct WriterGlobal(pub Rc<RefCell<Option<WriterHandle>>>);

impl Global for WriterGlobal {}

impl WriterGlobal {
    /// Write everything still queued and stop the writer (blocks, bounded).
    pub fn shutdown(&self) {
        let w = self.0.borrow_mut().take();
        if let Some(w) = w {
            let t0 = Instant::now();
            let ok = w.shutdown(Duration::from_secs(15));
            crate::trace!("writer shutdown: ok={ok} in {:?}", t0.elapsed());
            if !ok {
                eprintln!("[folio] writer did not finish in time; unsaved changes may be lost");
            }
        }
    }
}

pub struct SidebarRow {
    pub id: String,
    /// As stored (may be empty; the UI shows "Untitled").
    pub title: SharedString,
    pub emoji: Option<SharedString>,
    pub depth: u32,
}

impl SidebarRow {
    pub fn display_title(&self) -> SharedString {
        if self.title.trim().is_empty() { "Untitled".into() } else { self.title.clone() }
    }
}

fn rows_from(tree: Vec<PageTreeEntry>) -> Vec<SidebarRow> {
    tree.into_iter()
        .map(|e| SidebarRow {
            id: e.meta.id,
            title: e.meta.title.into(),
            emoji: e.meta.emoji.filter(|s| !s.trim().is_empty()).map(Into::into),
            depth: e.depth,
        })
        .collect()
}

pub struct FolioApp {
    pub(crate) page: Entity<PageView>,
    db: Option<PathBuf>,
    /// Long-lived read connection for loading pages (background thread only).
    reader: Option<Arc<Mutex<Store>>>,
    writer: Option<WriterHandle>,
    writer_global: Rc<RefCell<Option<WriterHandle>>>,
    pub(crate) notebook_name: SharedString,
    pub(crate) rows: Vec<SidebarRow>,
    pub(crate) selected: Option<usize>,
    pub(crate) sidebar_scroll: UniformListScrollHandle,
    pub(crate) sidebar_message: Option<(SharedString, bool)>,
    pub(crate) sidebar_focus: FocusHandle,
    /// Row waiting for the trash confirmation.
    pub(crate) confirm_trash: Option<usize>,
    confirm_focus: FocusHandle,
    search: Option<Entity<SearchView>>,
    save_state: SaveState,
    perf: Rc<RefCell<Perf>>,
    open_largest: bool,
    bench_round: u32,
    bench_blocks: usize,
    _startup_task: Option<Task<()>>,
    load_task: Option<Task<()>>,
    op_task: Option<Task<()>>,
    _status_task: Option<Task<()>>,
}

/// Run store code, turning both errors and panics into a displayable message.
fn guarded<T>(f: impl FnOnce() -> anyhow::Result<T>) -> Result<T, String> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(format!("{e:#}")),
        Err(panic) => {
            let msg = panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "unknown panic".into());
            Err(format!("internal error: {msg}"))
        }
    }
}

/// Load one page's blocks (after everything queued for writing is on disk, so
/// leaving a page and coming back never shows stale text).
fn load_page(
    db: &PathBuf,
    reader: Option<&Arc<Mutex<Store>>>,
    writer: Option<&WriterHandle>,
    id: &str,
) -> Result<Vec<DocBlock>, String> {
    guarded(|| {
        let t0 = Instant::now();
        if let Some(w) = writer {
            w.flush(Duration::from_secs(10));
        }
        let t_flush = t0.elapsed();
        // The shared connection is only ever used here (one load at a time);
        // if it is busy or poisoned, open a private one.
        let shared = reader.and_then(|r| r.try_lock().ok());
        let own;
        let reader: &Store = match shared.as_deref() {
            Some(s) => s,
            None => {
                own = open_reader(db)?;
                &own
            }
        };
        let t_open = t0.elapsed();
        let mut blocks = reader.load_blocks(id)?;
        crate::trace!(
            "load_page: flush {:.1} ms, open {:.1} ms, query+rows {:.1} ms ({} blocks)",
            t_flush.as_secs_f64() * 1e3,
            (t_open - t_flush).as_secs_f64() * 1e3,
            (t0.elapsed() - t_open).as_secs_f64() * 1e3,
            blocks.len()
        );
        // v1 data can hold blocks with empty or repeated ids; edits address
        // blocks by id, so give those fresh ones (through the writer) first.
        let mut seen = std::collections::HashSet::with_capacity(blocks.len());
        let bad = blocks.iter().any(|b| b.id.is_empty() || !seen.insert(b.id.as_str()));
        if bad && let Some(w) = writer {
            let n = w
                .repair_ids(id)
                .recv_timeout(Duration::from_secs(30))
                .map_err(|e| anyhow::anyhow!("repairing block ids: {e}"))?
                .map_err(|e| anyhow::anyhow!(e))?;
            crate::trace!("repaired {n} block ids");
            blocks = reader.load_blocks(id)?;
        }
        let t_p = Instant::now();
        let prepared = prepare_blocks(blocks);
        crate::trace!("load_page: prepare_blocks {:.1} ms", t_p.elapsed().as_secs_f64() * 1e3);
        Ok(prepared)
    })
}

impl FolioApp {
    pub fn new(startup: Startup, perf: Rc<RefCell<Perf>>, cx: &mut Context<Self>) -> Self {
        let page = cx.new(|cx| PageView::new(perf.clone(), cx));
        cx.subscribe(&page, |this, _, ev: &PageEvent, cx| match ev {
            PageEvent::Changed => {
                this.poll_save_state(cx);
                cx.notify();
            }
            PageEvent::BenchFrame => {
                // Round 1 is the cold open (fonts, glyphs); later rounds reopen
                // an identical page in the warm app.
                this.bench_round += 1;
                if this.bench_round < BENCH_ROUNDS {
                    this.start_stress(this.bench_blocks, cx);
                } else {
                    cx.quit();
                }
            }
            PageEvent::TitleChanged { page_id, title } => {
                if let Some(row) = this.rows.iter_mut().find(|r| &r.id == page_id) {
                    row.title = title.clone().into();
                }
                cx.notify();
            }
        })
        .detach();
        let writer_global = cx
            .try_global::<WriterGlobal>()
            .map(|g| g.0.clone())
            .unwrap_or_else(|| {
                let g = WriterGlobal::default();
                let rc = g.0.clone();
                cx.set_global(g);
                rc
            });
        let mut this = Self {
            page,
            db: None,
            reader: None,
            writer: None,
            writer_global,
            notebook_name: SharedString::default(),
            rows: Vec::new(),
            selected: None,
            sidebar_scroll: UniformListScrollHandle::new(),
            sidebar_message: None,
            sidebar_focus: cx.focus_handle(),
            confirm_trash: None,
            confirm_focus: cx.focus_handle(),
            search: None,
            save_state: SaveState::Saved,
            perf,
            open_largest: startup.open_largest,
            bench_round: 0,
            bench_blocks: 0,
            _startup_task: None,
            load_task: None,
            op_task: None,
            _status_task: None,
        };
        match startup.source {
            Source::Stress(n) => this.start_stress(n, cx),
            _ => this.start_notebook(startup, cx),
        }
        this._status_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(120)).await;
                if this.update(cx, |this, cx| this.tick(cx)).is_err() {
                    break;
                }
            }
        }));
        this
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.poll_save_state(cx);
        if self.perf.borrow().burst_ended() {
            cx.notify(); // a frame is what reports the finished scroll burst
        }
    }

    fn poll_save_state(&mut self, cx: &mut Context<Self>) {
        let Some(w) = &self.writer else { return };
        let st = w.state();
        if st != self.save_state {
            self.save_state = st;
            cx.notify();
        }
    }

    // -- startup ---------------------------------------------------------------------

    fn start_stress(&mut self, n: usize, cx: &mut Context<Self>) {
        self.bench_blocks = n;
        self.notebook_name = "Stress test (in memory, not saved)".into();
        self.rows = vec![SidebarRow {
            id: "stress".into(),
            title: format!("Synthetic page · {n} blocks").into(),
            emoji: Some("🧪".into()),
            depth: 0,
        }];
        self.selected = Some(0);
        let title: SharedString = format!("Stress test — {n} blocks").into();
        self.page.update(cx, |p, cx| {
            p.set_loading(title, Some("🧪".into()), Some("stress".into()), cx)
        });
        let page = self.page.clone();
        self.load_task = Some(cx.spawn(async move |_, cx| {
            // "Load" is what opening a stored page costs after the rows are
            // read: preparing the blocks. Generating the text is not counted.
            let (blocks, elapsed) = cx
                .background_spawn(async move {
                    let raw = stress_blocks(n);
                    let t0 = Instant::now();
                    let prepared = prepare_blocks(raw);
                    (prepared, t0.elapsed())
                })
                .await;
            page.update(cx, |p, cx| p.set_blocks(blocks, elapsed, cx));
        }));
    }

    fn start_notebook(&mut self, startup: Startup, cx: &mut Context<Self>) {
        self.sidebar_message = Some(("Opening notebook…".into(), false));
        self.page.update(cx, |p, cx| p.set_empty("Opening notebook…", cx));
        self._startup_task = Some(cx.spawn(async move |this, cx| {
            let opened = cx
                .background_spawn(async move { guarded(|| open_notebook(&startup)) })
                .await;
            this.update(cx, |this, cx| this.notebook_opened(opened, cx)).ok();
        }));
    }

    fn notebook_opened(&mut self, opened: Result<OpenedNotebook, String>, cx: &mut Context<Self>) {
        match opened {
            Err(e) => {
                eprintln!("[folio] could not open notebook: {e}");
                self.sidebar_message = Some((e.clone().into(), true));
                self.page.update(cx, |p, cx| p.set_error(e, cx));
            }
            Ok(n) => {
                eprintln!(
                    "[folio] notebook opened: {} pages, tree loaded in {:.1} ms, total {:.1} ms; db: {}",
                    n.tree.len(),
                    n.tree_elapsed.as_secs_f64() * 1000.,
                    n.elapsed.as_secs_f64() * 1000.,
                    n.info.db.display()
                );
                self.notebook_name = n.info.name.clone().into();
                self.rows = rows_from(n.tree);
                self.sidebar_message =
                    if self.rows.is_empty() { Some(("No pages yet — press Ctrl+N".into(), false)) } else { None };
                self.db = Some(n.info.db.clone());
                self.reader = Some(n.reader);
                *self.writer_global.borrow_mut() = Some(n.writer.clone());
                self.page.update(cx, |p, _| p.set_writer(Some(n.writer.clone())));
                self.writer = Some(n.writer);
                self.page.update(cx, |p, cx| p.set_empty("Select a page", cx));
                if self.open_largest {
                    match n.largest_page.and_then(|id| self.rows.iter().position(|r| r.id == id)) {
                        Some(ix) => {
                            self.sidebar_scroll.scroll_to_item(ix, gpui::ScrollStrategy::Center);
                            self.open_page(ix, cx);
                        }
                        None => self.page.update(cx, |p, cx| p.set_empty("No page has blocks", cx)),
                    }
                } else if !self.rows.is_empty() {
                    self.open_page(0, cx);
                }
            }
        }
        cx.notify();
    }

    // -- pages: open / tree ------------------------------------------------------------

    pub fn open_page(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.open_row(ix, None, false, cx);
    }

    fn open_page_by_id(&mut self, id: &str, block: Option<String>, edit_title: bool, cx: &mut Context<Self>) {
        match self.rows.iter().position(|r| r.id == id) {
            Some(ix) => {
                self.sidebar_scroll.scroll_to_item(ix, gpui::ScrollStrategy::Center);
                self.open_row(ix, block, edit_title, cx);
            }
            None => self.reload_tree(Some((id.to_string(), block, edit_title)), cx),
        }
    }

    fn open_row(&mut self, ix: usize, block: Option<String>, edit_title: bool, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(ix) else { return };
        let Some(db) = self.db.clone() else { return };
        self.selected = Some(ix);
        let id = row.id.clone();
        let (title, emoji) = (row.title.clone(), row.emoji.clone());
        let page_id = id.clone();
        self.page.update(cx, |p, cx| {
            p.set_loading(title, emoji, Some(page_id), cx);
            p.set_scroll_target(block);
            if edit_title {
                p.request_title_edit();
            }
        });
        let page = self.page.clone();
        let writer = self.writer.clone();
        let reader = self.reader.clone();
        // Replacing the task drops (cancels) any load still in flight.
        self.load_task = Some(cx.spawn(async move |_, cx| {
            let t0 = Instant::now();
            let result = cx.background_spawn(async move { load_page(&db, reader.as_ref(), writer.as_ref(), &id) }).await;
            let elapsed = t0.elapsed();
            page.update(cx, |p, cx| match result {
                Ok(blocks) => p.set_blocks(blocks, elapsed, cx),
                Err(e) => p.set_error(format!("Could not load this page: {e}"), cx),
            });
        }));
        cx.notify();
    }

    /// Re-read the page tree; then optionally open a page (id, block to scroll
    /// to, edit its title).
    fn reload_tree(&mut self, then_open: Option<(String, Option<String>, bool)>, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        self.op_task = Some(cx.spawn(async move |this, cx| {
            let tree = cx
                .background_spawn(async move { guarded(|| Ok(open_reader(&db)?.page_tree()?)) })
                .await;
            this.update(cx, |this, cx| {
                match tree {
                    Ok(tree) => {
                        let current = this.selected.and_then(|i| this.rows.get(i)).map(|r| r.id.clone());
                        this.rows = rows_from(tree);
                        this.selected = current.and_then(|id| this.rows.iter().position(|r| r.id == id));
                        this.sidebar_message = if this.rows.is_empty() {
                            Some(("No pages yet — press Ctrl+N".into(), false))
                        } else {
                            None
                        };
                        if let Some((id, block, edit)) = then_open {
                            this.open_page_by_id(&id, block, edit, cx);
                        }
                    }
                    Err(e) => this.sidebar_message = Some((format!("Could not read the page list: {e}").into(), true)),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    // -- pages: create / trash ---------------------------------------------------------

    pub(crate) fn new_page(&mut self, parent: Option<String>, cx: &mut Context<Self>) {
        let Some(writer) = self.writer.clone() else { return };
        let rx = writer.create_page(parent.as_deref(), "");
        self.op_task = Some(cx.spawn(async move |this, cx| {
            let reply = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update(cx, |this, cx| match reply {
                Ok(Ok(meta)) => this.reload_tree(Some((meta.id, None, true)), cx),
                Ok(Err(e)) => this.sidebar_message = Some((format!("Could not create the page: {e}").into(), true)),
                Err(_) => this.sidebar_message = Some(("Could not create the page: timed out".into(), true)),
            })
            .ok();
        }));
    }

    pub(crate) fn ask_trash(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.writer.is_none() || ix >= self.rows.len() {
            return;
        }
        self.confirm_trash = Some(ix);
        window.focus(&self.confirm_focus, cx);
        cx.notify();
    }

    fn cancel_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.confirm_trash.take().is_some() {
            window.focus(&self.sidebar_focus, cx);
            cx.notify();
        }
    }

    fn do_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.confirm_trash.take() else { return };
        window.focus(&self.sidebar_focus, cx);
        let (Some(writer), Some(row)) = (self.writer.clone(), self.rows.get(ix)) else { return };
        let id = row.id.clone();
        let rx = writer.trash_page(&id);
        self.op_task = Some(cx.spawn(async move |this, cx| {
            let reply = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update(cx, |this, cx| match reply {
                Ok(Ok(ids)) => {
                    let open_gone = this.page.read(cx).page_id().is_some_and(|p| ids.iter().any(|i| i == p));
                    if open_gone {
                        this.selected = None;
                        this.page.update(cx, |p, cx| {
                            p.set_loading("".into(), None, None, cx);
                            p.set_empty("Select a page", cx);
                        });
                    }
                    this.reload_tree(None, cx);
                }
                Ok(Err(e)) => this.sidebar_message = Some((format!("Could not move to trash: {e}").into(), true)),
                Err(_) => this.sidebar_message = Some(("Could not move to trash: timed out".into(), true)),
            })
            .ok();
        }));
        cx.notify();
    }

    // -- search --------------------------------------------------------------------------

    pub(crate) fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.is_some() {
            return;
        }
        let Some(db) = self.db.clone() else { return };
        let titles = self.rows.iter().map(|r| (r.id.clone(), r.display_title().to_string())).collect();
        let view = cx.new(|cx| SearchView::new(db, titles, window, cx));
        cx.subscribe_in(&view, window, |this, _, ev: &SearchEvent, window, cx| match ev {
            SearchEvent::Close => this.close_search(window, cx),
            SearchEvent::Open { page_id, block_id } => {
                this.close_search(window, cx);
                this.open_page_by_id(page_id, block_id.clone(), false, cx);
            }
        })
        .detach();
        self.search = Some(view);
        cx.notify();
    }

    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.take().is_some() {
            self.page.update(cx, |p, cx| p.focus(window, cx));
            cx.notify();
        }
    }

    // -- sidebar keyboard -------------------------------------------------------------------

    fn sidebar_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let cur = self.selected.map(|s| s as isize).unwrap_or(-1);
        let next = (cur + delta).clamp(0, self.rows.len() as isize - 1) as usize;
        self.selected = Some(next);
        self.sidebar_scroll.scroll_to_item(next, gpui::ScrollStrategy::Nearest);
        cx.notify();
    }

    // -- rendering -------------------------------------------------------------------------------

    fn render_status(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let page = self.page.read(cx);
        let mut parts: Vec<String> = Vec::new();
        if matches!(page.state, PageState::Ready) {
            let n = page.block_count();
            let shown = page.visible_count();
            if shown == n {
                parts.push(format!("{n} blocks"));
            } else {
                parts.push(format!("{n} blocks ({shown} shown)"));
            }
            if let Some(t) = &page.timings {
                parts.push(format!("load {:.0} ms", t.load.as_secs_f64() * 1000.));
                if let Some(ff) = t.first_frame {
                    parts.push(format!("first frame {:.0} ms", ff.as_secs_f64() * 1000.));
                }
            }
        }
        if let Some(s) = self.perf.borrow().stats().filter(|s| s.scrolling) {
            parts.push(format!(
                "{:.0} fps · frame cpu {:.1} ms avg / {:.1} max",
                s.fps, s.avg_cpu_ms, s.max_cpu_ms
            ));
        }
        let (save_text, save_color) = match (&self.writer, &self.save_state) {
            (None, _) => ("not saved (in-memory page)".to_string(), theme.text_faint),
            (_, SaveState::Saved) => ("Saved".to_string(), theme.text_faint),
            (_, SaveState::Saving) => ("Saving…".to_string(), theme.text_muted),
            (_, SaveState::Unsaved(n)) => (format!("Unsaved ({n})"), theme.text_muted),
            (_, SaveState::Error(e)) => (format!("Save failed: {e}"), theme.error),
        };
        div()
            .h(px(26.))
            .flex_shrink_0()
            .px(px(14.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .border_t_1()
            .border_color(theme.border)
            .text_size(theme.small_size)
            .text_color(theme.text_faint)
            .child(div().min_w_0().truncate().text_color(save_color).child(save_text))
            .child(div().flex_shrink_0().child(parts.join("  ·  ")))
    }

    fn render_confirm(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let ix = self.confirm_trash?;
        let row = self.rows.get(ix)?;
        let theme = cx.global::<Theme>();
        let title = row.display_title();
        let button = |label: &'static str, primary: bool| {
            div()
                .px(px(14.))
                .py(px(6.))
                .rounded(theme.radius_small)
                .cursor_pointer()
                .border_1()
                .border_color(if primary { theme.error } else { theme.border })
                .text_color(if primary { theme.error } else { theme.text })
                .hover(|s| s.bg(theme.sidebar_hover))
                .child(label)
        };
        Some(
            div()
                .absolute()
                .size_full()
                .bg(theme.backdrop)
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.cancel_trash(window, cx)))
                .child(
                    div()
                        .key_context(CONFIRM_CONTEXT)
                        .track_focus(&self.confirm_focus)
                        .on_action(cx.listener(|this, _: &ConfirmTrash, window, cx| this.do_trash(window, cx)))
                        .on_action(cx.listener(|this, _: &CancelTrash, window, cx| this.cancel_trash(window, cx)))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .w(px(420.))
                        .p(px(20.))
                        .flex()
                        .flex_col()
                        .gap(px(14.))
                        .rounded(theme.radius)
                        .bg(theme.overlay_bg)
                        .border_1()
                        .border_color(theme.border)
                        .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Move to trash?"))
                        .child(
                            div()
                                .text_color(theme.text_muted)
                                .child(format!("“{title}” and its subpages will be moved to the trash.")),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap(px(10.))
                                .child(button("Cancel", false).id("trash-cancel").on_click(cx.listener(
                                    |this, _, window, cx| this.cancel_trash(window, cx),
                                )))
                                .child(button("Move to trash", true).id("trash-ok").on_click(cx.listener(
                                    |this, _, window, cx| this.do_trash(window, cx),
                                ))),
                        ),
                )
                .into_any_element(),
        )
    }
}

impl Render for FolioApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.perf.borrow_mut().begin_frame();
        let perf = self.perf.clone();
        let confirm = self.render_confirm(cx);
        let theme = cx.global::<Theme>();
        div()
            .key_context(ROOT_CONTEXT)
            .on_action(cx.listener(|this, _: &NewPage, _, cx| this.new_page(None, cx)))
            .on_action(cx.listener(|this, _: &OpenSearch, window, cx| this.open_search(window, cx)))
            .size_full()
            .relative()
            .flex()
            .flex_row()
            .bg(theme.bg)
            .text_color(theme.text)
            .font_family(theme.sans.clone())
            .text_size(theme.body_size)
            .line_height(theme.body_line_height())
            .child(self.render_sidebar(cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(self.page.clone())
                    .child(self.render_status(cx)),
            )
            .children(self.search.clone())
            .children(confirm)
            // Painted last: marks the end of the frame's CPU work.
            .child(
                canvas(|_, _, _| (), move |_, _, _, _| perf.borrow_mut().end_frame())
                    .absolute()
                    .size_0(),
            )
    }
}

impl FolioApp {
    pub(crate) fn on_sidebar_actions(&mut self) {}
}

pub(crate) fn sidebar_action_handlers(
    el: gpui::Div,
    cx: &Context<FolioApp>,
) -> gpui::Div {
    el.on_action(cx.listener(|this, _: &SidebarUp, _, cx| this.sidebar_step(-1, cx)))
        .on_action(cx.listener(|this, _: &SidebarDown, _, cx| this.sidebar_step(1, cx)))
        .on_action(cx.listener(|this, _: &SidebarOpen, _, cx| {
            if let Some(ix) = this.selected {
                this.open_page(ix, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &TrashSelected, window, cx| {
            if let Some(ix) = this.selected {
                this.ask_trash(ix, window, cx);
            }
        }))
}
