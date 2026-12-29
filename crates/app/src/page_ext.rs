//! Block features that go beyond plain text, as a second `impl PageView`:
//! table cells, pictures, the `/` menu, block dragging and the menus that
//! belong to them. State lives in [`PageExt`] (one field of the page).

use folio_i18n::tr;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use web_time::Duration;

use gpui::{
    Anchor, AnyElement, App, Context, DispatchPhase, Edges, ExternalPaths, MouseButton, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, ScrollHandle, SharedString, Window, anchored, canvas, deferred, div, point, prelude::*, px,
};

use folio_ui::motion::{Edge, Presence, leave, pop_in, replay_id};
use folio_ui::overlays::{MenuLabel, MenuSeparator, floating_presence};
use folio_ui::prelude::Menu;
use folio_ui::{IconName, tokens};
use serde_json::Value;

use crate::attach::{self, Incoming, Loaded};
use crate::doc::{Doc, Edited};
use crate::editor::{EditorEvent, MenuKey, Nav};
use crate::heights::Metrics;
use crate::history::Caret;
use crate::image::{self, Source};
use crate::mention::{self, Directory, Hit};
use crate::model::Kind;
use crate::paste;
use crate::page::{CAUSE_DRAG, CAUSE_OURS, PageEvent, PageState, PageView, RowTarget};
use crate::slash::{self, SlashAction};
use crate::table::{self, Table};
use crate::{markup, text};

// ---------------------------------------------------------------- state

/// A picture as the page knows it.
#[derive(Clone)]
pub enum ImgState {
    Loading,
    Ready { image: Arc<gpui::Image>, size: Option<(u32, u32)> },
    Broken(SharedString),
    /// The notebook is synced and the picture has not come yet from the device that has it.
    Awaited,
    /// A remote picture that is not downloaded (the setting is off and nobody asked for it).
    RemoteOff,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MenuKind {
    Table { row: usize, col: usize },
    Image,
    /// The language picker of a code block.
    CodeLanguage,
    /// Right click on a block's grip.
    Block,
    /// "Convertir en" of the block menu.
    Convert,
    /// The date / priority / status popover of a task block.
    Task,
    /// The "Apariencia" popover of a text block.
    Appearance,
    /// Right click on a bookmark, file, media or embed card.
    Card,
    /// The address field of a bookmark or embed card.
    Address,
    /// The colours of «Resaltar» (the chevron next to it in the format bars).
    Highlight,
}

pub struct BlockMenu {
    pub pos: Point<Pixels>,
    pub uid: u64,
    pub kind: MenuKind,
}

/// What the block says while «Guardar como página» downloads.
pub(crate) fn web_saving() -> String {
    tr!("editor-blocks-web-saving")
}

/// Whether `text` is the progress line (written in any language).
pub(crate) fn is_web_saving(text: &str) -> bool {
    folio_i18n::Lang::ALL.iter().any(|l| text == folio_i18n::tr_in(*l, "editor-blocks-web-saving", None))
}

/// What the menu under the caret is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PopMode {
    /// `/`: block types.
    Slash,
    /// `@`: pages of the notebook.
    Mention,
    /// A bare URL was pasted into an empty block.
    Url(String),
}

pub struct SlashState {
    pub uid: u64,
    /// Byte offset of the `/` (or `@`) in the block text.
    pub start: usize,
    pub query: String,
    pub selected: usize,
    pub mode: PopMode,
    /// `@` menu: the last answer of the background search.
    pub hits: Vec<Hit>,
    /// `@Título#…`: that page (id, title) and its blocks, instead of pages.
    pub blocks: Option<(String, String, Vec<mention::BlockHit>)>,
}

/// What choosing a menu entry does.
#[derive(Clone, Debug)]
pub enum PopAct {
    /// A `/` command, by its registry id.
    Slash(String),
    Mention { id: String, title: String },
    /// A link to one block of a page (`@Título#…`).
    MentionBlock { page: String, title: String, block: String, text: String },
    CreatePage(String),
    Url(paste::Choice),
}

pub struct PopItem {
    pub label: String,
    pub icon: IconName,
    pub act: PopAct,
}

/// A block being dragged by its grip.
pub struct DragState {
    pub uid: u64,
    pub from: usize,
    /// The grip of a selected block was pressed: the roots of the whole selection move together
    /// (empty: just this block).
    pub roots: Vec<usize>,
    /// Where it would land: insertion index in `doc.blocks`, depth of the root, line position (window coords).
    pub target: Option<DropTarget>,
    /// How far into the block a finger has it (see `hold_block_at`).
    pub held_at: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DropTarget {
    pub to: usize,
    pub depth: u32,
    pub y: f32,
    pub x: f32,
    pub width: f32,
    /// Inside a column.
    pub into: Option<crate::columns::Into>,
}

pub struct Resize {
    pub uid: u64,
    pub start_x: f32,
    pub start: f32,
    pub col_w: f32,
    pub current: f32,
}

#[derive(Clone, Copy, Debug)]
pub enum TableOp {
    InsertRow(usize),
    RemoveRow(usize),
    InsertCol(usize),
    RemoveCol(usize),
    Delete,
}

pub struct PageExt {
    /// What the keyboard of the screen covered in the last frame.
    pub keyboard: Pixels,
    pub editing_cell: Option<(usize, usize)>,
    pub table_scroll: RefCell<HashMap<u64, ScrollHandle>>,
    pub menu: Option<BlockMenu>,
    pub menu_presence: Presence,
    pub images: RefCell<HashMap<String, ImgState>>,
    /// The attachments that came from other devices, seen so far.
    pub arrivals: attach::Arrivals,
    pub pending_images: RefCell<Vec<(String, Source)>>,
    pub synced: crate::page_synced::Counts,
    pub slash: Option<SlashState>,
    pub slash_presence: Presence,
    pub slash_anchor: Point<Pixels>,
    /// Uses of each `/` command this session, by command id.
    pub slash_recent: HashMap<String, u32>,
    /// Pages of the notebook (for `@` and the chips); `None` until the app has sent them.
    pub dir: Option<Arc<Directory>>,
    /// "Cargar imágenes remotas automáticamente".
    pub remote_auto: bool,
    /// Remote pictures the user asked for one by one (this session).
    pub remote_allowed: std::collections::HashSet<String>,
    /// Where downloaded pictures are kept (outside the notebooks).
    pub cache_dir: Option<std::path::PathBuf>,
    /// Numbers the `@` searches so a late answer to an older query is dropped.
    pub mention_seq: u64,
    /// The page the `@Título#…` menu last read (id, blocks): typing after `#` does not read it again.
    pub mention_page: Option<(String, Arc<Vec<folio_core::Block>>)>,
    pub drag: Option<DragState>,
    pub resize: Option<Resize>,
    /// The block that was just dropped (settle animation) and the replay epoch.
    pub settled: Option<(u64, usize)>,
    pub settle_epoch: usize,
    /// Code block whose copy button shows "copied" (see `copy_code`).
    pub copied: Option<u64>,
    /// State of the task, file, bookmark and appearance features (see `kinds.rs`).
    pub k: crate::kinds::KindsState,
    /// Columns and template buttons: one view per block (see `composite_view.rs`).
    pub composites: crate::composite_view::Composites,
    /// The `database` blocks (see `database/host.rs`).
    pub db: crate::database::host::DbState,
    /// The Mermaid diagram shown full screen (see `formula_view.rs`).
    pub fm: crate::formula_view::FullState,
    /// The page just opened: a block marked "Ocupar toda la página" still has to fill it (see `full_page.rs`).
    pub full_page_pending: bool,
    /// A sidebar page held over this page: where it would land, and the replay epoch of the line's fade-in.
    pub tree_drop: Option<DropTarget>,
    pub tree_drop_epoch: usize,
}

impl PageExt {
    pub fn new() -> Self {
        Self {
            keyboard: px(0.),
            editing_cell: None,
            table_scroll: RefCell::new(HashMap::new()),
            menu: None,
            menu_presence: Presence::new(false),
            images: RefCell::new(HashMap::new()),
            arrivals: attach::Arrivals::now(),
            pending_images: RefCell::new(Vec::new()),
            synced: Default::default(),
            slash: None,
            slash_presence: Presence::new(false),
            slash_anchor: point(px(0.), px(0.)),
            slash_recent: HashMap::new(),
            dir: None,
            remote_auto: false,
            remote_allowed: std::collections::HashSet::new(),
            cache_dir: None,
            mention_seq: 0,
            mention_page: None,
            drag: None,
            resize: None,
            settled: None,
            settle_epoch: 0,
            copied: None,
            k: crate::kinds::KindsState::new(),
            composites: Default::default(),
            db: crate::database::host::DbState::new(),
            fm: crate::formula_view::FullState::new(),
            full_page_pending: false,
            tree_drop: None,
            tree_drop_epoch: 0,
        }
    }
}

thread_local! {
    /// Pages painted this frame that take a sidebar page dropped on their text.
    // ponytail: a per-frame list like `canvas_cards::DROP_ZONES`; cleared in `FolioApp::render`.
    static PAGE_ZONES: RefCell<Vec<gpui::WeakEntity<PageView>>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn clear_page_zones() {
    PAGE_ZONES.with(|z| z.borrow_mut().clear());
}

/// The page whose text area is under `at` (the last painted wins).
pub(crate) fn page_zone_at(at: Point<Pixels>, cx: &App) -> Option<gpui::Entity<PageView>> {
    PAGE_ZONES.with(|z| z.borrow().iter().rev().filter_map(|w| w.upgrade()).find(|p| p.read(cx).list_state.viewport_bounds().contains(&at)))
}

/// The key an image is cached under.
pub fn image_key(s: &Source) -> Option<String> {
    match s {
        Source::Attachment(h) => Some(h.clone()),
        Source::V1Path(p) | Source::File(p) | Source::Remote(p) => Some(p.clone()),
        Source::Empty => None,
    }
}

/// Where the text column starts and how wide it is, in window pixels, for a list `vp` wide
/// that starts at `left` (see `render_row`).
pub fn column_geometry(m: &Metrics, left: f32, vp_w: f32) -> (f32, f32) {
    let total = m.content_max_width + m.content_pad_x * 2.;
    let w = vp_w.min(total);
    let col_left = left + (vp_w - w) / 2. + m.content_pad_x;
    (col_left, (w - m.content_pad_x * 2.).max(40.))
}

/// Depth a dropped block gets from the pointer's x: in steps of one indent from the
/// column's left edge, never deeper than one below the block it follows.
pub fn drop_depth(x: f32, col_left: f32, indent: f32, max_depth: u32) -> u32 {
    let d = ((x - col_left) / indent.max(1.)).round();
    (d.max(0.) as u32).min(max_depth)
}

fn is_embed(b: &crate::model::DocBlock) -> bool {
    matches!(&b.kind, Kind::Other(n) if matches!(&**n, "embed" | "spotify"))
}

impl PageView {
    /// The keyboard of the screen came up: the line being written goes over it. (In the next frame, when the page
    /// already has the height that is left.)
    pub(crate) fn keep_over_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = folio_ui::touch::keyboard_height(window);
        let before = std::mem::replace(&mut self.ext.keyboard, now);
        if now <= before || self.editing.is_none() {
            return;
        }
        cx.on_next_frame(window, |this, _, cx| {
            let (Some(row), Some(editor)) = (this.editing_ix().and_then(|ix| this.row_for_block(ix)), this.editor.as_ref().map(|(e, _)| e.clone())) else { return };
            this.sb.cause.set(this.sb.cause.get() | crate::page::CAUSE_OURS | crate::page::CAUSE_REVEAL);
            this.list_state.scroll_to_reveal_item(row);
            editor.update(cx, |e, cx| {
                e.request_reveal();
                cx.notify();
            });
            cx.notify();
        });
    }

    // -- tables ---------------------------------------------------------------

    /// Edit cell (`row`, `col`) of table block `uid`. `display_ix`: a click at that
    /// character of the cell's displayed text; `drag`: a press is in progress.
    pub(crate) fn start_cell_editing(
        &mut self,
        uid: u64,
        row: usize,
        col: usize,
        display_ix: Option<usize>,
        drag: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut ix) = self.doc.index_of(uid) else { return };
        if !matches!(self.doc.blocks[ix].kind, Kind::Table) {
            return;
        }
        if drag && window.modifiers().shift && self.editing != Some(uid) && self.shift_click(uid, window, cx) {
            return;
        }
        self.sel_forget();
        self.editing_title = false;
        self.close_slash(cx);
        self.expand_to(ix);
        if self.editing != Some(uid) {
            if let Some(prev) = self.editing {
                self.finish_block(prev);
            }
            ix = self.doc.index_of(uid).unwrap_or(ix);
        }
        self.doc.history.seal();
        let table = self.doc.blocks[ix].table().clone();
        let row = row.min(table.row_count() - 1);
        let col = col.min(table.cols - 1);
        let cell = table.cell(row, col).to_string();
        let off = match display_ix {
            Some(d) => text::snap_nearest(&cell, markup::display_to_source(&markup::parse(&cell), &cell, d)),
            None => cell.len(),
        };
        let editor = self.ensure_editor(window, cx);
        editor.update(cx, |e, cx| {
            e.set_code(None);
            e.set_smart_paste(false);
            e.set_in_cell();
            e.load(cell, off..off, window, cx);
            if drag {
                e.begin_drag();
            }
            e.focus(window, cx);
            e.request_reveal();
        });
        self.editing = Some(uid);
        self.ext.editing_cell = Some((row, col));
        let handle = gpui::Focusable::focus_handle(editor.read(cx), cx);
        self.mark_focus_row(RowTarget::Block(uid), handle);
        self.remeasure_block(ix);
        cx.emit(PageEvent::Changed);
        cx.notify();
    }

    fn cell_to(&mut self, row: usize, col: usize, at_end: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(uid) = self.editing else { return };
        self.start_cell_editing(uid, row, col, None, false, window, cx);
        if !at_end && let Some((e, _)) = &self.editor {
            e.update(cx, |e, cx| e.load(e.text().to_string(), 0..0, window, cx));
        }
    }

    /// Events of the editor while it sits in a table cell.
    pub(crate) fn on_cell_event(&mut self, ev: &EditorEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(ix), Some((r, c))) = (self.editing_ix(), self.ext.editing_cell) else { return };
        if crate::task_view::is_task(&self.doc.blocks[ix].kind) {
            return self.on_task_event(ev, window, cx);
        }
        let t = self.doc.blocks[ix].table().clone();
        let (rows, cols) = (t.row_count(), t.cols);
        match ev {
            EditorEvent::Edited { before, command, .. } => self.cell_edited(before.clone(), *command, cx),
            EditorEvent::PasteCells { grid } => {
                let mut t: Table = (*t).clone();
                if t.paste(r, c, grid) {
                    let (uid, now) = (self.doc.blocks[ix].uid, self.now_ms());
                    self.doc.history.seal();
                    self.doc.set_table(ix, &t, 0..0, 0..0, false, now);
                    self.doc.history.seal();
                    self.remeasure_block(ix);
                    self.note_table_changed(ix);
                    self.content_changed(cx);
                    self.start_cell_editing(uid, r, c, None, false, window, cx);
                }
            }
            EditorEvent::Enter => {
                if r + 1 < rows {
                    self.cell_to(r + 1, c, true, window, cx);
                } else {
                    self.end_editing(Some(window), cx);
                }
            }
            EditorEvent::Indent { outdent: false } | EditorEvent::Nav(Nav::Right) => {
                if c + 1 < cols {
                    self.cell_to(r, c + 1, false, window, cx);
                } else if r + 1 < rows {
                    self.cell_to(r + 1, 0, false, window, cx);
                } else if matches!(ev, EditorEvent::Indent { .. }) {
                    // Tab out of the last cell adds a row, like a spreadsheet.
                    self.table_op(self.doc.blocks[ix].uid, TableOp::InsertRow(rows), window, cx);
                    if let Some(uid) = self.doc.blocks.get(ix).map(|b| b.uid) {
                        self.start_cell_editing(uid, rows, 0, None, false, window, cx);
                    }
                }
            }
            EditorEvent::Indent { outdent: true } | EditorEvent::Nav(Nav::Left) => {
                if c > 0 {
                    self.cell_to(r, c - 1, true, window, cx);
                } else if r > 0 {
                    self.cell_to(r - 1, cols - 1, true, window, cx);
                }
            }
            EditorEvent::Nav(nav @ Nav::Up(_)) => {
                if r > 0 {
                    self.cell_to(r - 1, c, true, window, cx);
                } else {
                    self.navigate(*nav, window, cx);
                }
            }
            EditorEvent::Nav(nav @ Nav::Down(_)) => {
                if r + 1 < rows {
                    self.cell_to(r + 1, c, true, window, cx);
                } else {
                    self.navigate(*nav, window, cx);
                }
            }
            EditorEvent::Moved => self.doc.history.seal(),
            EditorEvent::Escape => self.end_editing(Some(window), cx),
            EditorEvent::Blurred => {
                if self.editing.is_some() {
                    self.end_editing(None, cx);
                }
            }
            EditorEvent::DuplicateBlock => self.duplicate_current_block(window, cx),
            EditorEvent::SelectAllBlocks => self.select_all_blocks(window, cx),
            EditorEvent::BackspaceAtStart
            | EditorEvent::DeleteAtEnd
            | EditorEvent::MenuKey(_)
            | EditorEvent::PasteImage { .. }
            | EditorEvent::PasteFiles { .. }
            | EditorEvent::PasteUrl { .. }
            | EditorEvent::SelectBlocks { .. }
            | EditorEvent::DragOutOfText(_)
            | EditorEvent::PasteBlocks
            | EditorEvent::PasteMarkdown { .. }
            | EditorEvent::QuillSpace => {}
            EditorEvent::ReadOnly => self.locked_notice(cx),
            EditorEvent::OpenLink { url } => self.open_edited_link(url, cx),
        }
    }

    fn cell_edited(&mut self, before: Range<usize>, command: bool, cx: &mut Context<Self>) {
        let (Some(ix), Some((r, c)), Some((text, sel))) = (self.editing_ix(), self.ext.editing_cell, self.editor_state(cx))
        else {
            return;
        };
        let mut t = (**self.doc.blocks[ix].table()).clone();
        if !t.set_cell(r, c, &text) {
            return;
        }
        let now = self.now_ms();
        if self.doc.set_table(ix, &t, before, sel, !command, now) {
            self.remeasure_block(ix);
            self.note_table_changed(ix);
            self.sb.cause.set(self.sb.cause.get() | crate::page::CAUSE_REVEAL);
            self.content_changed(cx);
        }
    }

    /// Tell the height model a table's row count may have changed.
    pub(crate) fn note_table_changed(&self, block_ix: usize) {
        if let Some(row) = self.row_for_block(block_ix) {
            let rows = table::quick_row_count(&self.doc.blocks[block_ix].source) as u32;
            self.heights.borrow_mut().update_text(row, rows, 0);
        }
    }

    /// Add / remove a row or column (or the whole table). One undo step.
    pub(crate) fn table_op(&mut self, uid: u64, op: TableOp, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.index_of(uid) else { return };
        if !matches!(self.doc.blocks[ix].kind, Kind::Table) {
            return;
        }
        if self.editing == Some(uid) {
            self.end_editing(Some(window), cx);
        }
        let now = self.now_ms();
        if let TableOp::Delete = op {
            self.structural(window, cx, |doc, now| doc.convert_to(ix, Kind::Paragraph, String::new(), now));
            return;
        }
        let mut t: Table = (**self.doc.blocks[ix].table()).clone();
        let changed = match op {
            TableOp::InsertRow(at) => {
                t.insert_row(at);
                true
            }
            TableOp::InsertCol(at) => {
                t.insert_col(at);
                true
            }
            TableOp::RemoveRow(r) => t.remove_row(r),
            TableOp::RemoveCol(c) => t.remove_col(c),
            TableOp::Delete => false,
        };
        if !changed {
            return;
        }
        self.doc.history.seal();
        self.doc.set_table(ix, &t, 0..0, 0..0, false, now);
        self.doc.history.seal();
        self.remeasure_block(ix);
        self.note_table_changed(ix);
        self.content_changed(cx);
    }

    pub(crate) fn table_scroll_handle(&self, uid: u64) -> ScrollHandle {
        self.ext.table_scroll.borrow_mut().entry(uid).or_default().clone()
    }

    // -- block menus (right click) -----------------------------------------------------

    pub(crate) fn open_block_menu(&mut self, uid: u64, kind: MenuKind, pos: Point<Pixels>, cx: &mut Context<Self>) {
        self.ext.menu = Some(BlockMenu { pos, uid, kind });
        let hold = tokens(cx).motion_base;
        if self.ext.menu_presence.is_open() {
            self.ext.menu_presence.set(false, Duration::ZERO, cx);
        }
        self.ext.menu_presence.set(true, hold, cx);
        cx.notify();
    }

    pub(crate) fn close_block_menu(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.ext.menu_presence.set(false, hold, cx);
    }

    fn render_block_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.ext.menu.as_ref()?;
        if !self.ext.menu_presence.mounted() {
            return None;
        }
        let t = tokens(cx).clone();
        let (uid, kind, pos) = (m.uid, m.kind, m.pos);
        let ix = self.doc.index_of(uid)?;
        let mut menu = Menu::new().width(t.menu_width);
        match kind {
            MenuKind::Task => return self.render_task_popover(uid, pos, cx),
            MenuKind::Appearance => return self.render_appearance_menu(uid, pos, cx),
            MenuKind::Card => return self.render_card_menu(uid, pos, cx),
            MenuKind::Address => return self.render_address_popover(uid, pos, cx),
            MenuKind::Highlight => return self.render_highlight_menu(pos, cx),
            MenuKind::Table { row, col } => {
                let tb = self.doc.blocks[ix].table();
                let item = |label: &'static str, icon: IconName, op: TableOp, enabled: bool, danger: bool, cx: &mut Context<Self>| {
                    folio_ui::overlays::MenuItem::new(label).icon(icon).disabled(!enabled).danger(danger).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.close_block_menu(cx);
                            this.table_op(uid, op, window, cx);
                        },
                    ))
                };
                menu = menu
                    .entry(MenuLabel::new(tr!("editor-blocks-menu-table")))
                    .entry(item(folio_i18n::tr_static!("editor-blocks-menu-row-above"), IconName::ArrowUp, TableOp::InsertRow(row), true, false, cx))
                    .entry(item(folio_i18n::tr_static!("editor-blocks-menu-row-below"), IconName::ArrowDown, TableOp::InsertRow(row + 1), true, false, cx))
                    .entry(item(folio_i18n::tr_static!("editor-blocks-menu-col-left"), IconName::ArrowLeft, TableOp::InsertCol(col), true, false, cx))
                    .entry(item(folio_i18n::tr_static!("editor-blocks-menu-col-right"), IconName::ArrowRight, TableOp::InsertCol(col + 1), true, false, cx))
                    .entry(MenuSeparator)
                    .entry(item(folio_i18n::tr_static!("editor-blocks-menu-del-row"), IconName::Minus, TableOp::RemoveRow(row), tb.row_count() > 1, false, cx))
                    .entry(item(folio_i18n::tr_static!("editor-blocks-menu-del-col"), IconName::Minus, TableOp::RemoveCol(col), tb.cols > 1, false, cx))
                    .entry(MenuSeparator)
                    .entry(item(folio_i18n::tr_static!("editor-blocks-menu-del-table"), IconName::Trash2, TableOp::Delete, true, true, cx));
            }
            MenuKind::Block => {
                // On a selected block the menu acts on the whole selection.
                let group = self.uid_in_selection(uid);
                let n = if group { self.sel_block_count() } else { 1 };
                let (dup, del) = if n > 1 {
                    (tr!("editor-blocks-menu-dup-n", n = n as i64), tr!("editor-blocks-menu-del-n", n = n as i64))
                } else {
                    (tr!("editor-blocks-menu-dup"), tr!("editor-blocks-menu-del"))
                };
                menu = menu.entry(MenuLabel::new(tr!("editor-blocks-menu-block"))).entry(
                    folio_ui::overlays::MenuItem::new(dup).icon(IconName::Copy).shortcut(crate::keymap::text("duplicate")).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.close_block_menu(cx);
                            if group {
                                this.duplicate_selection(window, cx);
                            } else if let Some(ix) = this.doc.index_of(uid) {
                                let end = this.doc.blocks[ix].source.len();
                                let sel = if matches!(this.doc.blocks[ix].kind, Kind::Table) { 0..0 } else { end..end };
                                this.duplicate_block_at(ix, sel, window, cx);
                            }
                        },
                    )),
                );
                if n == 1 && !self.doc.blocks[ix].id.is_empty() {
                    menu = menu.entry(folio_ui::overlays::MenuItem::new(tr!("editor-blocks-menu-copy-block-link")).icon(IconName::Link).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.close_block_menu(cx);
                            this.copy_block_link(uid, cx);
                        },
                    )));
                }
                if n == 1 && !self.doc.blocks[ix].id.is_empty() {
                    menu = self.synced_menu(menu, uid, cx);
                }
                if n == 1 && crate::task_view::is_task(&self.doc.blocks[ix].kind) {
                    menu = menu.entry(folio_ui::overlays::MenuItem::new(tr!("views-tasks-move")).icon(IconName::ArrowRight).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.close_block_menu(cx);
                            if let Some(id) = this.doc.index_of(uid).map(|ix| this.doc.blocks[ix].id.clone()) {
                                this.ask_move_task(&id, cx);
                            }
                        },
                    )));
                }
                // Quill on these blocks (the same as Ctrl+J on the selection): only on a run of text blocks.
                let quill_ok = if group { self.quill_sel_blocks().is_some() } else { self.doc.blocks[ix].kind.is_text() };
                if crate::quill::inline_view::status(cx).on() {
                    menu = menu.entry(
                        folio_ui::overlays::MenuItem::new(if n > 1 { tr!("editor-blocks-menu-quill-n", n = n as i64) } else { "Quill".to_string() })
                            .icon(IconName::Quill)
                            .shortcut(crate::keymap::text("quill"))
                            .disabled(!quill_ok)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.close_block_menu(cx);
                                if !group && let Some(ix) = this.doc.index_of(uid) {
                                    this.select_block(ix, window, cx);
                                }
                                this.quill_invoke(window, cx);
                            })),
                    );
                }
                if n == 1 && crate::formula_view::is_source_kind(&self.doc.blocks[ix].kind) {
                    menu = menu.entry(folio_ui::overlays::MenuItem::new(tr!("editor-blocks-menu-copy-as-image")).icon(IconName::Image).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.close_block_menu(cx);
                            this.copy_formula_image(uid, cx);
                        }),
                    ));
                }
                if self.doc.blocks[ix].kind.is_text() {
                    menu = menu.entry(
                        folio_ui::overlays::MenuItem::new(tr!("editor-blocks-menu-appearance")).icon(IconName::Type).on_click(cx.listener(move |this, _, _, cx| {
                            this.open_appearance_menu(uid, pos, cx);
                        })),
                    );
                }
                // "Convertir en": the text blocks of the selection, or this block if its content is text.
                if group || self.doc.blocks[ix].kind.is_convertible() {
                    menu = menu.entry(
                        folio_ui::overlays::MenuItem::new(tr!("editor-blocks-convert-to")).icon(IconName::RefreshCw).on_click(cx.listener(
                            move |this, _, _, cx| this.open_block_menu(uid, MenuKind::Convert, pos, cx),
                        )),
                    );
                }
                if n == 1 && crate::full_page::can(&self.doc.blocks[ix]) {
                    menu = menu.entry(
                        folio_ui::overlays::MenuItem::new(tr!("editor-blocks-menu-full-page"))
                            .icon(IconName::Maximize2)
                            .checked(crate::full_page::is_on(&self.doc.blocks[ix]))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.close_block_menu(cx);
                                this.toggle_full_page(uid, window, cx);
                            })),
                    );
                }
                menu = self.composite_menu_entries(menu, uid, group, cx);
                menu = menu.entry(MenuSeparator).entry(
                    folio_ui::overlays::MenuItem::new(del).icon(IconName::Trash2).danger(true).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.close_block_menu(cx);
                            if group {
                                this.delete_selection(window, cx);
                            } else if let Some(ix) = this.doc.index_of(uid) {
                                this.structural(window, cx, |doc, now| doc.delete_subtree(ix, now));
                            }
                        },
                    )),
                );
            }
            MenuKind::Convert => {
                // A selection converts its text blocks one by one, so it only offers the text kinds;
                // a single block can also become code, a table, an equation or a diagram.
                let group = self.uid_in_selection(uid);
                let cur = self.doc.blocks[ix].kind.clone();
                menu = menu.entry(MenuLabel::new(tr!("editor-blocks-convert-to")));
                for choice in crate::page::BlockChoice::ALL {
                    let kind = choice.kind();
                    if group && !kind.is_text() {
                        continue;
                    }
                    let on = !group && cur.same_choice(&kind);
                    menu = menu.entry(
                        folio_ui::overlays::MenuItem::new(choice.menu_label()).icon(choice.icon()).checked(on).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.close_block_menu(cx);
                                if group {
                                    this.convert_selection(choice.kind(), window, cx);
                                } else {
                                    this.set_block_kind(uid, choice, window, cx);
                                }
                            }),
                        ),
                    );
                }
            }
            MenuKind::CodeLanguage => {
                let cur = self.doc.blocks[ix].code_language().to_string();
                let mut list = Menu::new().width(t.menu_width).entry(MenuLabel::new(tr!("editor-blocks-menu-language")));
                for (id, _) in crate::code::LANGUAGES {
                    let id: &'static str = id;
                    list = list.entry(
                        folio_ui::overlays::MenuItem::new(crate::code::language_label(id))
                            .checked(cur == id)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.close_block_menu(cx);
                                this.set_code_language(uid, id, window, cx);
                            })),
                    );
                }
                let weak = cx.entity().downgrade();
                let dismiss = move |_: &mut Window, cx: &mut App| {
                    weak.update(cx, |p, cx| p.close_block_menu(cx)).ok();
                };
                // Thirty-two entries do not fit on a small window: the list scrolls.
                let scroll = div().id("code-lang-list").max_h(px(340.)).overflow_y_scroll().child(list);
                return floating_presence(pos, scroll, &self.ext.menu_presence, dismiss, cx);
            }
            MenuKind::Image => {
                let cur = image::width_factor(&self.doc.blocks[ix].extra);
                let item = |label: &'static str, icon: IconName, to: f32, cx: &mut Context<Self>| {
                    folio_ui::overlays::MenuItem::new(label).icon(icon).on_click(cx.listener(move |this, _, window, cx| {
                        this.close_block_menu(cx);
                        this.set_image_width(uid, to, window, cx);
                    }))
                };
                menu = menu
                    .entry(MenuLabel::new(tr!("editor-blocks-menu-image")))
                    .entry(item(folio_i18n::tr_static!("editor-blocks-menu-smaller"), IconName::Minus, cur - 0.1, cx))
                    .entry(item(folio_i18n::tr_static!("editor-blocks-menu-bigger"), IconName::Plus, cur + 0.1, cx))
                    .entry(MenuSeparator)
                    .entry(item("50 %", IconName::Image, 0.5, cx))
                    .entry(item("75 %", IconName::Image, 0.75, cx))
                    .entry(item("100 %", IconName::Image, 1.0, cx));
            }
        }
        let weak = cx.entity().downgrade();
        let dismiss = move |_: &mut Window, cx: &mut App| {
            weak.update(cx, |p, cx| p.close_block_menu(cx)).ok();
        };
        floating_presence(pos, menu, &self.ext.menu_presence, dismiss, cx)
    }

    // -- pictures -------------------------------------------------------------------

    /// Does the picture at `url` load without asking?
    pub(crate) fn remote_ok(&self, url: &str) -> bool {
        self.ext.remote_auto || self.ext.remote_allowed.contains(url)
    }

    /// The setting changed or the notebook opened: `auto` loads remote pictures by itself;
    /// `cache` (when given) is where they are kept.
    pub fn set_remote(&mut self, auto: bool, cache: Option<std::path::PathBuf>, cx: &mut Context<Self>) {
        if cache.is_some() {
            self.ext.cache_dir = cache;
            // Decrypted copies made for the default application belong to the previous session.
            self.purge_open_copies();
        }
        if self.ext.remote_auto != auto {
            self.ext.remote_auto = auto;
            // Placeholders are redrawn; pictures that were waiting for permission now load.
            self.ext.images.borrow_mut().retain(|_, s| !matches!(s, ImgState::RemoteOff));
            self.rows_dirty = true;
            cx.notify();
        }
    }

    /// "Cargar imagen": download just this picture (this session).
    pub(crate) fn allow_remote(&mut self, url: String, cx: &mut Context<Self>) {
        self.ext.remote_allowed.insert(url.clone());
        self.ext.images.borrow_mut().insert(url.clone(), ImgState::Loading);
        self.start_image_loads(vec![(url.clone(), Source::Remote(url.clone()))], cx);
        self.image_state_changed(&url, cx);
    }

    /// Ask for the pictures that rendering found missing to be loaded (off the UI thread).
    pub(crate) fn start_image_loads(&mut self, reqs: Vec<(String, Source)>, cx: &mut Context<Self>) {
        for (key, src) in reqs {
            let writer = self.writer.clone();
            let cache = self.ext.cache_dir.clone();
            let since = attach::Arrivals::now();
            cx.spawn(async move |this, cx| {
                let k = key.clone();
                let result = cx
                    .background_spawn(async move {
                        match &src {
                            Source::Remote(url) => attach::fetch_remote(url, cache.as_deref()),
                            _ => attach::fetch(&src, writer.as_ref()),
                        }
                    })
                    .await;
                this.update(cx, |p, cx| {
                    p.image_loaded(k.clone(), result, cx);
                    if since.stale() {
                        p.forget_missing(Some(&k));
                    }
                })
                .ok();
            })
            .detach();
        }
    }

    /// Forget the attachments not found (all, or only `key`): the next frame looks for them again.
    pub(crate) fn forget_missing(&mut self, key: Option<&str>) {
        let other = |k: &str| key.is_some_and(|key| key != k) || attach::is_http_url(k);
        self.ext.images.borrow_mut().retain(|k, st| other(k) || !matches!(st, ImgState::Broken(_) | ImgState::Awaited));
        self.ext.k.files.borrow_mut().retain(|k, st| other(k) || !matches!(st, crate::kinds::FileState::Missing));
        self.rows_dirty = true;
    }

    pub(crate) fn image_loaded(&mut self, key: String, result: anyhow::Result<Loaded>, cx: &mut Context<Self>) {
        let state = match result {
            Ok(l) => ImgState::Ready { image: l.image, size: l.size },
            Err(e) if e.is::<attach::Absent>() && attach::awaited(&format!("attachments/{key}")) => ImgState::Awaited,
            Err(e) => {
                crate::trace!("image {key}: {e:#}");
                ImgState::Broken(folio_i18n::tr_static!("editor-blocks-image-failed").into())
            }
        };
        self.ext.images.borrow_mut().insert(key.clone(), state);
        self.image_state_changed(&key, cx);
    }

    /// Rows showing picture `key` need new heights.
    pub(crate) fn image_state_changed(&mut self, key: &str, cx: &mut Context<Self>) {
        self.rows_dirty = true;
        for &i in &self.shown {
            let b = &self.doc.blocks[i];
            if matches!(b.kind, Kind::Image) && image_key(&image::resolve(&b.source, &b.extra).source).as_deref() == Some(key) {
                self.remeasure_block(i);
            }
        }
        cx.notify();
    }

    /// Store a pasted or dropped picture and show it as an image block.
    pub(crate) fn insert_image(&mut self, incoming: Incoming, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(writer), Some(page)) = (self.writer.clone(), self.page_id.clone()) else { return };
        if !matches!(self.state, PageState::Ready) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let w = writer.clone();
            let result = cx.background_spawn(async move { attach::store_incoming(&w, incoming).map_err(|e| format!("{e:#}")) }).await;
            this.update_in(cx, |p, window, cx| match result {
                Ok((stored, loaded)) => p.place_image(stored, loaded, &writer, page, window, cx),
                Err(e) => crate::diag::warn("attachments: could not add the image to the page", &[("error", crate::diag::text(&e))]),
            })
            .ok();
        })
        .detach();
    }

    fn place_image(
        &mut self,
        stored: attach::Stored,
        loaded: Loaded,
        writer: &crate::writer::WriterHandle,
        page: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page_id.as_deref() != Some(page.as_str()) {
            return;
        }
        self.ext.images.borrow_mut().insert(stored.hash.clone(), ImgState::Ready { image: loaded.image, size: loaded.size });
        let at = self.editing_ix().or_else(|| self.end_of_page());
        let mut new_id = String::new();
        let path = stored.path.clone();
        self.structural(window, cx, |doc, now| {
            let blank_here = at.and_then(|i| doc.blocks.get(i)).is_some_and(|b| b.kind.is_text() && text::is_blank(&b.source));
            let j = match (at, blank_here) {
                (Some(i), true) => {
                    doc.convert_to(i, Kind::Image, path, now)?;
                    i
                }
                (at, _) => {
                    let depth = at.and_then(|i| doc.blocks.get(i)).map_or(0, |b| b.depth);
                    let b = doc.new_block(Kind::Image, depth, path);
                    let j = at.map_or(0, |i| i + 1);
                    doc.insert_after(at, b, now)?;
                    j
                }
            };
            new_id = doc.blocks[j].id.clone();
            Some(crate::kinds::trailing_paragraph(doc, j, now))
        });
        attach::record_ref(writer, stored.hash, page, new_id);
    }

    /// Files let go over the page: they go where the line was (`set_tree_drop`).
    pub(crate) fn drop_files(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.ext.tree_drop.take();
        cx.notify();
        self.add_files(paths.paths().to_vec(), at, window, cx);
    }

    /// Store `paths` and show them on the page, in their order and as one change: pictures as pictures, everything else as
    /// a file. `at`: where; without it, after the block being edited (in it, if it is empty) or at the end.
    pub(crate) fn add_files(&mut self, paths: Vec<std::path::PathBuf>, at: Option<DropTarget>, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(writer), Some(page)) = (self.writer.clone(), self.page_id.clone()) else { return };
        if !matches!(self.state, PageState::Ready) {
            return;
        }
        if self.hdr.locked {
            return self.locked_notice(cx);
        }
        // The page can change while the files are read: remember the block above, not its number.
        let above = match at {
            Some(t) => t.to.checked_sub(1).and_then(|i| self.doc.blocks.get(i)).map(|b| b.uid),
            None => self.editing_ix().or_else(|| self.end_of_page()).map(|i| self.doc.blocks[i].uid),
        };
        cx.spawn_in(window, async move |this, cx| {
            let w = writer.clone();
            let (added, failed) = cx
                .background_spawn(async move {
                    let (mut added, mut failed) = (Vec::new(), 0);
                    for p in paths {
                        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                        if !folio_store::fs::is_file(&p) {
                            failed += 1;
                            continue;
                        }
                        // One that says it is a picture and cannot be shown is still a file.
                        let picture = image::is_image_name(&name).then(|| attach::store_incoming(&w, Incoming::File(p.clone())).ok()).flatten();
                        let r = match picture {
                            Some((stored, loaded)) => Ok((stored, Ok(loaded))),
                            None => attach::on_writer(&w, move |s| attach::add_any_file(s, &p)).map(|(stored, info)| (stored, Err(info))),
                        };
                        match r {
                            Ok(a) => added.push(a),
                            Err(e) => {
                                failed += 1;
                                crate::diag::warn("attachments: could not add a file to the page", &[("error", crate::diag::err(&e))]);
                            }
                        }
                    }
                    (added, failed)
                })
                .await;
            this.update_in(cx, |p, window, cx| {
                if failed > 0 {
                    cx.emit(PageEvent::Notice { message: folio_i18n::tr!("editor-blocks-files-failed", count = failed), error: true, open: None });
                }
                if p.page_id.as_deref() == Some(page.as_str()) {
                    p.place_files(added, above, at, &writer, page, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn place_files(
        &mut self,
        added: Vec<(attach::Stored, Result<Loaded, attach::FileInfo>)>,
        above: Option<u64>,
        at: Option<DropTarget>,
        writer: &crate::writer::WriterHandle,
        page: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if added.is_empty() {
            return;
        }
        let mut blocks = Vec::new();
        for (stored, what) in added {
            match what {
                Ok(l) => {
                    self.ext.images.borrow_mut().insert(stored.hash.clone(), ImgState::Ready { image: l.image, size: l.size });
                    blocks.push((stored, Kind::Image, None));
                }
                Err(info) => {
                    self.ext.k.files.borrow_mut().insert(stored.path.clone(), crate::kinds::FileState::Ready(info.clone()));
                    blocks.push((stored, Kind::Other(crate::file_block::kind_for_name(&info.name).into()), Some(info.name)));
                }
            }
        }
        // The block above may have been deleted meanwhile: at the end.
        let above = match above {
            Some(uid) => self.doc.index_of(uid).or(self.doc.blocks.len().checked_sub(1)),
            None => None,
        };
        let mut refs = Vec::new();
        self.structural(window, cx, |doc, now| {
            let depth = at.map_or_else(|| above.and_then(|i| doc.blocks.get(i)).map_or(0, |b| b.depth), |t| t.depth);
            if let Some(to) = at.and_then(|t| t.into) {
                let mut new = Vec::new();
                for (stored, kind, name) in blocks {
                    let mut b = doc.new_block(kind, 0, name.clone().unwrap_or_else(|| stored.path.clone()));
                    if name.is_some() {
                        b.extra.insert("url".into(), Value::from(stored.path.clone()));
                        b.refresh();
                    }
                    refs.push((stored.hash, b.id.clone()));
                    new.push(b);
                }
                return doc.insert_into(to, new, None, now);
            }
            let mut last = above;
            for (stored, kind, name) in blocks {
                let blank_here = at.is_none() && refs.is_empty() && kind == Kind::Image && last.and_then(|i| doc.blocks.get(i)).is_some_and(|b| b.kind.is_text() && text::is_blank(&b.source));
                let j = if let (true, Some(i)) = (blank_here, last) {
                    doc.convert_to(i, Kind::Image, stored.path.clone(), now)?;
                    i
                } else {
                    let mut b = doc.new_block(kind, depth, name.clone().unwrap_or_else(|| stored.path.clone()));
                    if name.is_some() {
                        b.extra.insert("url".into(), Value::from(stored.path.clone()));
                        b.refresh();
                    }
                    let j = last.map_or(0, |i| i + 1);
                    doc.insert_after(last, b, now)?;
                    j
                };
                refs.push((stored.hash, doc.blocks[j].id.clone()));
                last = Some(j);
            }
            Some(crate::kinds::trailing_paragraph(doc, last?, now))
        });
        self.ask_how_seen(cx, &refs.iter().map(|r| r.1.clone()).collect::<Vec<_>>());
        for (hash, id) in refs {
            attach::record_ref(writer, hash, page.clone(), id);
        }
    }

    /// Set an image block's width share (menu, resize drop). One undo step.
    pub(crate) fn set_image_width(&mut self, uid: u64, factor: f32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.index_of(uid) else { return };
        // An embed is narrower than the page until somebody says: «as wide as the page» has to be said too.
        let embed = is_embed(&self.doc.blocks[ix]);
        let stored = image::width_to_store(factor).or(embed.then_some(1.)).map(Value::from);
        let now = self.now_ms();
        if self.doc.set_extra(ix, "imageWidth", stored, now) {
            self.rows_dirty = true;
            self.remeasure_block(ix);
            self.content_changed(cx);
        }
        let _ = window;
    }

    pub(crate) fn begin_image_resize(&mut self, uid: u64, x: Pixels, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.index_of(uid) else { return };
        let b = &self.doc.blocks[ix];
        let m = self.page_metrics(cx);
        let vp = self.list_state.viewport_bounds();
        let (_, col_w) = column_geometry(&m, f32::from(vp.left()), f32::from(vp.size.width));
        let col_w = match self.slot(ix).and_then(|s| self.ext.composites.get(&self.doc.blocks[s.list].uid).map(|c| (c, s))) {
            Some(((v, _, _), s)) => v.read(cx).width_at(&self.doc.blocks[s.lead].id).unwrap_or(col_w),
            None => col_w - m.indent_per_depth * b.depth as f32,
        }
        .max(40.);
        let free = is_embed(b) && !b.extra.contains_key("imageWidth");
        let start = if free { (crate::embed_preview::THUMB_W / col_w).min(1.) } else { image::width_factor(&b.extra) };
        self.ext.resize = Some(Resize {
            uid,
            start_x: f32::from(x),
            start,
            col_w,
            current: start,
        });
        cx.notify();
    }

    fn resize_move(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(r) = self.ext.resize.as_mut() else { return };
        r.current = (r.start + (f32::from(x) - r.start_x) / r.col_w).clamp(image::MIN_WIDTH, image::MAX_WIDTH);
        let uid = r.uid;
        self.sb.cause.set(self.sb.cause.get() | CAUSE_DRAG);
        if let Some(ix) = self.doc.index_of(uid) {
            self.rows_dirty = true;
            self.remeasure_block(ix);
        }
        cx.notify();
    }

    fn resize_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(r) = self.ext.resize.take() {
            let f = (r.current * 20.).round() / 20.;
            self.set_image_width(r.uid, f, window, cx);
        }
    }

    // -- mentions of pages --------------------------------------------------------

    /// The notebook's pages changed (opened, renamed, created, trashed): chips and the `@`
    /// menu use the new list from the next frame.
    pub fn set_directory(&mut self, dir: Arc<Directory>, cx: &mut Context<Self>) {
        self.ext.dir = Some(dir);
        self.canvas_context(cx);
        cx.notify();
    }

    /// A chip was clicked.
    pub(crate) fn open_mention(&mut self, page_id: String, new_tab: bool, cx: &mut Context<Self>) {
        cx.emit(if new_tab { PageEvent::OpenPageInNewTab { page_id } } else { PageEvent::OpenPage { page_id } });
    }

    /// «Copiar enlace al bloque»: `folio://open/<page>#<block>` goes to the clipboard, with the notebook (`deep_link`); pasted in Folio it becomes
    /// a link labelled «Página › start of the block…» ([`LastBlockLink`]).
    pub(crate) fn copy_block_link(&mut self, uid: u64, cx: &mut Context<Self>) {
        let (Some(page), Some(ix)) = (self.page_id().map(str::to_string), self.doc.index_of(uid)) else { return };
        let b = &self.doc.blocks[ix];
        if b.id.is_empty() {
            return;
        }
        let uri = crate::deep_link::outside(&page, Some(&b.id));
        let text = if b.kind.is_text() { b.display().to_string() } else { String::new() };
        let label = mention::block_label(&self.title, &text);
        cx.set_global(LastBlockLink { uri: uri.clone(), label });
        crate::selection::port(cx).write(gpui::ClipboardItem::new_string(uri), cx);
        cx.emit(PageEvent::Notice { message: tr!("editor-blocks-menu-link-copied"), error: false, open: None });
    }

    /// A link to a page, or to one of its blocks (the page opens there and the block glows).
    pub(crate) fn open_link_target(&mut self, page_id: String, block: Option<String>, new_tab: bool, cx: &mut Context<Self>) {
        match block {
            Some(block) => cx.emit(PageEvent::OpenBlock { page_id, block, new_tab }),
            None => self.open_mention(page_id, new_tab, cx),
        }
    }

    /// Ctrl+click on a folded link of the block being edited: a mention opens its page in a new
    /// tab; a web or mail address opens in the system's handler.
    pub(crate) fn open_edited_link(&mut self, url: &str, cx: &mut Context<Self>) {
        if let Some((id, block)) = mention::target_of(url) {
            self.open_link_target(id, block, true, cx);
        } else {
            crate::follow::open_outside(url, cx);
        }
    }

    /// A press on a link of a text that is not being edited: whether it was followed.
    pub(crate) fn press_link(&mut self, url: &str, m: &gpui::Modifiers, cx: &mut Context<Self>) -> bool {
        if !crate::follow::follows(url, m, !self.hdr.locked) {
            return false;
        }
        match mention::target_of(url) {
            Some((id, block)) => self.open_link_target(id, block, crate::follow::held(m), cx),
            None => return crate::follow::open_outside(url, cx),
        }
        true
    }

    // -- the slash menu ------------------------------------------------------------

    pub(crate) fn close_slash(&mut self, cx: &mut Context<Self>) {
        if self.ext.slash.take().is_none() {
            return;
        }
        self.ext.mention_seq += 1;
        if let Some((e, _)) = &self.editor {
            e.update(cx, |e, _| e.set_menu_open(false));
        }
        let hold = tokens(cx).motion_fast;
        self.ext.slash_presence.set(false, hold, cx);
    }

    /// Look at the edited text and open, update or close the menu.
    pub(crate) fn refresh_slash(&mut self, cx: &mut Context<Self>) {
        let (Some(uid), Some((text, sel))) = (self.editing, self.editor_state(cx)) else {
            self.close_slash(cx);
            return;
        };
        // A paste offer lives until the next edit or caret move.
        if matches!(self.ext.slash.as_ref().map(|s| &s.mode), Some(PopMode::Url(_))) {
            self.close_slash(cx);
        }
        self.quill_refresh_on(cx);
        let ok_kind = self.doc.index_of(uid).is_some_and(|i| self.doc.blocks[i].kind.is_text());
        let can = ok_kind && !self.editing_title && sel.is_empty();
        let trig = if can { slash::trigger(&text, sel.end).map(|(s, q)| (s, q, PopMode::Slash)) } else { None };
        let trig = trig.or_else(|| {
            if can && self.ext.dir.is_some() { mention::trigger(&text, sel.end).map(|(s, q)| (s, q, PopMode::Mention)) } else { None }
        });
        match (trig, self.ext.slash.as_mut()) {
            (Some((start, query, mode)), Some(s)) if s.uid == uid && s.start == start && s.mode == mode => {
                if s.query != query {
                    s.query = query.clone();
                    s.selected = 0;
                    cx.notify();
                    if mode == PopMode::Mention {
                        self.search_pages(query, cx);
                    }
                }
            }
            (Some((start, query, mode)), _) => {
                let hits = Vec::new();
                self.ext.slash = Some(SlashState { uid, start, query: query.clone(), selected: 0, mode: mode.clone(), hits, blocks: None });
                if mode == PopMode::Mention {
                    self.search_pages(query, cx);
                }
                self.show_popup(cx);
            }
            (None, _) => self.close_slash(cx),
        }
    }

    /// Mount the menu (animated) and let the editor route Up/Down/Enter/Esc to it.
    fn show_popup(&mut self, cx: &mut Context<Self>) {
        if let Some((e, _)) = &self.editor {
            e.update(cx, |e, _| e.set_menu_open(true));
        }
        let hold = tokens(cx).motion_fast;
        if self.ext.slash_presence.is_open() {
            self.ext.slash_presence.set(false, Duration::ZERO, cx);
        }
        self.ext.slash_presence.set(true, hold, cx);
        cx.notify();
    }

    /// Search the notebook's titles off the UI thread; the answer fills the `@` menu.
    fn search_pages(&mut self, query: String, cx: &mut Context<Self>) {
        let Some(dir) = self.ext.dir.clone() else { return };
        self.ext.mention_seq += 1;
        let seq = self.ext.mention_seq;
        if let Some((page_q, block_q)) = mention::split_block_query(&query) {
            self.search_blocks(dir, query.clone(), page_q.to_string(), block_q.to_string(), seq, cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            let q = query.clone();
            let hits = cx.background_spawn(async move { dir.search(&q, mention::MAX_HITS) }).await;
            this.update(cx, |p, cx| {
                if p.ext.mention_seq != seq {
                    return;
                }
                if let Some(s) = p.ext.slash.as_mut().filter(|s| s.mode == PopMode::Mention && s.query == query) {
                    s.blocks = None;
                    // Three words that match nothing were most likely ordinary text after an `@`.
                    let none = hits.is_empty() && query.chars().filter(|c| c.is_whitespace()).count() >= 3;
                    s.hits = hits;
                    s.selected = s.selected.min(s.hits.len());
                    if none {
                        p.close_slash(cx);
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// `@Título#…`: the page whose title is that (or the best match) and its blocks matching what follows.
    /// The page is read through the writer once and kept while the menu asks about it.
    fn search_blocks(&mut self, dir: Arc<Directory>, query: String, page_q: String, block_q: String, seq: u64, cx: &mut Context<Self>) {
        let hits = dir.search(&page_q, mention::MAX_HITS);
        let Some(hit) = hits.iter().find(|h| h.title.trim().eq_ignore_ascii_case(&page_q)).or(hits.first()).cloned() else {
            if let Some(s) = self.ext.slash.as_mut() {
                s.blocks = Some((String::new(), page_q, Vec::new()));
                cx.notify();
            }
            return;
        };
        let cached = self.ext.mention_page.as_ref().filter(|(id, _)| *id == hit.id).map(|(_, b)| b.clone());
        let writer = self.writer.clone();
        cx.spawn(async move |this, cx| {
            let blocks = match (cached, writer) {
                (Some(b), _) => b,
                (None, Some(w)) => {
                    let pid = hit.id.clone();
                    let rx = w.run_job("mention-blocks", move |s| s.load_blocks(&pid));
                    match cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await {
                        Ok(Ok(b)) => Arc::new(b),
                        _ => Arc::new(Vec::new()),
                    }
                }
                (None, None) => Arc::new(Vec::new()),
            };
            let choices = mention::block_choices(&blocks, &block_q);
            this.update(cx, |p, cx| {
                p.ext.mention_page = Some((hit.id.clone(), blocks));
                if p.ext.mention_seq != seq {
                    return;
                }
                if let Some(s) = p.ext.slash.as_mut().filter(|s| s.mode == PopMode::Mention && s.query == query) {
                    s.blocks = Some((hit.id.clone(), hit.title.clone(), choices));
                    s.selected = 0;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Debug builds only: with `FOLIO_TEST_PASTE_URL=<url>` set, typing `<<paste>>` in a block acts as
    /// if that URL had been pasted there (the system clipboard is never touched, so this is how the
    /// paste menu is exercised by input). The marker text is what the choice replaces.
    #[cfg(debug_assertions)]
    pub(crate) fn debug_paste_hook(&mut self, cx: &mut Context<Self>) {
        let Ok(url) = std::env::var("FOLIO_TEST_PASTE_URL") else { return };
        // `FOLIO_TEST_PASTE_EMPTY`: offer on a block that an edit has just emptied, which is
        // the state a real paste finds (the offer is only made on an empty block).
        let on_empty = std::env::var_os("FOLIO_TEST_PASTE_EMPTY").is_some();
        if self.editor_state(cx).is_some_and(|(t, _)| t == "<<paste>>" || (on_empty && t.is_empty())) {
            self.offer_url(url, cx);
            if let Some(s) = self.ext.slash.as_mut() {
                s.start = 0;
            }
        }
    }

    /// A bare URL was pasted into an empty block: offer what can be made of it.
    pub(crate) fn offer_url(&mut self, url: String, cx: &mut Context<Self>) {
        let Some(uid) = self.editing else { return };
        let Some((_, sel)) = self.editor_state(cx) else { return };
        self.ext.slash = Some(SlashState { uid, start: sel.start, query: String::new(), selected: 0, mode: PopMode::Url(url), hits: Vec::new(), blocks: None });
        self.show_popup(cx);
    }

    /// The entries of the open menu.
    pub(crate) fn popup_items(&self) -> Vec<PopItem> {
        let Some(s) = self.ext.slash.as_ref() else { return Vec::new() };
        match &s.mode {
            // Quill's commands only while Quill is on
            PopMode::Slash => slash::filter_where(slash::registry(), &s.query, &self.ext.slash_recent, |c| (self.quill.on || !slash::needs_quill(&c.id)) && (self.quill.draws || slash::SlashAction::of_id(&c.id) != Some(SlashAction::QuillImage)))
                .into_iter()
                .map(|it| PopItem { label: it.label().to_string(), icon: it.icon, act: PopAct::Slash(it.id().to_string()) })
                .collect(),
            PopMode::Mention if s.blocks.is_some() => {
                let (page, title, blocks) = s.blocks.as_ref().unwrap();
                blocks
                    .iter()
                    .map(|b| PopItem {
                        label: mention::block_label(title, &b.text),
                        icon: match b.heading {
                            Some(1) => IconName::Heading1,
                            Some(2) => IconName::Heading2,
                            Some(_) => IconName::Heading3,
                            None => IconName::AlignLeft,
                        },
                        act: PopAct::MentionBlock { page: page.clone(), title: title.clone(), block: b.id.clone(), text: b.text.clone() },
                    })
                    .collect()
            }
            PopMode::Mention => {
                let mut v: Vec<PopItem> = s
                    .hits
                    .iter()
                    .map(|h| {
                        let t = if h.title.trim().is_empty() { tr!("common-untitled") } else { h.title.trim().to_string() };
                        let label = folio_core::icon::named(h.emoji.as_deref(), &t);
                        PopItem { label, icon: IconName::FileText, act: PopAct::Mention { id: h.id.clone(), title: h.title.clone() } }
                    })
                    .collect();
                let q = s.query.trim();
                if !q.is_empty() && self.writer.is_some() {
                    v.push(PopItem { label: tr!("editor-blocks-menu-create-page", name = q), icon: IconName::Plus, act: PopAct::CreatePage(q.to_string()) });
                }
                v
            }
            PopMode::Url(url) => paste::choices(url)
                .into_iter()
                .map(|c| match c {
                    paste::Choice::Link => PopItem { label: tr!("editor-blocks-menu-paste-link"), icon: IconName::Link, act: PopAct::Url(c) },
                    paste::Choice::Titled => PopItem { label: tr!("editor-blocks-menu-paste-titled"), icon: IconName::Link, act: PopAct::Url(c) },
                    paste::Choice::Image => PopItem { label: tr!("editor-blocks-menu-paste-image"), icon: IconName::Image, act: PopAct::Url(c) },
                    paste::Choice::Bookmark => PopItem { label: tr!("editor-blocks-menu-paste-bookmark"), icon: IconName::Link, act: PopAct::Url(c) },
                    paste::Choice::Embed => PopItem { label: tr!("editor-blocks-menu-paste-embed"), icon: IconName::Play, act: PopAct::Url(c) },
                    paste::Choice::Page => PopItem { label: tr!("editor-blocks-menu-paste-page"), icon: IconName::FileText, act: PopAct::Url(c) },
                    paste::Choice::Text => PopItem { label: tr!("editor-blocks-menu-paste-text"), icon: IconName::Type, act: PopAct::Url(c) },
                    paste::Choice::PageEmbed => PopItem { label: tr!("editor-blocks-menu-paste-page-embed"), icon: IconName::BookOpen, act: PopAct::Url(c) },
                    paste::Choice::Mention => PopItem { label: tr!("editor-blocks-menu-paste-mention"), icon: IconName::AtSign, act: PopAct::Url(c) },
                })
                .collect(),
        }
    }

    pub(crate) fn on_menu_key(&mut self, key: MenuKey, window: &mut Window, cx: &mut Context<Self>) {
        let items = self.popup_items();
        let Some(s) = self.ext.slash.as_mut() else { return };
        match key {
            MenuKey::Up if !items.is_empty() => {
                s.selected = (s.selected + items.len() - 1) % items.len();
                cx.notify();
            }
            MenuKey::Down if !items.is_empty() => {
                s.selected = (s.selected + 1) % items.len();
                cx.notify();
            }
            MenuKey::Accept => match items.into_iter().nth(s.selected) {
                Some(it) => self.apply_popup(it.act, window, cx),
                None => self.close_slash(cx),
            },
            MenuKey::Close => self.close_slash(cx),
            _ => {}
        }
    }

    /// Carry out a chosen entry of whichever menu is open.
    pub(crate) fn apply_popup(&mut self, act: PopAct, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            PopAct::Slash(id) => self.apply_slash(&id, window, cx),
            PopAct::Mention { id, title } => {
                let md = mention::markdown(&title, &id);
                self.replace_trigger_text(md, window, cx);
            }
            PopAct::MentionBlock { page, title, block, text } => {
                let md = paste::link_markdown(&mention::block_label(&title, &text), &mention::block_uri(&page, &block));
                self.replace_trigger_text(format!("{md} "), window, cx);
            }
            PopAct::CreatePage(title) => self.create_mention_page(title, window, cx),
            PopAct::Url(choice) => {
                let Some(PopMode::Url(url)) = self.ext.slash.as_ref().map(|s| s.mode.clone()) else { return };
                if let Some(id) = paste::page_link(&url) {
                    let title = self.ext.dir.as_ref().and_then(|d| d.get(&id)).map(|e| e.title.clone()).unwrap_or_default();
                    match choice {
                        paste::Choice::PageEmbed => self.link_to_embed(id, window, cx),
                        paste::Choice::Mention => self.replace_trigger_text(mention::markdown(&title, &id), window, cx),
                        _ => {
                            let label = if title.trim().is_empty() { tr!("common-untitled") } else { title.trim().to_string() };
                            self.replace_trigger_text(paste::link_markdown(&label, &folio_store::links::folio_page_uri(&id)), window, cx)
                        }
                    }
                    return;
                }
                match paste::text_for(choice, &url) {
                    Some(md) => {
                        self.replace_trigger_text(md.clone(), window, cx);
                        if choice == paste::Choice::Titled {
                            self.title_of_link(md, url, window, cx);
                        }
                    }
                    None if choice == paste::Choice::Bookmark => self.url_to_bookmark(url, window, cx),
                    None if choice == paste::Choice::Embed => self.url_to_embed(url, window, cx),
                    None if choice == paste::Choice::Page => self.url_to_page(url, window, cx),
                    None => self.url_to_image(url, window, cx),
                }
            }
        }
    }

    /// Replace the text from the menu's trigger to the caret with `md` (one undo step).
    pub(crate) fn replace_trigger_text(&mut self, md: String, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(ix), Some((text, sel)), Some(s)) = (self.editing_ix(), self.editor_state(cx), self.ext.slash.as_ref()) else {
            self.close_slash(cx);
            return;
        };
        let start = text::clamp_char(&text, s.start.min(text.len()));
        let end = text::clamp_char(&text, sel.end.clamp(start, text.len()));
        self.close_slash(cx);
        let uid = self.doc.blocks[ix].uid;
        let new = format!("{}{md}{}", &text[..start], &text[end..]);
        let pos = start + md.len();
        self.structural(window, cx, move |doc, now| {
            doc.edit_text(ix, &new, sel, pos..pos, false, now);
            Some(Edited { caret: Caret { uid, sel: pos..pos } })
        });
    }

    /// A link just pasted says the name of its web once it is known, unless the user has touched it.
    fn title_of_link(&mut self, md: String, url: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(uid) = self.editing else { return };
        cx.spawn_in(window, async move |this, cx| {
            let asked = url.clone();
            let Some(title) = cx.background_spawn(async move { crate::embed_preview::title(&asked) }).await else { return };
            this.update_in(cx, |p, window, cx| {
                let Some(ix) = p.doc.index_of(uid) else { return };
                let text = p.doc.blocks[ix].source.clone();
                let Some(at) = text.find(&md) else { return };
                let named = paste::link_markdown(&title, &url);
                let new = format!("{}{named}{}", &text[..at], &text[at + md.len()..]);
                let writing = p.editing == Some(uid);
                let sel = p.editor_state(cx).filter(|_| writing).map_or(0..0, |s| s.1);
                let moved = |i: usize| if i >= at + md.len() { i - md.len() + named.len() } else { i.min(at) };
                let (old_sel, new_sel) = (sel.clone(), moved(sel.start)..moved(sel.end));
                let edit = move |doc: &mut Doc, now: u64| {
                    let ix = doc.index_of(uid)?;
                    doc.edit_text(ix, &new, old_sel, new_sel.clone(), false, now);
                    Some(Edited { caret: Caret { uid, sel: new_sel } })
                };
                if writing {
                    p.structural(window, cx, edit);
                } else {
                    let old = p.visible_uids();
                    let now = p.now_ms();
                    if edit(&mut p.doc, now).is_some() {
                        p.sync_rows(&old);
                        p.remeasure_uid(uid);
                        p.content_changed(cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// «Guardar como página»: the block shows a progress line while a background thread downloads the article and
    /// makes the subpage; then the line becomes a link to it (or to the web, if it failed).
    fn url_to_page(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(uid), Some(writer)) = (self.editing, self.writer.clone()) else {
            self.close_slash(cx);
            return;
        };
        let parent = self.page_id.clone();
        self.replace_trigger_text(web_saving(), window, cx);
        let u = url.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx.background_spawn(async move { crate::web_save::save_web_page(&writer, parent.as_deref(), &u, &|| false) }).await;
            this.update_in(cx, |p, window, cx| p.finish_web_save(uid, url, r, window, cx)).ok();
        })
        .detach();
    }

    /// The download ended: swap the progress line (if it is still there) for the result and tell the user.
    fn finish_web_save(&mut self, uid: u64, url: String, r: Result<crate::web_save::Saved, String>, window: &mut Window, cx: &mut Context<Self>) {
        let (md, notice) = match &r {
            Ok(s) => {
                cx.emit(PageEvent::PageCreated);
                (mention::markdown(&s.title, &s.id).trim_end().to_string(), PageEvent::Notice { message: tr!("editor-blocks-saved-as-page"), error: false, open: Some(s.id.clone()) })
            }
            Err(m) => (paste::text_for(paste::Choice::Link, &url).unwrap_or(url), PageEvent::Notice { message: m.clone(), error: true, open: None }),
        };
        if let Some(ix) = self.doc.index_of(uid)
            && is_web_saving(&self.doc.blocks[ix].source)
        {
            let end = self.doc.blocks[self.doc.index_of(uid).unwrap_or(ix)].source.len();
            let pos = md.len();
            let edit = move |doc: &mut Doc, now: u64| {
                let ix = doc.index_of(uid)?;
                doc.edit_text(ix, &md, 0..end, pos..pos, false, now);
                Some(Edited { caret: Caret { uid, sel: pos..pos } })
            };
            if self.editing == Some(uid) {
                self.structural(window, cx, edit);
            } else {
                // The user went on writing elsewhere: change the line without taking the caret.
                let old = self.visible_uids();
                let now = self.now_ms();
                if edit(&mut self.doc, now).is_some() {
                    self.sync_rows(&old);
                    self.remeasure_uid(uid);
                    self.content_changed(cx);
                }
            }
        }
        cx.emit(notice);
        cx.notify();
    }

    /// The pasted URL becomes a picture block (this empty block is converted).
    fn url_to_image(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.editing_ix() else { return };
        self.close_slash(cx);
        self.structural(window, cx, move |doc, now| {
            doc.convert_to(ix, Kind::Image, url, now)?;
            Some(crate::kinds::trailing_paragraph(doc, ix, now))
        });
    }

    /// `/subpágina`: a new page under this one, its link where the command was typed, and the page opened to name it.
    fn create_child_page(&mut self, uid: u64, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(writer), Some(parent)) = (self.writer.clone(), self.page_id.clone()) else { return };
        let rx = writer.create_page(Some(&parent), "");
        cx.spawn_in(window, async move |this, cx| {
            let reply = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update_in(cx, |p, window, cx| {
                let meta = match reply {
                    Ok(Ok(m)) => m,
                    Ok(Err(e)) => return cx.emit(PageEvent::Notice { message: tr!("shell-app-page-create-failed", error = e.to_string()), error: true, open: None }),
                    Err(_) => return cx.emit(PageEvent::Notice { message: tr!("shell-app-page-create-timeout"), error: true, open: None }),
                };
                // The user may have gone to another page meanwhile: the new one is in the tree all the same.
                if p.page_id.as_deref() == Some(parent.as_str()) {
                    let id = meta.id.clone();
                    p.structural(window, cx, move |doc, now| {
                        let ix = doc.index_of(uid)?;
                        let j = if text::is_blank(&doc.blocks[ix].source) {
                            crate::kinds::replace_with(doc, ix, "child_page", id, &|_| {}, now)?
                        } else {
                            crate::kinds::insert_kind(doc, Some(ix), "child_page", id, &|_| {}, now)?
                        };
                        Some(crate::kinds::trailing_paragraph(doc, j, now))
                    });
                }
                cx.emit(PageEvent::ChildCreated { page_id: meta.id });
            })
            .ok();
        })
        .detach();
    }

    /// "Crear página «x»": make the page (top level), then write the mention where the `@x` was.
    fn create_mention_page(&mut self, title: String, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(writer), Some(s)) = (self.writer.clone(), self.ext.slash.as_ref()) else {
            self.close_slash(cx);
            return;
        };
        let (uid, start, typed) = (s.uid, s.start, s.query.clone());
        self.close_slash(cx);
        let rx = writer.create_page(None, &title);
        cx.spawn_in(window, async move |this, cx| {
            let reply = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update_in(cx, |p, window, cx| {
                let Ok(Ok(meta)) = reply else { return };
                cx.emit(PageEvent::PageCreated);
                // Still where it was left? Then the typed `@query` becomes the mention.
                let md = mention::markdown(&meta.title, &meta.id);
                let Some(ix) = p.doc.index_of(uid) else { return };
                let cur = p.doc.blocks[ix].source.clone();
                let tail = format!("@{typed}");
                if !cur.get(start..).is_some_and(|t| t.starts_with(&tail)) {
                    return;
                }
                let end = start + tail.len();
                let new = format!("{}{md}{}", &cur[..start], &cur[end..]);
                let pos = start + md.len();
                p.structural(window, cx, move |doc, now| {
                    let ix = doc.index_of(uid)?;
                    doc.edit_text(ix, &new, start..end, pos..pos, false, now);
                    Some(Edited { caret: Caret { uid, sel: pos..pos } })
                });
            })
            .ok();
        })
        .detach();
    }

    /// A command of the `/` menu for an empty block, as if it had been chosen there.
    pub(crate) fn ask_slash(&mut self, uid: u64, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.start_editing(uid, 0..0, false, true, window, cx);
        self.ext.slash = Some(SlashState { uid, start: 0, query: String::new(), selected: 0, mode: PopMode::Slash, hits: Vec::new(), blocks: None });
        self.apply_slash(id, window, cx);
    }

    /// Carry out a chosen entry: the `/query` text is removed and the block converted or a block inserted.
    pub(crate) fn apply_slash(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if slash::needs_quill(id) {
            self.quill_slash(id, window, cx);
            return;
        }
        if self.apply_kind_slash(id, window, cx) {
            return;
        }
        let Some(action) = SlashAction::of_id(id) else {
            // Nothing in this app carries it out (a command whose extension is gone).
            self.close_slash(cx);
            return;
        };
        let (Some(ix), Some((text, sel)), Some(s)) = (self.editing_ix(), self.editor_state(cx), self.ext.slash.as_ref()) else {
            self.close_slash(cx);
            return;
        };
        let start = s.start.min(text.len());
        self.close_slash(cx);
        *self.ext.slash_recent.entry(id.to_string()).or_insert(0) += 1;
        let end = sel.end.clamp(start, text.len());
        let rest = format!("{}{}", &text[..start], &text[end..]);
        let uid = self.doc.blocks[ix].uid;
        let caret_start = Caret { uid, sel: sel.clone() };
        let at0 = Caret { uid, sel: start..start };
        let text_kind = match action {
            SlashAction::Paragraph => Some(Kind::Paragraph),
            SlashAction::H1 => Some(Kind::H1),
            SlashAction::H2 => Some(Kind::H2),
            SlashAction::H3 => Some(Kind::H3),
            SlashAction::Quote => Some(Kind::Quote),
            SlashAction::Callout => Some(Kind::Callout { icon: None }),
            SlashAction::Bullet => Some(Kind::Bullet),
            SlashAction::Numbered => Some(Kind::Numbered(1)),
            SlashAction::Todo => Some(Kind::Todo),
            SlashAction::Toggle => Some(Kind::Toggle),
            _ => None,
        };
        match action {
            SlashAction::MentionPage => {
                // The `/query` becomes an `@`, and that opens its menu.
                let new = format!("{}@{}", &text[..start], &text[end..]);
                let pos = start + 1;
                self.structural(window, cx, move |doc, now| {
                    doc.edit_text(ix, &new, sel, pos..pos, false, now);
                    Some(Edited { caret: Caret { uid, sel: pos..pos } })
                });
                self.refresh_slash(cx);
                return;
            }
            SlashAction::Convert | SlashAction::ChildPage | SlashAction::Synced => {
                let new = rest.clone();
                self.structural(window, cx, move |doc, now| {
                    doc.edit_text(ix, &new, sel, start..start, false, now);
                    Some(Edited { caret: at0 })
                });
                if action == SlashAction::Convert {
                    let at = self.ext.slash_anchor;
                    self.open_block_menu(uid, MenuKind::Convert, at, cx);
                } else if action == SlashAction::Synced {
                    self.sync_block(uid, cx);
                } else {
                    self.create_child_page(uid, window, cx);
                }
                return;
            }
            _ => {}
        }
        let now_text = rest.clone();
        self.structural(window, cx, move |doc, now| match action {
            _ if text_kind.is_some() => doc.convert(ix, text_kind.unwrap(), false, Some(now_text), caret_start, at0, now),
            SlashAction::InsertDate => {
                let secs = web_time::SystemTime::now()
                    .duration_since(web_time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                let date = slash::date_text(secs);
                let new = format!("{}{date}{}", &text[..start], &text[end..]);
                let pos = start + date.len();
                doc.edit_text(ix, &new, sel, pos..pos, false, now);
                Some(Edited { caret: Caret { uid, sel: pos..pos } })
            }
            SlashAction::InlineEquation => {
                let new = format!("{}\\(\\){}", &text[..start], &text[end..]);
                let pos = start + 2;
                doc.edit_text(ix, &new, sel, pos..pos, false, now);
                Some(Edited { caret: Caret { uid, sel: pos..pos } })
            }
            SlashAction::DuplicatePrev => {
                let src = ix.checked_sub(1)?;
                if text::is_blank(&now_text) {
                    doc.duplicate_to(src, ix, true, now)
                } else {
                    doc.edit_text(ix, &now_text, sel, start..start, false, now);
                    doc.duplicate_to(src, ix, false, now)
                }
            }
            SlashAction::Divider | SlashAction::Code | SlashAction::Table | SlashAction::Image | SlashAction::Equation | SlashAction::Mermaid => {
                let (kind, payload) = match action {
                    SlashAction::Divider => (Kind::Divider, String::new()),
                    SlashAction::Code => (Kind::Code { language: None }, String::new()),
                    SlashAction::Equation => (Kind::Other("equation".into()), crate::formula_view::EQUATION_SEED.to_string()),
                    SlashAction::Mermaid => (Kind::Other("mermaid".into()), crate::formula_view::mermaid_seed()),
                    SlashAction::Table => (Kind::Table, Table::empty(2, 2).encode()),
                    _ => (Kind::Image, String::new()),
                };
                let j = if text::is_blank(&now_text) {
                    doc.convert_to(ix, kind, payload, now)?;
                    ix
                } else {
                    doc.edit_text(ix, &now_text, sel, start..start, false, now);
                    let depth = doc.blocks[ix].depth;
                    let b = doc.new_block(kind, depth, payload);
                    doc.insert_after(Some(ix), b, now)?;
                    ix + 1
                };
                if matches!(action, SlashAction::Equation | SlashAction::Mermaid) {
                    // The seed is selected, ready to be typed over.
                    let len = doc.blocks[j].source.len();
                    Some(Edited { caret: Caret { uid: doc.blocks[j].uid, sel: 0..len } })
                } else if matches!(action, SlashAction::Table | SlashAction::Code) {
                    // Tables and code are typed into straight away.
                    Some(Edited { caret: Caret { uid: doc.blocks[j].uid, sel: 0..0 } })
                } else {
                    Some(crate::kinds::trailing_paragraph(doc, j, now))
                }
            }
            _ => None,
        });
    }

    fn render_slash(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let s = self.ext.slash.as_ref()?;
        if !self.ext.slash_presence.mounted() {
            return None;
        }
        let t = tokens(cx).clone();
        let items = self.popup_items();
        let mut menu = Menu::new().width(t.menu_width + t.space_8);
        if items.is_empty() {
            menu = menu.entry(MenuLabel::new(match s.mode {
                PopMode::Mention => tr!("editor-blocks-menu-type-page-name"),
                _ => tr!("editor-blocks-no-results"),
            }));
        } else {
            let range = slash::window(items.len(), s.selected, 9);
            for i in range {
                let it = &items[i];
                let act = it.act.clone();
                menu = menu.entry(
                    folio_ui::overlays::MenuItem::new(it.label.clone())
                        .id(("slash", i))
                        .icon(it.icon)
                        .selected(i == s.selected)
                        .on_click(cx.listener(move |this, _, window, cx| this.apply_popup(act.clone(), window, cx))),
                );
            }
        }
        let pos = self
            .editor
            .as_ref()
            .and_then(|(e, _)| e.read(cx).caret_bounds())
            .map(|b| point(b.left(), b.bottom() + t.space_1))
            .unwrap_or(self.ext.slash_anchor);
        let epoch = self.ext.slash_presence.epoch();
        // A press on an entry must not take the focus: the editor would see itself blurred,
        // end the edit and close this menu before the button is released.
        let wrapper = div()
            .occlude()
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(menu);
        let body = if self.ext.slash_presence.is_open() {
            pop_in(wrapper, replay_id("slash-in", epoch), &t).into_any_element()
        } else {
            leave(wrapper, replay_id("slash-out", epoch), &t, Edge::Bottom, px(6.)).into_any_element()
        };
        Some(
            deferred(anchored().position(pos).anchor(Anchor::TopLeft).snap_to_window_with_margin(Edges::all(t.space_2)).child(body))
                .with_priority(1)
                .into_any_element(),
        )
    }

    // -- dragging blocks --------------------------------------------------------------

    pub(crate) fn begin_block_drag(&mut self, uid: u64, cx: &mut Context<Self>) {
        let Some(from) = self.doc.index_of(uid) else { return };
        let roots = self.group_for(uid);
        self.ext.drag = Some(DragState { uid, from, roots, target: None, held_at: 0. });
        cx.notify();
    }

    /// A finger has the block by any place of it, not by its grip: how deep it goes counts from there.
    pub(crate) fn hold_block_at(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let m = self.page_metrics(cx);
        let vp = self.list_state.viewport_bounds();
        let (left, _) = column_geometry(&m, f32::from(vp.left()), f32::from(vp.size.width));
        if let Some(d) = &mut self.ext.drag {
            d.held_at = f32::from(x) - left - self.doc.blocks[d.from].depth as f32 * m.indent_per_depth;
        }
    }

    /// Find where the pointer would drop the dragged block.
    fn drag_move(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(d) = self.ext.drag.as_ref() else { return };
        let (uid, from, roots, held_at) = (d.uid, d.from, d.roots.clone(), d.held_at);
        let Some(target) = self.drop_target_at(point(pos.x - px(held_at), pos.y), cx) else { return };
        self.ext.drag = Some(DragState { uid, from, roots, target: Some(target), held_at });
        self.sb.cause.set(self.sb.cause.get() | CAUSE_OURS | CAUSE_DRAG);
        cx.notify();
    }

    /// Where a block dropped at `pos` would land (scrolling the page when `pos` is near its edges).
    fn drop_target_at(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) -> Option<DropTarget> {
        let m = self.page_metrics(cx);
        let vp = self.list_state.viewport_bounds();
        // Near the edges the page scrolls under the pointer.
        let y = f32::from(pos.y);
        let (top, bottom) = (f32::from(vp.top()), f32::from(vp.bottom()));
        if y < top + 36. {
            self.list_state.scroll_by(px(-((top + 36. - y).min(40.)) / 2.));
        } else if y > bottom - 36. {
            self.list_state.scroll_by(px(((y - (bottom - 36.)).min(40.)) / 2.));
        }
        if let Some(t) = self.drop_in_column(pos, cx) {
            return Some(t);
        }
        let first = self.list_state.logical_scroll_top().item_ix;
        let (col_left, col_w) = column_geometry(&m, f32::from(vp.left()), f32::from(vp.size.width));
        let n_rows = self.visible.len() + 2;
        let mut hit: Option<(usize, bool, f32)> = None; // (visible position, after?, line y)
        for row in first..n_rows.min(first + 80) {
            let Some(b) = self.list_state.bounds_for_item(row) else { break };
            let (bt, bb) = (f32::from(b.top()), f32::from(b.bottom()));
            if y < bb || row + 1 == n_rows {
                if row < 1 {
                    hit = Some((0, false, bt.max(top)));
                } else if row > self.visible.len() {
                    hit = Some((self.visible.len(), false, bt));
                } else {
                    let after = y > (bt + bb) / 2.;
                    hit = Some((row - 1, after, if after { bb } else { bt }));
                }
                break;
            }
        }
        let (vpos, after, line_y) = hit?;
        let to = if after {
            self.visible.get(vpos + 1).copied().unwrap_or(self.doc.blocks.len())
        } else {
            self.visible.get(vpos).copied().unwrap_or(self.doc.blocks.len())
        };
        // (under columns that hold blocks, one level deeper is inside them)
        let above = self.visible.partition_point(|&i| i < to).checked_sub(1).map(|p| &self.doc.blocks[self.visible[p]]);
        let max_depth = above.map_or(0, |b| b.depth + u32::from(!crate::columns::holds(b)));
        let depth = drop_depth(f32::from(pos.x), col_left, m.indent_per_depth, max_depth);
        let x = col_left + depth as f32 * m.indent_per_depth;
        Some(DropTarget { to, depth, y: line_y, x, width: (col_w - depth as f32 * m.indent_per_depth).max(40.), into: None })
    }

    // -- a sidebar page dropped on the text ---------------------------------------------------------

    /// A page of the sidebar is held over this page (`Some`) or left it (`None`): show where it would go.
    /// (`dragged`: the page held; over itself nothing shows.)
    pub(crate) fn set_tree_drop(&mut self, at: Option<Point<Pixels>>, dragged: &str, cx: &mut Context<Self>) {
        let target = match at {
            Some(p) if !self.hdr.locked && self.page_id.as_deref() != Some(dragged) => self.drop_target_at(p, cx),
            _ => None,
        };
        // A link lands as a sibling of the block above, never nested under it (the pointer comes from the
        // sidebar, so its x says nothing about depth).
        let ind = self.page_metrics(cx).indent_per_depth;
        let target = target.map(|mut t| {
            if t.into.is_some() {
                return t;
            }
            let d = t.to.checked_sub(1).and_then(|i| self.doc.blocks.get(i)).map_or(0, |b| b.depth).min(t.depth);
            let shift = (t.depth - d) as f32 * ind;
            (t.depth, t.x, t.width) = (d, t.x - shift, t.width + shift);
            t
        });
        if self.ext.tree_drop.is_none() && target.is_some() {
            self.ext.tree_drop_epoch += 1;
        }
        if target.is_some() {
            self.sb.cause.set(self.sb.cause.get() | CAUSE_OURS | CAUSE_DRAG);
        }
        self.ext.tree_drop = target;
        cx.notify();
    }

    /// The sidebar page `id` was let go over this page: a paragraph with a link to it (an `@` mention)
    /// goes where the line was, or, with `embed`, a «Página incrustada». Not onto the page itself.
    pub(crate) fn drop_tree_page(&mut self, id: &str, title: &str, embed: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.ext.tree_drop.take() else { return };
        cx.notify();
        if self.page_id.as_deref() == Some(id) {
            return;
        }
        let (kind, text) = if embed {
            (Kind::Other(crate::page_embed_data::KIND.into()), crate::page_embed_data::EmbedSpec::for_page(id, &crate::page_embed_data::Part::Whole).encode())
        } else {
            (Kind::Paragraph, mention::markdown(title, id).trim_end().to_string())
        };
        self.structural(window, cx, move |doc, now| {
            let b = doc.new_block(kind, t.depth, text);
            if let Some(to) = t.into {
                return doc.insert_into(to, vec![b], None, now);
            }
            doc.insert_after(t.to.checked_sub(1), b, now)
        });
    }

    /// An invisible layer over the page that tells the sidebar, each frame, that pages can be dropped here.
    pub(crate) fn tree_drop_zone(&self, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity().downgrade();
        let open = self.page_id.is_some();
        canvas(|_, _, _| (), move |_, _, _, _| {
            if open {
                PAGE_ZONES.with(|z| z.borrow_mut().push(me.clone()));
            }
        })
        .absolute()
        .size_0()
        .into_any_element()
    }

    /// The line a held sidebar page would land on: fades in, then glides between gaps.
    pub(crate) fn render_tree_drop_line(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        use gpui::AnimationExt as _;
        let t = self.ext.tree_drop?;
        let tok = tokens(cx).clone();
        let accent = cx.global::<crate::theme::Theme>().accent;
        let vp = self.list_state.viewport_bounds();
        let key = cx.entity_id().as_u64() as usize;
        let y = folio_ui::motion::glided(("tree-drop-y", key), &tok, t.y - f32::from(vp.top()), tok.motion_fast, 0., window, cx);
        let x = t.x - f32::from(vp.left());
        let line = div()
            .absolute()
            .top(px(y - 1.))
            .left(px(x))
            .w(px(t.width))
            .h(px(2.))
            .rounded_full()
            .bg(accent)
            .child(div().absolute().left(px(-3.)).top(px(-2.)).size(px(6.)).rounded_full().bg(accent))
            .with_animation(replay_id("tree-drop-in", self.ext.tree_drop_epoch), folio_ui::motion::anim(&tok, tok.motion_base, folio_ui::motion::Ease::Out), |e, v| e.opacity(v));
        Some(line.into_any_element())
    }

    fn drag_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.ext.drag.take() else { return };
        cx.notify();
        let Some(from) = self.doc.index_of(d.uid) else { return };
        let moved = match d.target {
            None => false,
            Some(DropTarget { into: Some(to), .. }) => {
                let roots = if d.roots.is_empty() { vec![from] } else { d.roots.clone() };
                let moved = self.structural_quiet(cx, |doc, now| doc.move_into(&roots, to, now)).is_some();
                self.refresh_composites(window, cx);
                self.sel_forget();
                moved
            }
            Some(t) if d.roots.is_empty() => self.structural(window, cx, |doc, now| doc.move_subtree(from, t.to, t.depth, now)),
            Some(t) => self.move_selection_to(&d.roots, t, window, cx),
        };
        if !moved && d.target.is_none_or(|t| t.into.is_none()) {
            // A press and release on the grip: select the block.
            self.grip_click(d.uid, window, cx);
        }
        if moved {
            self.ext.settle_epoch += 1;
            let epoch = self.ext.settle_epoch;
            self.ext.settled = Some((d.uid, epoch));
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(900)).await;
                this.update(cx, |p, cx| {
                    if p.ext.settled.is_some_and(|(_, e)| e == epoch) {
                        p.ext.settled = None;
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
    }

    /// Window-wide mouse tracking while a block or a picture handle is dragged, and the drop line.
    pub(crate) fn render_drag_layer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dragging = self.ext.drag.is_some();
        let resizing = self.ext.resize.is_some();
        if !dragging && !resizing {
            return None;
        }
        let theme = cx.global::<crate::theme::Theme>();
        let weak = cx.entity().downgrade();
        let vp = self.list_state.viewport_bounds();
        let mut layer = div().absolute().top_0().left_0().size_full().child(
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    let w = weak.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble {
                            return;
                        }
                        w.update(cx, |p, cx| {
                            if ev.pressed_button != Some(MouseButton::Left) {
                                p.drag_end(window, cx);
                                p.resize_end(window, cx);
                            } else if p.ext.drag.is_some() {
                                p.drag_move(ev.position, cx);
                            } else {
                                p.resize_move(ev.position.x, cx);
                            }
                        })
                        .ok();
                    });
                    let w = weak.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble {
                            w.update(cx, |p, cx| {
                                p.drag_end(window, cx);
                                p.resize_end(window, cx);
                            })
                            .ok();
                        }
                    });
                },
            )
            .absolute()
            .size_0(),
        );
        if let Some(t) = self.ext.drag.as_ref().and_then(|d| d.target) {
            // The drop line: a rounded bar with a dot at its start, in the accent colour.
            let y = t.y - f32::from(vp.top());
            let x = t.x - f32::from(vp.left());
            layer = layer.child(
                div()
                    .absolute()
                    .top(px(y - 1.))
                    .left(px(x))
                    .w(px(t.width))
                    .h(px(2.))
                    .rounded_full()
                    .bg(theme.accent)
                    .child(div().absolute().left(px(-3.)).top(px(-2.)).size(px(6.)).rounded_full().bg(theme.accent)),
            );
        }
        Some(layer.into_any_element())
    }

    /// Everything the page draws on top of the list: menus.
    pub(crate) fn render_overlays(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        out.extend(self.render_block_menu(cx));
        out.extend(self.render_slash(cx));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::trailing_paragraph;

    fn metrics() -> Metrics {
        Metrics {
            body_size: 16.,
            body_line_height: 25.6,
            small_size: 12.5,
            code_size: 14.,
            title_size: 38.,
            heading_sizes: [30., 24., 19.5],
            heading_line_height: 1.3,
            indent_per_depth: 24.,
            block_gap: 3.,
            content_max_width: 760.,
            content_pad_x: 48.,
            title_line_height: 46.,
            heading_top: [24., 18., 12.],
            header_fixed: 90.,
            header_emoji: 60.,
            todo_lead: 28.,
        }
    }

    #[test]
    fn the_text_column_is_centred_and_capped() {
        let m = metrics();
        // wide window: column 760 wide, centred in 1400
        let (left, w) = column_geometry(&m, 300., 1400.);
        assert_eq!(w, 760.);
        assert_eq!(left, 300. + (1400. - 856.) / 2. + 48.);
        // narrow window: fills the list minus the padding
        let (left, w) = column_geometry(&m, 0., 500.);
        assert_eq!((left, w), (48., 404.));
    }

    #[test]
    fn drop_depth_follows_x_and_is_limited() {
        assert_eq!(drop_depth(100., 100., 24., 3), 0);
        assert_eq!(drop_depth(130., 100., 24., 3), 1);
        assert_eq!(drop_depth(400., 100., 24., 3), 3);
        assert_eq!(drop_depth(10., 100., 24., 3), 0);
        assert_eq!(drop_depth(400., 100., 24., 0), 0);
    }

    fn doc_with(kinds: &[(&str, u32)]) -> Doc {
        use crate::model::prepare_blocks;
        let blocks = kinds
            .iter()
            .enumerate()
            .map(|(i, (t, d))| folio_core::Block {
                id: format!("p_b{i}"),
                kind: "paragraph".into(),
                text: (*t).into(),
                depth: *d,
                checked: None,
                extra: Default::default(),
            })
            .collect();
        Doc::new(prepare_blocks(blocks), Some("p"))
    }

    fn texts(d: &Doc) -> Vec<String> {
        d.blocks.iter().map(|b| b.source.clone()).collect()
    }

    #[test]
    fn trailing_paragraph_reuses_the_next_text_block_or_adds_one() {
        let mut d = doc_with(&[("a", 0), ("b", 0)]);
        d.convert_to(0, Kind::Divider, String::new(), 0).unwrap();
        let e = trailing_paragraph(&mut d, 0, 1);
        assert_eq!(e.caret.uid, d.blocks[1].uid);
        assert_eq!(d.blocks.len(), 2);
        d.convert_to(1, Kind::Divider, String::new(), 2).unwrap();
        let e = trailing_paragraph(&mut d, 1, 3);
        assert_eq!(d.blocks.len(), 3);
        assert_eq!(e.caret.uid, d.blocks[2].uid);
    }

    // The structural tests for moving live in doc.rs's test module; here the
    // store ops of a drag are checked end to end.
    #[test]
    fn dragging_a_block_sends_one_move_and_undo_sends_one_back() {
        let mut d = doc_with(&[("a", 0), ("b", 0), ("c", 0), ("d", 0)]);
        d.take_ops();
        // drag "a" below "c" (insertion index 3)
        d.move_subtree(0, 3, 0, 0).unwrap();
        assert_eq!(texts(&d), ["b", "c", "a", "d"]);
        let ops = d.take_ops();
        assert_eq!(ops, vec![crate::edit::BlockOp::Move { id: "p_b0".into(), prev: Some("p_b2".into()), next: None }]);
        d.undo().unwrap();
        assert_eq!(texts(&d), ["a", "b", "c", "d"]);
        let ops = d.take_ops();
        assert_eq!(ops.len(), 1, "{ops:?}");
        assert!(matches!(&ops[0], crate::edit::BlockOp::Move { id, .. } if id == "p_b0"));
    }
}

/// The last «Copiar enlace al bloque»: a paste of that address writes the link with this label.
pub(crate) struct LastBlockLink {
    pub(crate) uri: String,
    pub(crate) label: String,
}

impl gpui::Global for LastBlockLink {}
