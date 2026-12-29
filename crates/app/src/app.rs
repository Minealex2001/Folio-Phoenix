//! Root view: window frame (sidebar, tabs, toolbar, page, panel, status bar),
//! overlays (search, menus, trash confirmation), and everything that talks to
//! the store. The frame itself is built in `chrome.rs`.
//!
//! Reading happens on the background executor through short-lived read
//! connections; every change goes through the single writer thread
//! (`writer.rs`). Nothing here blocks on the disk except at quit and when
//! switching notebooks (the old writer is drained first).

use std::cell::RefCell;
use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use web_time::{Duration, Instant};

use folio_core::PageTreeEntry;
use folio_store::Store;
use folio_ui::motion::Presence;
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{
    App, Context, Entity, FocusHandle, Global, KeyBinding, Pixels, Point, SharedString, Task,
    UniformListScrollHandle, Window, actions, point, px,
};

use crate::history_view::{HistoryEvent, HistoryPanel, PreviewView};
use crate::links_view::{LinksEvent, LinksPanel};
use crate::model::{DocBlock, prepare_blocks};
use crate::opener::{OpenedNotebook, Source, Startup, open_reader};
use crate::page::{PageEvent, PageView};
use crate::perf::Perf;
use crate::prefs::{self, PrefsGlobal, Settings};
use crate::screens::Screens;
use crate::search::{SearchEvent, SearchView};
use crate::stress::stress_blocks;
use crate::tabs::{Closed, Tabs};
use crate::toasts::Toasts;
use crate::trash_view::TrashView;
use crate::tree;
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
        CancelTrash,
        CloseTab,
        NextTab,
        PrevTab, ToggleQuill,
        ToggleZen,
        NavBack,
        NavForward
    ]
);

/// `--bench-open`: how many times the synthetic page is opened.
const BENCH_ROUNDS: u32 = 3;

pub const ROOT_CONTEXT: &str = "FolioRoot";
pub const SIDEBAR_CONTEXT: &str = "FolioSidebar";
pub const CONFIRM_CONTEXT: &str = "FolioConfirm";
/// Key of the notebook's kv area that remembers whether the side panel is open.
const PANEL_KEY: &str = "ui.side_panel_open";

pub fn bind_keys(cx: &mut App) {
    crate::tasks::bind_keys(cx);
    cx.bind_keys([
        // (the ones a person can change are in keymap.rs)
        KeyBinding::new(crate::keys::cmd!("p"), OpenSearch, Some(ROOT_CONTEXT)),
        KeyBinding::new("delete", TrashSelected, Some(SIDEBAR_CONTEXT)),
        KeyBinding::new("up", SidebarUp, Some(SIDEBAR_CONTEXT)),
        KeyBinding::new("down", SidebarDown, Some(SIDEBAR_CONTEXT)),
        KeyBinding::new("enter", SidebarOpen, Some(SIDEBAR_CONTEXT)),
        KeyBinding::new("enter", ConfirmTrash, Some(CONFIRM_CONTEXT)),
        KeyBinding::new("escape", CancelTrash, Some(CONFIRM_CONTEXT)),
    ]);
    crate::app_menu::bind_keys(cx);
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
                crate::diag::error("writer: did not finish in time on close (there may be unsaved changes)", &[("wait_s", 15.into()), ("ms", crate::diag::since(t0))]);
            }
        }
    }
}

pub struct SidebarRow {
    pub id: String,
    /// As stored (may be empty; the UI shows "Sin título").
    pub title: SharedString,
    pub emoji: Option<SharedString>,
    pub depth: u32,
    /// A folder (`isFolder` in the page's meta): it only holds pages, a click opens or closes it.
    pub folder: bool,
    /// «Ancho completo» (`fullWidth`): the page opens at its width without waiting for its meta.
    pub full_width: bool,
    /// A section of the notebook (`isSection`, `folio_store::sections`): a header in the tree whose children
    /// are its pages. Its `folder` is set too, so everything that treats folders as «no editor, opens in the
    /// tree» treats it the same way.
    pub section: bool,
}

impl SidebarRow {
    pub fn display_title(&self) -> SharedString {
        if self.title.trim().is_empty() { folio_i18n::tr!("common-untitled").into() } else { self.title.clone() }
    }
}

fn rows_from(tree: Vec<PageTreeEntry>) -> Vec<SidebarRow> {
    let flag = |e: &PageTreeEntry, k: &str| e.meta.extra.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
    let rows: Vec<SidebarRow> = tree
        .into_iter()
        .map(|e| {
            let section = e.depth == 0 && flag(&e, "isSection");
            SidebarRow {
                folder: section || flag(&e, "isFolder"),
                full_width: flag(&e, "fullWidth"),
                section,
                id: e.meta.id,
                title: e.meta.title.into(),
                emoji: e.meta.emoji.filter(|s| !s.trim().is_empty()).map(Into::into),
                depth: e.depth,
            }
        })
        .collect();
    // Pages left at the top outside any section (restored from the trash…) come before the sections.
    let order = tree::loose_first(&rows.iter().map(|r| r.depth).collect::<Vec<_>>(), |ix| rows[ix].section);
    let mut slots: Vec<Option<SidebarRow>> = rows.into_iter().map(Some).collect();
    order.into_iter().filter_map(|ix| slots[ix].take()).collect()
}

/// Where a page opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dest {
    /// Replace the page of the shown tab.
    Current,
    NewTab,
}

/// What the floating menu currently shows.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuKind {
    Notebooks,
    /// The «…» of a row of «Libretas»: its id here and in the account.
    NotebookRow { local: Option<String>, cloud: Option<folio_cloud_proto::Uuid> },
    /// «Importar» of «Libretas».
    NotebookImport,
    /// The «…» of a template (its id).
    Template(String),
    /// Of the music (`music/`).
    Music(crate::music::MusicMenu),
    /// Context menu of a tree row (page id).
    Tree(String),
    /// The «+» of the «Notas» header: a page or a folder at the root, or a section.
    TreeNew,
    /// The «…» (or right click) of a section's header (its page id).
    Section(String),
    BlockType,
    /// The «⋯» over the page: undo, redo, its panels.
    PageMore,
}

/// A tree reload that ends by opening a page.
pub(crate) struct OpenAfter {
    pub(crate) id: String,
    pub(crate) dest: Dest,
    pub(crate) block: Option<String>,
    pub(crate) edit_title: bool,
}

pub struct FolioApp {
    pub(crate) page: Entity<PageView>,
    /// Home and Tasks screens and what the main area shows (see `screens.rs`).
    pub(crate) screens: Screens,
    /// Meetings: hub, meeting page, recording session and floating window (`meetings_glue.rs`).
    pub(crate) meet: crate::meetings_glue::Meet,
    /// Quill: the hub and its views (`quill/`).
    pub(crate) quill: crate::quill::Quill,
    /// Folio Cloud: the account, its sync engine and their state (`cloud/`).
    pub(crate) cloud: gpui::Entity<crate::cloud::Cloud>,
    pub(crate) cloud_ui: crate::cloud::ui::CloudUi,
    /// Backups on a server or a NAS.
    pub(crate) far: crate::far::Far,
    /// Meetings from the calendar: notices, prepared notes, the end-of-event question (`cal_meet.rs`).
    pub(crate) calmeet: crate::cal_meet::CalMeet,
    pub(crate) calls: crate::call_detect::Calls,
    pub(crate) db: Option<PathBuf>,
    pub(crate) history: Entity<HistoryPanel>,
    /// The "Enlaces" tab of the right panel (see `links_view.rs`).
    pub(crate) links: Entity<LinksPanel>,
    /// Bringing a version from the cloud.
    pub(crate) tpl: crate::templates::TplUi,
    pub(crate) connect: gpui::Entity<crate::links::Links>,
    pub(crate) link_panel: Option<(gpui::Entity<crate::links::board::LinkPanel>, gpui::Subscription)>,
    pub(crate) version_task: Option<gpui::Task<()>>,
    pub(crate) preview: Option<Entity<PreviewView>>,
    pub(crate) preview_sub: Option<gpui::Subscription>,
    pub(crate) trash_view: Option<Entity<TrashView>>,
    pub(crate) trash_sub: Option<gpui::Subscription>,
    pub(crate) trash_count: usize,
    pub(crate) toasts: Toasts,
    /// Which tab of the right panel shows (0 outline, 1 history) and a counter to replay its entrance.
    pub(crate) panel_tab: usize,
    pub(crate) panel_tab_epoch: usize,
    /// Run once after the next successful tree reload.
    pub(crate) after_tree: Vec<Box<dyn FnOnce(&mut FolioApp, &mut Context<FolioApp>)>>,
    pub(crate) screen_task: Option<Task<()>>,
    pub(crate) count_task: Option<Task<()>>,
    /// Long-lived read connection for loading pages (background thread only).
    pub(crate) reader: Option<Arc<Mutex<Store>>>,
    pub(crate) writer: Option<WriterHandle>,
    pub(crate) writer_global: Rc<RefCell<Option<WriterHandle>>>,
    pub(crate) notebook_name: SharedString,
    pub(crate) notebook_id: Option<String>,
    /// The `--data-dir` the app was started with (None: the default folder).
    pub(crate) data_dir: Option<PathBuf>,
    pub(crate) rows: Vec<SidebarRow>,
    /// Nesting level of every row (for the tree maths).
    pub(crate) depths: Vec<u32>,
    /// Rows whose children are shown, except for sections: a section starts open, and being here means it
    /// is folded (one remembered set for both, `tree_state.rs`). Open or fold rows with `expand_id` and
    /// `toggle_row`, read with `row_expanded`.
    pub(crate) expanded: HashSet<String>,
    /// What the notebook has stored as open rows (`tree_state.rs`); `None` while no notebook's tree is
    /// tracked (nothing is written then).
    pub(crate) expanded_stored: Option<Vec<String>>,
    /// Rows currently shown in the sidebar (indices into `rows`).
    pub(crate) visible: Vec<usize>,
    /// The lines of the sidebar's list: the visible rows plus, with sections, the hints of empty sections
    /// and «Nueva sección» (`tree::items`). Scroll positions and the fold animation count these.
    pub(crate) items: Vec<tree::Item>,
    /// The row of the open page (and the one the keyboard moves).
    pub(crate) selected: Option<usize>,
    pub(crate) sidebar_scroll: UniformListScrollHandle,
    pub(crate) sidebar_message: Option<(SharedString, bool)>,
    pub(crate) sidebar_focus: FocusHandle,
    /// Has the keys when what had them is gone (a menu, a dialog): the shortcuts and Escape still arrive.
    pub(crate) keys_focus: FocusHandle,
    /// Drag and drop, inline rename and «Mover a…» in the page tree (`tree_ui.rs`).
    pub(crate) tree_ui: crate::tree_ui::TreeUi,
    pub(crate) tabs: Tabs,
    /// Page waiting for the trash confirmation (id, title).
    pub(crate) trash_target: Option<(String, SharedString)>,
    pub(crate) trash_dialog: Presence,
    pub(crate) confirm_focus: FocusHandle,
    pub(crate) search: Option<Entity<SearchView>>,
    pub(crate) search_presence: Presence,
    pub(crate) menu: Presence,
    pub(crate) menu_kind: Option<MenuKind>,
    pub(crate) menu_at: Point<Pixels>,
    /// The block that was being edited when the block-type menu opened.
    pub(crate) menu_block: Option<u64>,
    /// The «≡» menu of the title bar and the last state shown in the macOS menu bar (`app_menu.rs`).
    pub(crate) app_menu: crate::app_menu::AppMenu,
    pub(crate) panel: Presence,
    /// The panel closed itself because the window is narrow (it reopens when wide again).
    pub(crate) panel_auto_closed: bool,
    /// Whether the window was too narrow for the side panel, the last time it was drawn.
    pub(crate) was_narrow: Option<bool>,
    pub(crate) phone: crate::phone::Phone,
    /// The edge of a side column being dragged (`side_resize.rs`).
    pub(crate) resize: Option<crate::side_resize::Resize>,
    pub(crate) current_heading: Option<usize>,
    pub(crate) settings: Settings,
    pub(crate) settings_dir: Option<PathBuf>,
    /// Locking, the unlock screen, Ajustes, the password dialogs and the create flow.
    pub(crate) sec: crate::lock_app::Security,
    /// Backups, restore and the notebook trash (`backups.rs`).
    pub(crate) bk: crate::backups::BackupState,
    /// The import/export dialog (`impex_glue.rs`).
    pub(crate) impex: crate::impex_glue::Impex,
    /// Updates: the updater, checks, downloads, applying (`updates.rs`).
    pub(crate) upd: crate::updates::UpdateGlue,
    /// The crash report offered on this start, while its dialog is up (`crash_ui.rs`).
    pub(crate) crash: Option<(Entity<crate::crash_ui::CrashDialog>, gpui::Subscription)>,
    /// What a browser cannot do, being said (`desktop_only.rs`).
    pub(crate) desktop_only: Option<crate::desktop_only::Open>,
    pub(crate) save_state: SaveState,
    pub(crate) perf: Rc<RefCell<Perf>>,
    /// Stress mode: nothing is stored.
    pub(crate) in_memory: bool,
    bench_round: u32,
    bench_blocks: usize,
    _startup_task: Option<Task<()>>,
    pub(crate) load_task: Option<Task<()>>,
    pub(crate) op_task: Option<Task<()>>,
    /// Pending (debounced) push of the page list to the page view, for `@` mentions.
    dir_task: Option<Task<()>>,
    _status_task: Option<Task<()>>,
    /// Back and forward through the pages and screens shown (`nav_history.rs`).
    pub(crate) nav: crate::nav_history::NavHistory,
    /// A visit is waiting to be noted (once the current change has settled).
    nav_pending: bool,
    /// The page and block the last link to a block landed on (back and forward come back to the block).
    nav_block: Option<(String, String)>,
    /// Modo zen: only the page, full screen (never kept across restarts).
    pub(crate) zen: Option<Zen>,
    /// Cut, copy and paste with the right button or a finger (`text_menu.rs`).
    pub(crate) text_menu: Entity<crate::text_menu::TextMenu>,
    /// Last time the mouse moved in zen: the exit button shows for a moment after it.
    pub(crate) zen_moved: Option<Instant>,
    /// The pointer is over the exit button (it does not fade then).
    pub(crate) zen_hover: bool,
    zen_fade: Option<Task<()>>,
}

/// Modo zen is on.
pub(crate) struct Zen {
    /// Zen put the window in full screen (leaving zen restores it; a window already full stays so).
    made_fullscreen: bool,
}

/// How long the zen exit button stays after the mouse stops.
pub(crate) const ZEN_EXIT_SHOWN: Duration = Duration::from_secs(2);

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
    pub fn new(startup: Startup, perf: Rc<RefCell<Perf>>, settings_dir: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let page = cx.new(|cx| PageView::new(perf.clone(), cx));
        let history = cx.new(|_| HistoryPanel::new());
        cx.subscribe(&history, |this, _, ev: &HistoryEvent, cx| this.on_history_event(ev, cx)).detach();
        let links = cx.new(|_| LinksPanel::new());
        cx.subscribe(&links, |this, _, ev: &LinksEvent, cx| this.on_links_event(ev, cx)).detach();
        cx.subscribe(&page, |this, _, ev: &PageEvent, cx| match ev {
            PageEvent::Changed => {
                this.poll_save_state(cx);
                cx.notify();
            }
            PageEvent::OpenPage { page_id } => this.go_to(page_id, Dest::Current, None, false, cx),
            PageEvent::OpenPageInNewTab { page_id } => this.go_to(page_id, Dest::NewTab, None, false, cx),
            PageEvent::OpenBlock { page_id, block, new_tab } => {
                this.go_to(page_id, if *new_tab { Dest::NewTab } else { Dest::Current }, Some(block.clone()), false, cx)
            }
            PageEvent::PageCreated => this.reload_tree(None, cx),
            PageEvent::LinkBoard { block } => this.link_open(block.clone(), cx),
            PageEvent::MoveTask { block, title } => {
                if let Some(page) = this.page.read(cx).page_id.clone() {
                    this.open_move_task(page, block.clone(), title.clone(), cx);
                }
            }
            PageEvent::ChildCreated { page_id } => {
                this.reload_tree(Some(OpenAfter { id: page_id.clone(), dest: Dest::Current, block: None, edit_title: true }), cx);
            }
            // the icon or a header field was stored: tree rows and tabs pick up the new icon
            PageEvent::MetaChanged { .. } => this.reload_tree(None, cx),
            PageEvent::Notice { message, error, open } => {
                let tone = if *error { folio_ui::overlays::ToastTone::Danger } else { folio_ui::overlays::ToastTone::Neutral };
                let action = open.clone().map(|id| {
                    let f: crate::toasts::ToastFn = std::rc::Rc::new(move |this: &mut FolioApp, cx: &mut Context<FolioApp>| this.go_to(&id, Dest::Current, None, false, cx));
                    (folio_i18n::tr_static!("common-open"), f)
                });
                this.toast(message.clone(), tone, action, cx);
            }
            // an edit was tried on a locked page: say so, and offer to unlock it
            PageEvent::Locked if this.page.read(cx).is_reader() => this.toast_info(folio_i18n::tr!("cloud-share-read-only"), cx),
            PageEvent::Caret => this.cloud_here(cx),
            PageEvent::Comment { block, quote } => this.talk_open(None, Some((block.clone(), quote.clone())), cx),
            PageEvent::Published => this.publish_page_open(cx),
            PageEvent::Locked => {
                let unlock: crate::toasts::ToastFn = Rc::new(|this: &mut FolioApp, cx: &mut Context<FolioApp>| {
                    this.page.update(cx, |p, cx| p.set_locked(false, cx));
                });
                this.toast(folio_i18n::tr!("shell-app-page-locked"), folio_ui::overlays::ToastTone::Neutral, Some((folio_i18n::tr_static!("shell-app-unlock"), unlock)), cx);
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
                    let old = row.title.to_string();
                    row.title = title.clone().into();
                    // a meeting named like its page follows it
                    this.meet_page_retitled(page_id, &old, title, cx);
                }
                this.push_directory(cx);
                let untitled = folio_i18n::tr!("common-untitled");
                let shown = if title.trim().is_empty() { untitled.as_str() } else { title.as_str() };
                this.tabs.rename(page_id, shown);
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
        let settings = cx.try_global::<PrefsGlobal>().map(|g| g.0.clone()).unwrap_or_default();
        let screens = Screens::new(cx, settings.week_start);
        let connect = crate::links::Links::new(cx);
        cx.subscribe(&connect, |this: &mut Self, _, ev: &crate::links::LinksEvent, cx| this.on_links(ev, cx)).detach();
        crate::meeting_prefs::init(settings_dir.clone(), cx);
        crate::quill::prefs::init(settings_dir.clone(), cx);
        crate::notebook_prefs::init(&settings, &crate::meeting_prefs::get(cx), &crate::quill::prefs::get(cx));
        let quill = crate::quill::Quill::new(cx);
        crate::quill::inline_view::install(&quill.hub, cx);
        crate::notified::init(settings_dir.as_deref(), crate::clock::Clock::now().now_ms);
        let meet = crate::meetings_glue::Meet::new(page.clone(), cx);
        let upd = crate::updates::UpdateGlue::new(settings_dir.as_deref());
        let data = startup.data_dir.clone().or_else(|| crate::paths::data_dir().ok()).unwrap_or_default();
        crate::music::start(data.clone(), cx.weak_entity(), cx);
        let cloud = cx.new(|cx| crate::cloud::Cloud::new(data, cx));
        cx.subscribe(&cloud, |this, _, ev, cx| this.on_cloud_event(ev, cx)).detach();
        #[cfg(debug_assertions)]
        cx.spawn(async |this, cx| this.update(cx, |app, cx| app.cloud_test_remote(cx)).ok()).detach();
        let mut this = Self {
            quill,
            cloud,
            cloud_ui: Default::default(),
            far: crate::far::Far::load(settings_dir.as_deref()),
            screens,
            meet,
            page,
            history,
            links,
            version_task: None,
            tpl: Default::default(),
            connect: connect.clone(),
            link_panel: None,
            preview: None,
            preview_sub: None,
            trash_view: None,
            trash_sub: None,
            trash_count: 0,
            toasts: Toasts::default(),
            panel_tab: 0,
            panel_tab_epoch: 0,
            after_tree: Vec::new(),
            screen_task: None,
            count_task: None,
            db: None,
            reader: None,
            writer: None,
            writer_global,
            notebook_name: SharedString::default(),
            notebook_id: None,
            data_dir: startup.data_dir.clone(),
            rows: Vec::new(),
            depths: Vec::new(),
            expanded: HashSet::new(),
            expanded_stored: None,
            visible: Vec::new(),
            items: Vec::new(),
            selected: None,
            sidebar_scroll: UniformListScrollHandle::new(),
            sidebar_message: None,
            sidebar_focus: cx.focus_handle(),
            keys_focus: cx.focus_handle(),
            tree_ui: Default::default(),
            tabs: Tabs::new(),
            trash_target: None,
            trash_dialog: Presence::new(false),
            confirm_focus: cx.focus_handle(),
            search: None,
            search_presence: Presence::new(false),
            menu: Presence::new(false),
            menu_kind: None,
            menu_at: point(px(0.), px(0.)),
            menu_block: None,
            app_menu: crate::app_menu::AppMenu::new(),
            panel: Presence::new(true),
            panel_auto_closed: false,
            was_narrow: None,
            phone: crate::phone::Phone::new(),
            resize: None,
            current_heading: None,
            settings,
            settings_dir,
            sec: crate::lock_app::Security::new(),
            calmeet: Default::default(),
            calls: Default::default(),
            bk: Default::default(),
            impex: Default::default(),
            upd,
            crash: None,
            desktop_only: None,
            save_state: SaveState::Saved,
            perf,
            in_memory: false,
            bench_round: 0,
            bench_blocks: 0,
            _startup_task: None,
            load_task: None,
            op_task: None,
            dir_task: None,
            _status_task: None,
            nav: Default::default(),
            nav_pending: false,
            nav_block: None,
            zen: None,
            text_menu: crate::text_menu::TextMenu::new(cx),
            zen_moved: None,
            zen_hover: false,
            zen_fade: None,
        };
        match startup.source {
            Source::Stress(n) => this.start_stress(n, cx),
            _ => this.start_notebook(startup, cx),
        }
        this.update_started(cx);
        this.quill_subscribe(cx);
        this.offer_crash_report(cx);
        this.offer_relocate(cx);
        #[cfg(debug_assertions)]
        this.cloud_start_dialog(cx);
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

    /// A panic ended the previous run: with «Informes de fallo» on, show its report once. Either way it is
    /// marked as seen, so it is never offered twice (it stays in Ajustes › General).
    fn offer_crash_report(&mut self, cx: &mut Context<Self>) {
        let Some(report) = crate::crash::take_offer() else { return };
        if let Some(d) = crate::crash::data_dir() {
            crate::crash::mark_seen(&d, &report.id);
        }
        if !self.settings.crash_reports {
            crate::diag::info("crash: report saved without offering", &[("report", crate::diag::text(&report.id))]);
            return;
        }
        crate::diag::info("crash: report offered", &[("report", crate::diag::text(&report.id))]);
        self.show_crash_report(report, false, cx);
    }

    /// Errors written during this run (Folio kept going): with «Informes de fallo» on, a toast whose
    /// «Ver informe» opens the report. Each one is marked as seen, so the next start never offers it again.
    fn crash_tick(&mut self, cx: &mut Context<Self>) {
        let live = crate::crash::take_live();
        let Some(last) = live.last().cloned() else { return };
        if let Some(d) = crate::crash::data_dir() {
            for r in &live {
                crate::crash::mark_seen(&d, &r.id);
            }
        }
        if !self.settings.crash_reports {
            crate::diag::info(
                "crash: error report saved without offering (crash reports off)",
                &[("count", live.len().into()), ("report", crate::diag::text(&last.id))],
            );
            return;
        }
        crate::diag::info("crash: error report offered", &[("count", live.len().into()), ("report", crate::diag::text(&last.id))]);
        let message = folio_i18n::tr!("shell-app-errors-notice", count = live.len());
        let open: crate::toasts::ToastFn = std::rc::Rc::new(move |this: &mut FolioApp, cx: &mut Context<FolioApp>| {
            this.show_crash_report(last.clone(), true, cx);
        });
        self.toast(message, folio_ui::overlays::ToastTone::Danger, Some((folio_i18n::tr_static!("shell-app-view-report"), open)), cx);
    }

    /// The report dialog (`live`: Folio is still running, as opposed to the start after a crash).
    pub(crate) fn show_crash_report(&mut self, report: crate::crash::Report, live: bool, cx: &mut Context<Self>) {
        let view = cx.new(|cx| crate::crash_ui::CrashDialog::new(report, live, cx));
        let sub = cx.subscribe(&view, |this, _, ev: &crate::crash_ui::CrashEvent, cx| match ev {
            crate::crash_ui::CrashEvent::Closed => {
                this.crash = None;
                cx.notify();
            }
        });
        self.crash = Some((view, sub));
        cx.notify();
    }

    /// Runs every 120 ms. It never repaints by itself: it only asks for a frame
    /// when something shown by the chrome actually changed.
    fn tick(&mut self, cx: &mut Context<Self>) {
        self.poll_save_state(cx);
        self.history_tick(cx);
        self.security_tick(cx);
        self.links_tick(cx);
        self.backup_tick(cx);
        self.deep_link_tick(cx);
        self.update_tick(cx);
        self.crash_tick(cx);
        self.quill_tick(cx);
        self.publish_tick(cx);
        self.voices_settings_tick(cx);
        if self.page.update(cx, |p, _| p.refresh_stats()) {
            cx.notify();
        }
        if self.panel.is_open() {
            let cur = self.page.read(cx).current_heading();
            if cur != self.current_heading {
                self.current_heading = cur;
                cx.notify();
            }
        }
        if self.perf.borrow().burst_ended() {
            cx.notify(); // a frame is what reports the finished scroll burst
        }
    }

    fn poll_save_state(&mut self, cx: &mut Context<Self>) {
        let Some(w) = &self.writer else { return };
        let synced = w.take_synced();
        let st = w.state();
        if st != self.save_state {
            if st == SaveState::Saved {
                self.screens_dirty(cx);
                let who = self.cloud.read(cx).called();
                crate::database::around::saved(who, cx);
                self.links.update(cx, |l, _| l.mark_dirty());
                self.publish_changed();
            }
            self.save_state = st;
            cx.notify();
        }
        if !synced.is_empty() {
            self.cloud_apply(crate::cloud::live::Pending { pages: synced, ..Default::default() }, cx);
        }
    }

    // -- startup ---------------------------------------------------------------------

    fn start_stress(&mut self, n: usize, cx: &mut Context<Self>) {
        self.bench_blocks = n;
        self.in_memory = true;
        self.notebook_name = "Prueba de carga (en memoria)".into();
        self.rows = vec![SidebarRow {
            id: "stress".into(),
            title: format!("Página sintética · {n} bloques").into(),
            emoji: Some("🧪".into()),
            depth: 0,
            folder: false,
            full_width: false,
            section: false,
        }];
        self.rows_changed();
        self.selected = Some(0);
        let title: SharedString = format!("Prueba de carga — {n} bloques").into();
        self.tabs.clear();
        self.tabs.open_new("stress", &title);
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

    pub(crate) fn start_notebook(&mut self, startup: Startup, cx: &mut Context<Self>) {
        // Opening a notebook (unlocking this one, or another) ends the locked calendar's snapshot.
        self.drop_snapshot(cx);
        self.sidebar_message = Some((folio_i18n::tr!("shell-app-opening").into(), false));
        self.page.update(cx, |p, cx| p.set_empty(folio_i18n::tr!("shell-app-opening"), cx));
        self.rescue_opening(&startup.source);
        self._startup_task = Some(cx.spawn(async move |this, cx| {
            // An encrypted notebook comes back as a "needs password" outcome (the unlock screen), never as a failure.
            let opened = cx.background_spawn(async move { crate::lock::open_guarded(&startup) }).await;
            this.update(cx, |this, cx| this.notebook_open_result(opened, cx)).ok();
        }));
    }

    pub(crate) fn notebook_opened(&mut self, opened: Result<OpenedNotebook, String>, cx: &mut Context<Self>) {
        match opened {
            Err(e) => {
                crate::diag::error("notebook: could not open (the user sees it in the sidebar)", &[("error", crate::diag::text(&e))]);
                self.sidebar_message = Some((e.clone().into(), true));
                self.bk.open_error = Some(e.clone());
                self.page.update(cx, |p, cx| p.set_error(e, cx));
            }
            Ok(n) => {
                crate::diag::info("notebook: open timings", &[("pages", n.tree.len().into()), ("tree_ms", n.tree_elapsed.into()), ("total_ms", n.elapsed.into()), ("since_start_ms", crate::since_start()), ("db", n.info.db.as_path().into())]);
                self.notebook_name = n.info.name.clone().into();
                self.notebook_id = Some(n.info.id.clone());
                crate::deep_link::set_notebook(self.notebook_id.clone());
                if self.settings_dir.is_none() {
                    self.settings_dir = Some(n.data_dir.clone());
                }
                // Remote pictures are cached next to the notebooks, never inside one.
                let cache = crate::attach::remote_cache(&n.data_dir);
                crate::attach::remember_remote(&n.data_dir, !crate::keys::is_encrypted(&n.info.db));
                let auto = self.settings.remote_images;
                self.page.update(cx, |p, cx| p.set_remote(auto, Some(cache), cx));
                self.rows = rows_from(n.tree);
                // The rows left open last time (pages gone since are dropped by `rows_changed`).
                self.expanded = n.expanded.iter().cloned().collect();
                self.expanded_stored = Some(n.expanded.clone());
                self.rows_changed();
                crate::icon_pic::clear(cx);
                crate::capture_into::opened(n.tasks_into, n.writer.clone(), cx);
                self.push_directory(cx);
                self.sidebar_message =
                    if self.rows.is_empty() { Some((folio_i18n::tr!("shell-app-no-pages", shortcut = crate::keymap::text("new-page")).into(), false)) } else { None };
                self.db = Some(n.info.db.clone());
                if let Ok(s) = n.reader.lock() {
                    crate::meetings_glue::set_this_device(s.actor().device);
                }
                self.notebook_prefs_opened(&n.info.db, n.notebook_prefs.as_deref(), cx);
                self.backup_notebook_opened(cx);
                self.impex_go_on(cx);
                self.history.update(cx, |h, _| h.set_context(Some(n.info.db.clone()), Some(n.writer.clone())));
                self.links.update(cx, |l, cx| l.set_context(Some(n.info.db.clone()), Some(n.writer.clone()), cx));
                self.refresh_trash_count(cx);
                self.refresh_screens(Duration::ZERO, cx);
                self.reader = Some(n.reader);
                *self.writer_global.borrow_mut() = Some(n.writer.clone());
                self.page.update(cx, |p, _| p.set_writer(Some(n.writer.clone())));
                self.writer = Some(n.writer);
                self.quill_notebook(cx);
                self.watch_health(cx);
                self.start_cal_sync(cx);
                if !self.in_memory {
                    self.cloud.update(cx, |c, cx| c.opened(n.info.db.clone(), cx));
                }
                if let Some(open) = n.panel_open {
                    self.panel = Presence::new(open);
                }
                self.page.update(cx, |p, cx| p.set_empty("", cx));
                // (only when starting with `--open-largest`)
                match n.largest_page.and_then(|id| self.rows.iter().find(|r| r.id == id)).map(|r| r.id.clone()) {
                    Some(id) => self.go_to(&id, Dest::Current, None, false, cx),
                    // A notebook opens at its Home, whether Folio starts, it is unlocked or another one was open.
                    None => self.show_main(crate::screens::MainView::Home, cx),
                }
                #[cfg(target_family = "wasm")]
                if let Some(link) = crate::web::to_copy() {
                    self.cloud_page_open(link, cx);
                }
            }
        }
        self.apply_start_view(cx);
        cx.notify();
    }

    /// Open another notebook of the data folder: the current one is written out first (and backed up
    /// afterwards, in the background, if a backup is due).
    pub(crate) fn switch_notebook(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.in_memory || self.notebook_id.as_deref() == Some(id) {
            return;
        }
        // The rest of the app can be used while something is imported or exported: it needs this notebook.
        if self.impex_holds(cx) {
            self.toast_info(folio_i18n::tr!("data-impex-wait"), cx);
            return;
        }
        self.impex_leave(cx);
        let leaving = self.backup_target();
        self.close_settings_tab(cx);
        self.close_notebook(cx);
        self.backup_on_leave(leaving, cx);
        let startup = Startup { source: Source::Notebook(id.to_string()), open_largest: false, data_dir: self.data_dir.clone() };
        self.start_notebook(startup, cx);
        cx.notify();
    }

    /// Write everything out and close the open notebook (the window is left empty).
    pub(crate) fn close_notebook(&mut self, cx: &mut Context<Self>) {
        self.cloud.update(cx, |c, _| c.release());
        // Quill lets go of the notebook (its indexer and conversation) before the writer shuts down.
        self.quill.hub.update(cx, |h, cx| h.set_notebook(None, cx));
        self.bk.prefs = None;
        self.bk.list.clear();
        self.bk.open_error = None;
        // A disconnected account waiting for «Deshacer» is forgotten now, with this notebook's writer.
        self.integrations_leave(cx);
        // Everything queued for the old notebook is durable before the new one opens.
        crate::icon_pic::clear(cx);
        if let Some(w) = self.writer_global.borrow_mut().take() {
            w.shutdown(Duration::from_secs(15));
        }
        self.leave_screens(cx);
        self.history.update(cx, |h, cx| {
            h.set_context(None, None);
            h.show_page(None, cx);
        });
        self.links.update(cx, |l, cx| {
            l.set_context(None, None, cx);
            l.show_page(None, cx);
        });
        self.trash_count = 0;
        self.expanded_stored = None;
        self.writer = None;
        self.reader = None;
        self.db = None;
        self.load_task = None;
        self.op_task = None;
        self.rows.clear();
        self.rows_changed();
        self.expanded.clear();
        self.selected = None;
        self.tabs.clear();
        self.notebook_id = None;
        self.screens_reset(cx);
        self.meet_reset(cx);
        self.page.update(cx, |p, cx| {
            p.set_writer(None);
            p.set_loading("".into(), None, None, cx);
        });
    }

    /// The data folder in use (notebook list for the switcher menu).
    pub(crate) fn data_dir_for_menu(&self) -> Option<PathBuf> {
        self.data_dir.clone().or_else(|| crate::paths::data_dir().ok())
    }

    // -- the tree ------------------------------------------------------------------------

    /// Tell the page view which pages exist (for `@` mentions and chips). Debounced: renaming a
    /// page by typing must not rebuild the list on every key. The index is built off the UI thread.
    pub(crate) fn push_directory(&mut self, cx: &mut Context<Self>) {
        let pages: Vec<(String, String, Option<String>)> =
            self.rows.iter().map(|r| (r.id.clone(), r.title.to_string(), r.emoji.as_ref().map(|e| e.to_string()))).collect();
        let sections = self.rows.iter().filter(|r| r.section).map(|r| r.id.clone()).collect();
        let page = self.page.clone();
        self.dir_task = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(Duration::from_millis(200)).await;
            let dir = cx
                .background_spawn(async move {
                    crate::mention::Directory::new(pages.into_iter().map(|(i, t, e)| crate::mention::Entry::new(i, t, e)).collect())
                })
                .await;
            let dir = Arc::new(dir);
            cx.update(|cx| crate::capture_into::directory(dir.clone(), sections, cx));
            page.update(cx, |p, cx| p.set_directory(dir, cx));
        }));
    }

    /// Recompute what depends on `rows`.
    pub(crate) fn rows_changed(&mut self) {
        // Page titles never reach the log or a crash report (diag.rs replaces them wherever they appear).
        crate::diag::forget(self.rows.iter().map(|r| r.title.as_ref()));
        self.depths = self.rows.iter().map(|r| r.depth).collect();
        // Rows that no longer exist are not open any more (and are not remembered).
        if self.expanded_stored.is_some() {
            let ids: HashSet<&str> = self.rows.iter().map(|r| r.id.as_str()).collect();
            self.expanded.retain(|id| ids.contains(id.as_str()));
        }
        let ids: HashSet<&str> = self.rows.iter().map(|r| r.id.as_str()).collect();
        self.nav.retain_pages(|id| ids.contains(id));
        self.recompute_visible();
    }

    pub(crate) fn recompute_visible(&mut self) {
        let rows = &self.rows;
        let expanded = &self.expanded;
        let open = |ix: usize| expanded.contains(&rows[ix].id) != rows[ix].section;
        self.visible = tree::visible_rows(&self.depths, open);
        self.items = tree::items(&self.depths, &self.visible, |ix| rows[ix].section, open);
        self.store_expanded();
    }

    /// The notebook has sections (`folio_store::sections`).
    pub(crate) fn has_sections(&self) -> bool {
        self.rows.iter().any(|r| r.section)
    }

    /// Open row `id` (unfold it if it is a section). Takes effect at the next `recompute_visible`.
    pub(crate) fn expand_id(&mut self, id: &str) {
        if self.rows.iter().any(|r| r.id == id && r.section) {
            self.expanded.remove(id);
        } else {
            self.expanded.insert(id.to_string());
        }
    }

    /// The indent row `ix` is drawn at: the pages of a section one level to the left of their depth (the
    /// section's header is not an indent level), everything else at its depth.
    pub(crate) fn shown_depth(&self, ix: usize) -> u32 {
        let d = self.depths.get(ix).copied().unwrap_or(0);
        let in_section = d > 0 && tree::ancestors(&self.depths, ix).first().is_some_and(|&r| self.rows[r].section);
        d - u32::from(in_section)
    }

    /// The line of the list that shows row `ix` (if it is shown).
    pub(crate) fn item_of_row(&self, ix: usize) -> Option<usize> {
        self.items.iter().position(|it| matches!(it, tree::Item::Row(v) if self.visible.get(*v) == Some(&ix)))
    }

    /// Scroll the list so that row `ix` is in sight (if it is shown).
    pub(crate) fn scroll_to_row(&self, ix: usize) {
        if let Some(i) = self.item_of_row(ix) {
            self.sidebar_scroll.scroll_to_item(i, gpui::ScrollStrategy::Nearest);
        }
    }

    /// Write the open rows to the notebook when they changed (through the writer, after the edits
    /// queued so far). Called whenever the visible rows are recomputed, so every way of opening or
    /// closing a row is covered.
    fn store_expanded(&mut self) {
        let (Some(stored), Some(w)) = (self.expanded_stored.as_mut(), self.writer.as_ref()) else { return };
        let ids: HashSet<&str> = self.rows.iter().map(|r| r.id.as_str()).collect();
        let now = crate::tree_state::prune(&self.expanded, |id| ids.contains(id));
        if now.len() == stored.len() && now.iter().zip(stored.iter()).all(|(a, b)| *a == b.as_str()) {
            return;
        }
        let bytes = crate::tree_state::encode(&now);
        *stored = now.into_iter().map(str::to_string).collect();
        // Fire and forget: losing which rows were open is harmless.
        let _ = w.run_job("filas abiertas", move |s| s.kv_set(crate::tree_state::KEY, &bytes));
    }

    pub(crate) fn row_expanded(&self, ix: usize) -> bool {
        self.expanded.contains(&self.rows[ix].id) != self.rows[ix].section
    }

    pub(crate) fn has_children(&self, ix: usize) -> bool {
        tree::has_children(&self.depths, ix)
    }

    pub(crate) fn toggle_row(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(ix) else { return };
        if !self.expanded.remove(&row.id) {
            self.expanded.insert(row.id.clone());
        }
        let before = self.items.len();
        self.recompute_visible();
        let after = self.items.len();
        self.tree_ui.fold = self.item_of_row(ix).filter(|_| before != after).map(|at| crate::tree_ui::Fold {
            at,
            count: before.abs_diff(after),
            opening: after > before,
            since: web_time::Instant::now(),
        });
        cx.notify();
    }

    /// Expand the ancestors of row `ix` so that it is shown.
    pub(crate) fn reveal_row(&mut self, ix: usize) {
        self.reveal(ix, true);
    }

    /// `reveal_row`, but a folded section may stay folded (`sections = false`: opening a page keeps the
    /// sections the user folded as they are, including on every start).
    pub(crate) fn reveal(&mut self, ix: usize, sections: bool) {
        for a in tree::ancestors(&self.depths, ix) {
            if !sections && self.rows[a].section {
                continue;
            }
            let id = self.rows[a].id.clone();
            self.expand_id(&id);
        }
        self.recompute_visible();
    }

    pub(crate) fn crumbs_for(&self, ix: usize) -> Vec<(String, SharedString)> {
        tree::ancestors(&self.depths, ix)
            .into_iter()
            .map(|a| {
                let r = &self.rows[a];
                // A section shows its icon too (it has no page header of its own).
                let title = match (&r.emoji, r.section) {
                    (Some(e), true) => folio_core::icon::named(Some(e), &r.display_title()).into(),
                    _ => r.display_title(),
                };
                (r.id.clone(), title)
            })
            .collect()
    }

    pub(crate) fn current_page_id(&self) -> Option<&str> {
        self.tabs.active().map(|t| t.page_id.as_str())
    }

    // -- pages: open / tabs ------------------------------------------------------------

    /// Open a page in the shown tab or in a new one (a page that is already open
    /// just gets its tab shown). `block`: scroll to it once loaded.
    pub fn go_to(&mut self, id: &str, dest: Dest, block: Option<String>, edit_title: bool, cx: &mut Context<Self>) {
        if let Some(ix) = self.rows.iter().position(|r| r.id == id && r.folder) {
            // A folder has no editor: it opens in the tree (search, links, the graph, the breadcrumb).
            self.show_folder(ix, cx);
            return;
        }
        let Some(ix) = self.rows.iter().position(|r| r.id == id) else {
            // (the screen stays until the page is known: back and forward never see a page that was not opened)
            self.reload_tree(Some(OpenAfter { id: id.to_string(), dest, block, edit_title }), cx);
            return;
        };
        self.show_page_view(cx);
        let title = self.rows[ix].display_title();
        let already_shown = self.current_page_id() == Some(id);
        if already_shown && block.is_none() && !edit_title {
            self.selected = Some(ix);
            cx.notify();
            return;
        }
        self.remember_scroll(cx);
        let tab = match dest {
            Dest::Current => self.tabs.open_current(id, &title),
            Dest::NewTab => self.tabs.open_new(id, &title),
        };
        // With no tab until now, `show_page_view` had no page to go to and Home stayed.
        self.show_page_view(cx);
        let scroll = if block.is_some() { None } else { self.tabs.get(tab).and_then(|t| t.scroll) };
        self.open_row(ix, block, edit_title, scroll, cx);
    }

    /// The scroll position of the shown page goes into its tab.
    fn remember_scroll(&mut self, cx: &mut Context<Self>) {
        let (id, pos) = {
            let p = self.page.read(cx);
            (p.page_id().map(str::to_string), p.scroll_state())
        };
        if id.as_deref() == self.current_page_id() {
            self.tabs.save_scroll(pos);
        }
    }

    pub(crate) fn switch_tab(&mut self, i: usize, cx: &mut Context<Self>) {
        self.show_page_view(cx);
        if self.tabs.active_index() == Some(i) || i >= self.tabs.len() {
            return;
        }
        self.remember_scroll(cx);
        self.tabs.activate(i);
        self.show_page_view(cx);
        self.show_active_tab(cx);
    }

    /// Load the page of the shown tab (its tab remembers where it was scrolled).
    pub(crate) fn show_active_tab(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.active().cloned() else { return };
        match self.rows.iter().position(|r| r.id == tab.page_id) {
            Some(ix) => self.open_row(ix, None, false, tab.scroll, cx),
            None => {
                // The page is gone (trashed elsewhere): its tab goes too.
                let i = self.tabs.active_index().unwrap_or(0);
                self.close_tab(i, cx);
            }
        }
    }

    pub(crate) fn close_tab(&mut self, i: usize, cx: &mut Context<Self>) {
        if let (Some(w), Some(t)) = (&self.writer, self.tabs.get(i)) {
            w.page_closed(&t.page_id); // snapshot it if it changed
        }
        if let Some(tab) = self.tabs.get(i) {
            // it closes in the strip for a moment before it is gone
            let emoji = self.rows.iter().find(|r| r.id == tab.page_id).and_then(|r| r.emoji.clone());
            self.screens.closing.push(crate::screens::ClosingTab { at: i, uid: tab.uid, title: tab.title.clone(), emoji });
            let (uid, hold) = (tab.uid, tokens(cx).motion_base);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(hold).await;
                this.update(cx, |this, cx| {
                    this.screens.closing.retain(|c| c.uid != uid);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        match self.tabs.close(i) {
            Closed::Same => cx.notify(),
            Closed::Switch(_) => self.show_active_tab(cx),
            Closed::Empty => self.show_no_page(cx),
        }
    }

    pub(crate) fn cycle_tab(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(i) = self.tabs.cycle(delta) {
            self.switch_tab(i, cx);
        }
    }

    /// No tab is open: Home.
    pub(crate) fn show_no_page(&mut self, cx: &mut Context<Self>) {
        self.leave_screens(cx);
        self.history.update(cx, |h, cx| h.show_page(None, cx));
        self.links.update(cx, |l, cx| l.show_page(None, cx));
        self.selected = None;
        self.load_task = None;
        self.page.update(cx, |p, cx| {
            p.set_loading("".into(), None, None, cx);
            p.set_empty("", cx);
        });
        if self.screens.main == crate::screens::MainView::Page {
            self.show_main(crate::screens::MainView::Home, cx);
        }
        cx.notify();
    }

    pub(crate) fn open_row(
        &mut self,
        ix: usize,
        block: Option<String>,
        edit_title: bool,
        scroll: Option<(usize, f32)>,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.rows.get(ix) else { return };
        let (id, title, emoji, full_width) = (row.id.clone(), row.title.clone(), row.emoji.clone(), row.full_width);
        let Some(db) = self.db.clone() else { return };
        // The page that was shown is no longer shown (unless it is reloaded): snapshot it if it changed.
        let prev = self.page.read(cx).page_id().map(str::to_string);
        if let (Some(prev), Some(w)) = (prev, &self.writer) {
            if prev != id {
                w.page_closed(&prev);
            }
        }
        self.nav_block = block.clone().map(|b| (id.clone(), b));
        self.leave_screens(cx);
        self.history.update(cx, |h, cx| h.show_page(Some(id.clone()), cx));
        self.links.update(cx, |l, cx| l.show_page(Some(id.clone()), cx));
        self.selected = Some(ix);
        self.reveal(ix, false);
        self.scroll_to_row(ix);
        let page_id = id.clone();
        let crumbs = self.crumbs_for(ix);
        self.page.update(cx, |p, cx| {
            p.set_loading(title, emoji, Some(page_id), cx);
            p.set_full_width_now(full_width, cx);
            p.set_crumbs(crumbs, cx);
            p.set_scroll_target(block);
            p.set_scroll_restore(scroll);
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
                Err(e) => p.set_error(folio_i18n::tr!("shell-app-page-load-failed", error = e.to_string()), cx),
            });
        }));
        self.nav_note(cx);
        cx.notify();
    }

    /// Re-read the page tree; then optionally open a page.
    pub(crate) fn reload_tree(&mut self, then_open: Option<OpenAfter>, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        self.op_task = Some(cx.spawn(async move |this, cx| {
            let tree = cx
                .background_spawn(async move { guarded(|| Ok(open_reader(&db)?.page_tree()?)) })
                .await;
            this.update(cx, |this, cx| {
                match tree {
                    Ok(tree) => {
                        let current = this.current_page_id().map(str::to_string);
                        this.rows = rows_from(tree);
                        this.rows_changed();
                        this.push_directory(cx);
                        this.selected = current.and_then(|id| this.rows.iter().position(|r| r.id == id));
                        if let Some(ix) = this.selected {
                            // A move changes the breadcrumb of the open page (and a rename its titles).
                            let crumbs = this.crumbs_for(ix);
                            let shown = this.rows[ix].id.clone();
                            this.page.update(cx, |p, cx| {
                                if p.page_id() == Some(shown.as_str()) {
                                    p.set_crumbs(crumbs, cx);
                                }
                            });
                        }
                        for i in 0..this.tabs.len() {
                            let Some(t) = this.tabs.get(i) else { continue };
                            let id = t.page_id.clone();
                            if let Some(r) = this.rows.iter().find(|r| r.id == id) {
                                let title = r.display_title();
                                this.tabs.rename(&id, &title);
                            }
                        }
                        this.screens_dirty(cx);
                        this.sidebar_message = if this.rows.is_empty() {
                            Some((folio_i18n::tr!("shell-app-no-pages", shortcut = crate::keymap::text("new-page")).into(), false))
                        } else {
                            None
                        };
                        if let Some(o) = then_open {
                            if this.rows.iter().any(|r| r.id == o.id) {
                                this.go_to(&o.id, o.dest, o.block, o.edit_title, cx);
                            }
                        }
                        for f in std::mem::take(&mut this.after_tree) {
                            f(this, cx);
                        }
                        this.refresh_trash_count(cx);
                    }
                    Err(e) => this.sidebar_message = Some((folio_i18n::tr!("shell-app-tree-failed", error = e.to_string()).into(), true)),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    // -- pages: create / trash ---------------------------------------------------------

    pub(crate) fn new_page(&mut self, parent: Option<String>, dest: Dest, cx: &mut Context<Self>) {
        if self.cloud_read_only(cx) {
            return;
        }
        let Some(writer) = self.writer.clone() else { return };
        let rx = writer.create_page(parent.as_deref(), "");
        self.op_task = Some(cx.spawn(async move |this, cx| {
            let reply = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update(cx, |this, cx| match reply {
                Ok(Ok(meta)) => {
                    if let Some(p) = &parent {
                        this.expand_id(p);
                    }
                    this.reload_tree(Some(OpenAfter { id: meta.id, dest, block: None, edit_title: true }), cx)
                }
                Ok(Err(e)) => this.sidebar_message = Some((folio_i18n::tr!("shell-app-page-create-failed", error = e.to_string()).into(), true)),
                Err(_) => this.sidebar_message = Some((folio_i18n::tr!("shell-app-page-create-timeout").into(), true)),
            })
            .ok();
        }));
    }

    pub(crate) fn ask_trash(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.cloud_read_only(cx) {
            return;
        }
        let Some(row) = self.rows.get(ix) else { return };
        if self.writer.is_none() {
            return;
        }
        let (id, title, section) = (row.id.clone(), row.display_title(), row.section);
        // A section asks where its pages go: another section first, else out of sections, else nothing to ask.
        self.tree_ui.section_fate = section.then(|| match self.other_sections(&id).first() {
            _ if self.section_pages(ix).is_empty() => crate::tree_ui::SectionFate::Trash,
            Some(&r) => crate::tree_ui::SectionFate::To(self.rows[r].id.clone()),
            None => crate::tree_ui::SectionFate::Loose,
        });
        self.trash_target = Some((id, title));
        // Asked only where there is something to choose: the rest is taken back with «Deshacer».
        let choose = self.trash_target_is_full_folder() || !matches!(self.tree_ui.section_fate, None | Some(crate::tree_ui::SectionFate::Trash));
        if !choose {
            window.focus(&self.sidebar_focus, cx);
            return self.trash_now(cx);
        }
        let hold = tokens(cx).motion_base;
        self.trash_dialog.set(true, hold, cx);
        window.focus(&self.confirm_focus, cx);
        cx.notify();
    }

    pub(crate) fn cancel_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.trash_dialog.is_open() {
            let hold = tokens(cx).motion_base;
            self.trash_dialog.set(false, hold, cx);
            window.focus(&self.sidebar_focus, cx);
            cx.notify();
        }
    }

    pub(crate) fn do_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.trash_dialog.is_open() {
            return;
        }
        let hold = tokens(cx).motion_base;
        self.trash_dialog.set(false, hold, cx);
        window.focus(&self.sidebar_focus, cx);
        self.trash_now(cx);
    }

    fn trash_now(&mut self, cx: &mut Context<Self>) {
        let (Some(writer), Some((id, title))) = (self.writer.clone(), self.trash_target.clone()) else { return };
        if let Some(fate) = self.tree_ui.section_fate.take() {
            self.delete_section(&id, fate, cx);
            cx.notify();
            return;
        }
        let rx = writer.trash_page(&id);
        self.op_task = Some(cx.spawn(async move |this, cx| {
            let reply = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update(cx, |this, cx| match reply {
                Ok(Ok(ids)) => {
                    this.after_trash(ids.clone(), title.clone(), cx);
                    match this.tabs.remove_pages(&ids) {
                        Closed::Same => {}
                        Closed::Switch(_) => this.show_active_tab(cx),
                        Closed::Empty => this.show_no_page(cx),
                    }
                    this.reload_tree(None, cx);
                }
                Ok(Err(e)) => this.sidebar_message = Some((folio_i18n::tr!("shell-app-trash-failed", error = e.to_string()).into(), true)),
                Err(_) => this.sidebar_message = Some((folio_i18n::tr!("shell-app-trash-timeout").into(), true)),
            })
            .ok();
        }));
        cx.notify();
    }

    // -- search --------------------------------------------------------------------------

    pub(crate) fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.is_some() && self.search_presence.is_open() {
            return;
        }
        let Some(db) = self.db.clone() else { return };
        let titles = self
            .rows
            .iter()
            .enumerate()
            .map(|(ix, r)| {
                // The section a page is in: its top-level ancestor, when that is a section.
                let section = tree::ancestors(&self.depths, ix).first().map(|&a| &self.rows[a]).filter(|a| a.section).map(|a| match &a.emoji {
                    Some(e) => folio_core::icon::named(Some(e), &a.display_title()),
                    None => a.display_title().to_string(),
                });
                let detail = if r.section { None } else { section };
                (r.id.clone(), crate::search::PageLook { title: r.display_title().to_string(), emoji: r.emoji.clone(), folder: r.folder, section: detail, is_section: r.section })
            })
            .collect();
        let quill = self.quill_available(cx);
        let view = cx.new(|cx| SearchView::new(db, titles, window, cx).offer_quill(quill));
        cx.subscribe_in(&view, window, |this, _, ev: &SearchEvent, window, cx| match ev {
            SearchEvent::Close => this.close_search(window, cx),
            SearchEvent::Command(crate::search::Command::Templates) => {
                this.close_search(window, cx);
                this.show_templates(None, cx);
            }
            SearchEvent::Command(crate::search::Command::Music) => {
                this.close_search(window, cx);
                this.show_music(cx);
            }
            SearchEvent::Command(crate::search::Command::Graph) => {
                this.close_search(window, cx);
                this.open_graph(cx);
            }
            SearchEvent::AskQuill(q) => {
                this.close_search(window, cx);
                this.quill_ask(q.clone(), cx);
            }
            SearchEvent::Open { page_id, block_id } => {
                this.close_search(window, cx);
                this.go_to(page_id, Dest::Current, block_id.clone(), false, cx);
            }
            SearchEvent::OpenEvent { day, key } => {
                this.close_search(window, cx);
                this.open_calendar_at(*day, key.clone(), cx);
            }
        })
        .detach();
        self.search = Some(view);
        let hold = tokens(cx).motion_base;
        self.search_presence.set(true, hold, cx);
        cx.notify();
    }

    pub(crate) fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.is_some() && self.search_presence.is_open() {
            if let Some(v) = &self.search {
                v.update(cx, |v, cx| v.set_leaving(cx));
            }
            let hold = tokens(cx).motion_base;
            self.search_presence.set(false, hold, cx);
            self.page.update(cx, |p, cx| p.focus(window, cx));
            cx.notify();
        }
    }

    // -- menus ----------------------------------------------------------------------------

    pub(crate) fn open_menu(&mut self, kind: MenuKind, at: Point<Pixels>, cx: &mut Context<Self>) {
        if kind == MenuKind::BlockType {
            self.menu_block = self.page.read(cx).editing_block().map(|(uid, _)| uid);
        }
        self.menu_kind = Some(kind);
        self.menu_at = at;
        let hold = tokens(cx).motion_base;
        // Reopening while it is leaving replays the entrance.
        if self.menu.is_open() {
            self.menu.set(false, Duration::ZERO, cx);
        }
        self.menu.set(true, hold, cx);
        cx.notify();
    }

    pub(crate) fn close_menu(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.menu.set(false, hold, cx);
    }

    // -- the side panel ---------------------------------------------------------------------

    pub(crate) fn set_panel(&mut self, open: bool, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_slow;
        self.panel_auto_closed = false;
        self.panel.set(open, hold, cx);
        if let Some(db) = self.db.clone() {
            // Remembered per notebook, written off the UI thread.
            cx.background_spawn(async move {
                let _ = guarded(|| {
                    let mut s = open_reader(&db)?;
                    s.kv_set(PANEL_KEY, if open { b"1" } else { b"0" })?;
                    Ok(())
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// A narrow window folds the panel away by itself; a wide one brings it back.
    pub(crate) fn follow_window_width(&mut self, narrow: bool, cx: &mut Context<Self>) {
        if self.was_narrow == Some(narrow) {
            return; // only when the width crosses the line: in a narrow window the user can still open it
        }
        self.was_narrow = Some(narrow);
        let hold = tokens(cx).motion_slow;
        if narrow && self.panel.is_open() {
            self.panel.set(false, hold, cx);
            self.panel_auto_closed = true;
        } else if !narrow && self.panel_auto_closed {
            self.panel.set(true, hold, cx);
            self.panel_auto_closed = false;
        }
    }

    // -- preferences ----------------------------------------------------------------------------

    /// Change a preference, store it and repaint with the new look.
    pub(crate) fn update_settings(&mut self, window: &Window, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        change(&mut self.settings);
        self.settings.apply(prefs::system_appearance(window.appearance()), cx);
        cx.set_global(PrefsGlobal(self.settings.clone()));
        prefs::follow_accent(cx);
        let auto = self.settings.remote_images;
        self.page.update(cx, |p, cx| p.set_remote(auto, None, cx));
        if let Some(dir) = &self.settings_dir
            && let Err(e) = self.settings.save(dir)
        {
            crate::diag::error("settings: could not save the settings", &[("error", crate::diag::err(&e))]);
        }
        cx.notify();
    }

    /// Take over new settings made in Ajustes: look, stored file, global copy.
    pub(crate) fn apply_settings(&mut self, s: Settings, system: folio_ui::Appearance, cx: &mut Context<Self>) {
        s.apply(system, cx);
        cx.set_global(PrefsGlobal(s.clone()));
        prefs::follow_accent(cx);
        if let Some(dir) = &self.settings_dir
            && let Err(e) = s.save(dir)
        {
            crate::diag::error("settings: could not save the settings", &[("error", crate::diag::err(&e))]);
        }
        let week_start = s.week_start;
        let language_changed = s.language != self.settings.language;
        self.settings = s;
        if language_changed {
            self.language_changed(cx);
        }
        self.push_week_start(week_start, cx);
        cx.notify();
    }

    /// The interface language was changed in Ajustes (or in the first use): texts are read again on the
    /// next render of every window; the menus and the tray are rebuilt with the new words.
    pub(crate) fn language_changed(&mut self, cx: &mut Context<Self>) {
        let lang = folio_i18n::resolve(self.settings.language.as_deref());
        folio_i18n::set_lang(lang);
        crate::diag::info("settings: language", &[("lang", crate::diag::text(lang.code()))]);
        // The menu bar (macOS) and the Dock menu are only set again when their state changes.
        self.app_menu.shown = None;
        cx.refresh_windows();
    }

    // -- sidebar keyboard -------------------------------------------------------------------

    /// The arrows walk the visible rows, section headers included (Enter folds or unfolds one).
    pub(crate) fn sidebar_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.visible.is_empty() {
            return;
        }
        let cur = self
            .selected
            .and_then(|s| self.visible.iter().position(|&v| v == s))
            .map(|v| v as isize)
            .unwrap_or(-1);
        let next = (cur + delta).clamp(0, self.visible.len() as isize - 1) as usize;
        self.selected = Some(self.visible[next]);
        self.scroll_to_row(self.visible[next]);
        cx.notify();
    }

    pub(crate) fn open_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(ix) = self.selected {
            if self.rows[ix].folder {
                self.toggle_row(ix, cx);
                return;
            }
            let id = self.rows[ix].id.clone();
            self.go_to(&id, Dest::Current, None, false, cx);
        }
    }
}

// -- back and forward, modo zen --------------------------------------------------------------------

impl FolioApp {
    /// Where back and forward would come back to now (a version preview or a meeting are not places).
    pub(crate) fn nav_here(&self) -> Option<crate::nav_history::Place> {
        use crate::nav_history::Place;
        use crate::screens::MainView;
        match self.screens.main {
            MainView::Page => self.current_page_id().map(|id| match &self.nav_block {
                Some((p, b)) if p == id => Place::Block(id.to_string(), b.clone()),
                _ => Place::Page(id.to_string()),
            }),
            MainView::Preview | MainView::Meeting => None,
            m => Some(Place::Screen(m)),
        }
    }

    /// The page or screen shown changed: noted once everything of this change has happened (opening a page
    /// passes through the page view with the old tab first; only where it ends counts).
    pub(crate) fn nav_note(&mut self, cx: &mut Context<Self>) {
        if self.nav_pending {
            return;
        }
        self.nav_pending = true;
        let this = cx.entity().downgrade();
        cx.defer(move |cx| {
            this.update(cx, |this, cx| {
                this.nav_pending = false;
                let (back, fwd) = (this.nav.can_back(), this.nav.can_forward());
                if let Some(place) = this.nav_here() {
                    this.nav.visit(place);
                }
                if (back, fwd) != (this.nav.can_back(), this.nav.can_forward()) {
                    cx.notify();
                }
            })
            .ok();
        });
    }

    /// Back (`-1`) or forward (`1`). Never under a dialog, a menu or the search.
    pub(crate) fn nav_step(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        use crate::nav_history::Place;
        use crate::screens::MainView;
        if self.menu.is_open() || self.search.is_some() || self.trash_target.is_some() || folio_ui::overlays::modal_shown(window, cx) {
            return;
        }
        // From a meeting or a preview, which are not places, back is where it was opened from.
        let over = delta < 0 && self.nav_here().is_none();
        let place = if over { self.nav.current() } else { self.nav.step(delta) };
        let Some(place) = place.cloned() else { return };
        crate::diag::debug("nav: step", &[("delta", (delta as i64).into())]);
        match place {
            // (its tab, if it has one, remembers its scroll)
            Place::Page(id) => self.go_to(&id, Dest::Current, None, false, cx),
            Place::Block(id, block) => self.go_to(&id, Dest::Current, Some(block), false, cx),
            Place::Screen(MainView::Trash) => self.open_trash(window, cx),
            Place::Screen(view) => self.show_main(view, cx),
        }
        cx.notify();
    }

    /// Zen only covers a page.
    fn zen_fits(&self) -> bool {
        self.screens.main == crate::screens::MainView::Page && self.current_page_id().is_some()
    }

    pub(crate) fn zen_toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.zen.is_some() {
            self.zen_leave(window, cx);
        } else if self.zen_fits() {
            let made_fullscreen = !window.is_fullscreen();
            if made_fullscreen {
                window.toggle_fullscreen();
            }
            crate::diag::info("zen: on", &[("fullscreen", made_fullscreen.into())]);
            self.zen = Some(Zen { made_fullscreen });
            self.page.update(cx, |p, cx| p.set_zen(true, cx));
            crate::music::zen(true, cx);
            self.zen_mouse_moved(cx);
            self.zen_keep_keys(window, cx);
            self.quill_tick(cx);
            cx.notify();
        }
    }

    /// The keys go to the page unless it has them already: after a menu the focus is left on a layer that is
    /// gone, and then no shortcut of the window (F11 to leave zen) is reached.
    fn zen_keep_keys(&self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.page.read(cx).focus_handle.clone();
        if !focus.contains_focused(window, cx) {
            window.focus(&focus, cx);
        }
    }

    pub(crate) fn zen_leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(zen) = self.zen.take() else { return };
        // A window the user took out of full screen meanwhile stays as it is.
        if zen.made_fullscreen && window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        crate::diag::info("zen: off", &[]);
        self.zen_moved = None;
        self.zen_hover = false;
        self.zen_fade = None;
        self.page.update(cx, |p, cx| p.set_zen(false, cx));
        crate::music::zen(false, cx);
        self.zen_keep_keys(window, cx);
        self.quill_tick(cx);
        cx.notify();
    }

    /// Every frame: zen ends when the page goes (another screen, no tab, the notebook locked).
    pub(crate) fn zen_follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.zen.is_some() && !self.zen_fits() {
            self.zen_leave(window, cx);
        }
    }

    /// The mouse moved in zen: the exit button shows, and fades once it has been still for a moment.
    pub(crate) fn zen_mouse_moved(&mut self, cx: &mut Context<Self>) {
        if self.zen.is_none() {
            return;
        }
        let was_shown = self.zen_exit_shown();
        self.zen_moved = Some(Instant::now());
        if !was_shown {
            cx.notify();
        }
        self.zen_fade = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ZEN_EXIT_SHOWN).await;
            this.update(cx, |_, cx| cx.notify()).ok();
        }));
    }

    pub(crate) fn zen_exit_shown(&self) -> bool {
        self.zen_hover || self.zen_moved.is_some_and(|m| m.elapsed() < ZEN_EXIT_SHOWN)
    }
}
