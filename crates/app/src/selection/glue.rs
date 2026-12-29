//! The page side of block selection: the state, the keys, the mouse, the actions on the
//! selected blocks and the clipboard they go through. The model it drives is in the parent
//! module; nothing here changes the document except through `Doc`'s methods (one undo step
//! each).

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use web_time::Duration;

use folio_core::Block;
use gpui::{
    App, ClipboardItem, Context, DispatchPhase, Global, KeyBinding, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, Window, actions, canvas, div, prelude::*, px,
};

use super::{Selection, in_ranges, subtree_end, to_markdown};
use crate::doc::Doc;
use crate::model::{DocBlock, Kind};
use crate::page::{CAUSE_OURS, PageState, PageView};
use crate::page_ext::DropTarget;

actions!(
    folio_selection,
    [
        SelDelete,
        SelDuplicate,
        SelIndent,
        SelOutdent,
        SelCopy,
        SelCut,
        SelPaste,
        SelAll,
        SelClear,
        SelEdit,
        SelExtendUp,
        SelExtendDown,
        SelStepUp,
        SelStepDown,
        MoveBlockUp,
        MoveBlockDown,
    ]
);

/// Key context of the page while blocks are selected.
const SELECTING: &str = "FolioPage && selecting";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", SelDelete, Some(SELECTING)),
        KeyBinding::new("delete", SelDelete, Some(SELECTING)),
        KeyBinding::new(crate::keys::cmd!("d"), SelDuplicate, Some(SELECTING)),
        KeyBinding::new("tab", SelIndent, Some(SELECTING)),
        KeyBinding::new("shift-tab", SelOutdent, Some(SELECTING)),
        KeyBinding::new(crate::keys::cmd!("c"), SelCopy, Some(SELECTING)),
        KeyBinding::new(crate::keys::cmd!("x"), SelCut, Some(SELECTING)),
        KeyBinding::new(crate::keys::cmd!("v"), SelPaste, Some(SELECTING)),
        KeyBinding::new(crate::keys::cmd!("a"), SelAll, Some(SELECTING)),
        KeyBinding::new("escape", SelClear, Some(SELECTING)),
        KeyBinding::new("enter", SelEdit, Some(SELECTING)),
        KeyBinding::new("shift-up", SelExtendUp, Some(SELECTING)),
        KeyBinding::new("shift-down", SelExtendDown, Some(SELECTING)),
        KeyBinding::new("up", SelStepUp, Some(SELECTING)),
        KeyBinding::new("down", SelStepDown, Some(SELECTING)),
        // The old app had no shortcut for moving blocks; Alt+Shift as in VS Code. They also
        // work while the caret is in a block (the editor does not bind them).
        KeyBinding::new("alt-shift-up", MoveBlockUp, Some("FolioPage")),
        KeyBinding::new("alt-shift-down", MoveBlockDown, Some("FolioPage")),
    ]);
}

// -- the clipboard -----------------------------------------------------------------------

/// Where the editor and the page read and write the clipboard. The system one in the app; in
/// debug builds `FOLIO_TEST_CLIPBOARD=memory` swaps in an in-memory one so automated runs never
/// touch the user's clipboard.
pub trait ClipboardPort {
    fn read(&self, cx: &App) -> Option<ClipboardItem>;
    fn write(&self, item: ClipboardItem, cx: &mut App);
}

struct SystemClipboard;

impl ClipboardPort for SystemClipboard {
    fn read(&self, cx: &App) -> Option<ClipboardItem> {
        crate::picker::clipboard(cx)
    }
    fn write(&self, item: ClipboardItem, cx: &mut App) {
        #[cfg(target_arch = "wasm32")]
        crate::web::copied(&item);
        cx.write_to_clipboard(item);
    }
}

/// The in-memory double.
#[derive(Default)]
pub struct MemoryClipboard(RefCell<Option<ClipboardItem>>);

impl ClipboardPort for MemoryClipboard {
    fn read(&self, _: &App) -> Option<ClipboardItem> {
        self.0.borrow().clone()
    }
    fn write(&self, item: ClipboardItem, _: &mut App) {
        *self.0.borrow_mut() = Some(item);
    }
}

struct PortGlobal(Rc<dyn ClipboardPort>);

impl Global for PortGlobal {}

/// The clipboard in use (chosen on first use).
pub fn port(cx: &mut App) -> Rc<dyn ClipboardPort> {
    if let Some(p) = cx.try_global::<PortGlobal>() {
        return p.0.clone();
    }
    #[cfg(debug_assertions)]
    let memory = std::env::var("FOLIO_TEST_CLIPBOARD").is_ok_and(|v| v == "memory");
    #[cfg(not(debug_assertions))]
    let memory = false;
    let p: Rc<dyn ClipboardPort> = if memory {
        // Test hook: the memory clipboard starts with the text of `FOLIO_TEST_PASTE_TEXT`.
        let start = std::env::var_os("FOLIO_TEST_PASTE_TEXT").and_then(|f| folio_store::fs::read_to_string(f).ok()).map(ClipboardItem::new_string);
        Rc::new(MemoryClipboard(RefCell::new(start)))
    } else {
        Rc::new(SystemClipboard)
    };
    cx.set_global(PortGlobal(p.clone()));
    p
}

/// The blocks last copied inside Folio, next to the Markdown that went to the clipboard. A paste
/// whose clipboard text is still that Markdown recreates the blocks (kinds, depth, extra, tables,
/// pictures) instead of pasting the text.
struct BlockClip {
    /// One block of a synced group: a paste joins the group.
    synced: bool,
    text: String,
    blocks: Vec<Block>,
}

impl Global for BlockClip {}

fn normalise(s: &str) -> String {
    s.replace("\r\n", "\n")
}

/// Put a synced block on the clipboard, with `text` for other apps.
pub fn copy_synced_block(b: Block, text: String, cx: &mut App) {
    port(cx).write(ClipboardItem::new_string(text.clone()), cx);
    cx.set_global(BlockClip { synced: true, text: normalise(&text), blocks: vec![b] });
}

/// Whether `text` is what the last block copy wrote to the clipboard.
pub fn is_block_clip(cx: &App, text: &str) -> bool {
    cx.try_global::<BlockClip>().is_some_and(|c| c.text == normalise(text))
}

/// The blocks of the last copy inside Folio, while the clipboard still holds that copy.
pub fn clip_blocks(cx: &mut App) -> Option<Vec<Block>> {
    let text = port(cx).read(cx).and_then(|i| i.text())?;
    cx.try_global::<BlockClip>().filter(|c| c.text == normalise(&text)).map(|c| c.blocks.clone())
}

// -- state ---------------------------------------------------------------------------------

/// A press in the empty area of the page that may turn into a drag over blocks.
pub(crate) struct RangeDrag {
    y0: f32,
    origin: Option<usize>,
    moved: bool,
    /// Pressed under the last block with nothing selected: let go there, it is written on from there.
    below: bool,
}

/// What the page keeps about selected blocks.
#[derive(Default)]
pub(crate) struct SelState {
    pub(crate) sel: Option<Selection>,
    /// `sel` as sorted disjoint ranges of block indices, so a row finds out whether it is
    /// selected with a binary search instead of walking the page.
    pub(crate) ranges: Vec<Range<usize>>,
    pub(crate) drag: Option<RangeDrag>,
    /// Debug builds: the scripted actions have been started.
    #[cfg(debug_assertions)]
    pub(crate) test_started: bool,
}

impl SelState {
    pub(crate) fn clear(&mut self) -> bool {
        self.ranges.clear();
        self.sel.take().is_some()
    }
}

fn typed_char(ev: &KeyDownEvent) -> Option<String> {
    let m = ev.keystroke.modifiers;
    if m.control || m.alt || m.platform || m.function {
        return None;
    }
    let s = ev.keystroke.key_char.as_ref()?;
    (!s.is_empty() && s.chars().all(|c| !c.is_control())).then(|| s.clone())
}

impl PageView {
    // -- the selection itself ---------------------------------------------------------------

    /// Whether blocks are selected.
    pub(crate) fn selecting(&self) -> bool {
        self.sel.sel.is_some()
    }

    /// Forget the selection without any other effect (callers repaint).
    pub(crate) fn sel_forget(&mut self) {
        self.sel.clear();
        self.sel.drag = None;
    }

    pub(crate) fn clear_selection(&mut self, cx: &mut Context<Self>) {
        if self.sel.clear() {
            cx.notify();
        }
    }

    fn refresh_ranges(&mut self) {
        self.sel.ranges = match &self.sel.sel {
            Some(s) => s.ranges(&self.doc.blocks[..]),
            None => Vec::new(),
        };
    }

    /// Show `sel`: the caret leaves the text and the page itself takes the keys.
    pub(crate) fn apply_selection(&mut self, sel: Selection, reveal: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.state, PageState::Ready) || !sel.is_valid(self.doc.blocks.len()) {
            return;
        }
        self.ext.editing_cell = None;
        if self.editing_title {
            self.end_title_editing(Some(window), cx);
        }
        if self.editing.is_some() {
            self.end_editing(Some(window), cx);
        }
        self.close_block_menu_now();
        let focus = sel.focus;
        self.sel.sel = Some(sel);
        self.refresh_ranges();
        window.focus(&self.focus_handle, cx);
        if reveal {
            self.reveal_block(focus);
        }
        cx.emit(crate::page::PageEvent::Changed);
        cx.notify();
    }

    fn close_block_menu_now(&mut self) {
        self.ext.menu = None;
    }

    fn reveal_block(&mut self, ix: usize) {
        if let Some(row) = self.row_for_block(ix) {
            self.sb.cause.set(self.sb.cause.get() | CAUSE_OURS);
            self.list_state.scroll_to_reveal_item(row);
        }
    }

    /// The selected roots, if the selection still fits the page.
    fn sel_roots(&mut self) -> Option<Vec<usize>> {
        let ok = self.sel.sel.as_ref().is_some_and(|s| s.is_valid(self.doc.blocks.len()));
        if !ok {
            self.sel_forget();
            return None;
        }
        self.sel.sel.as_ref().map(|s| s.roots().to_vec())
    }

    /// Select exactly block `ix`.
    pub(crate) fn select_block(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_selection(Selection::single(ix), true, window, cx);
    }

    /// Select the run between `a` and `b`.
    pub(crate) fn select_between(&mut self, a: usize, b: usize, window: &mut Window, cx: &mut Context<Self>) {
        let sel = Selection::between(&self.doc.blocks[..], a, b);
        self.apply_selection(sel, false, window, cx);
    }

    /// Select the blocks with these uids (after a move, a paste ...).
    fn reselect_uids(&mut self, uids: &[u64], window: &mut Window, cx: &mut Context<Self>) {
        let set: std::collections::HashSet<u64> = uids.iter().copied().collect();
        let roots: Vec<usize> = self.doc.blocks.iter().enumerate().filter(|(_, b)| set.contains(&b.uid)).map(|(i, _)| i).collect();
        let (Some(&first), Some(&last)) = (roots.first(), roots.last()) else { return };
        // Keep the exact roots of the moved blocks (a gap stays a gap).
        let mut keep: Vec<usize> = Vec::new();
        let mut end = 0;
        for &r in &roots {
            if r >= end {
                keep.push(r);
                end = subtree_end(&self.doc.blocks[..], r);
            }
        }
        let mut sel = Selection::between(&self.doc.blocks[..], first, last);
        sel.roots = keep;
        self.apply_selection(sel, true, window, cx);
    }

    /// Shift+click on a block: select from the anchor (the block being edited, or where the
    /// last selection started) to `uid`. False when there is nothing to extend from (the click
    /// then behaves as a plain one).
    pub(crate) fn shift_click(&mut self, uid: u64, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !matches!(self.state, PageState::Ready) || self.editing_title {
            return false;
        }
        let Some(ix) = self.doc.index_of(uid) else { return false };
        let anchor = self.sel.sel.as_ref().map(|s| s.anchor).or_else(|| self.editing_ix());
        match anchor {
            Some(a) if a != ix || self.sel.sel.is_some() => self.select_between(a, ix, window, cx),
            _ => self.select_block(ix, window, cx),
        }
        true
    }

    /// Ctrl+click on a grip: take the block in or out of the selection.
    pub(crate) fn toggle_block(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let mut sel = match self.sel.sel.clone() {
            Some(s) if s.is_valid(self.doc.blocks.len()) => s,
            _ => {
                // The block being edited counts as selected when the first toggle happens.
                match self.editing_ix() {
                    Some(e) if e != ix => Selection::single(e),
                    _ => {
                        self.select_block(ix, window, cx);
                        return;
                    }
                }
            }
        };
        if sel.toggle(&self.doc.blocks[..], ix) {
            self.apply_selection(sel, false, window, cx);
        } else {
            self.clear_selection(cx);
        }
    }

    /// A press and release on a grip with no drag in between: select that block (a block that
    /// is already part of the selection leaves it as it is).
    pub(crate) fn grip_click(&mut self, uid: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.index_of(uid) else { return };
        if !in_ranges(&self.sel.ranges, ix) {
            self.select_block(ix, window, cx);
        }
    }

    /// The roots a drag or a menu on block `uid` acts on: the whole selection when the block is
    /// in it, else none (just the block).
    pub(crate) fn group_for(&mut self, uid: u64) -> Vec<usize> {
        let Some(ix) = self.doc.index_of(uid) else { return Vec::new() };
        if !in_ranges(&self.sel.ranges, ix) {
            return Vec::new();
        }
        self.sel_roots().unwrap_or_default()
    }

    /// Whether block `uid` is part of the selection.
    pub(crate) fn uid_in_selection(&self, uid: u64) -> bool {
        self.doc.index_of(uid).is_some_and(|ix| in_ranges(&self.sel.ranges, ix))
    }

    /// Number of blocks in the selection (children included).
    pub(crate) fn sel_block_count(&self) -> usize {
        self.sel.ranges.iter().map(|r| r.len()).sum()
    }

    /// Whether block `ix` is selected.
    pub(crate) fn is_selected(&self, ix: usize) -> bool {
        in_ranges(&self.sel.ranges, ix)
    }

    /// For painting a row: whether it is selected, and whether it starts / ends a run of
    /// selected rows (those corners are rounded; the rest of a run is continuous).
    pub(crate) fn sel_fill(&self, block_ix: usize) -> Option<(bool, bool)> {
        if self.sel.ranges.is_empty() || !in_ranges(&self.sel.ranges, block_ix) {
            return None;
        }
        // (columns that are selected whole have one fill)
        if self.slot(block_ix).is_some_and(|s| in_ranges(&self.sel.ranges, s.list)) {
            return None;
        }
        let all = self.neighbours(block_ix);
        let pos = all.binary_search(&block_ix).ok()?;
        let prev = pos.checked_sub(1).is_some_and(|p| in_ranges(&self.sel.ranges, all[p]));
        let next = all.get(pos + 1).is_some_and(|&n| in_ranges(&self.sel.ranges, n));
        Some((!prev, !next))
    }

    // -- keys ----------------------------------------------------------------------------------

    pub(crate) fn on_sel_clear(&mut self, _: &SelClear, _: &mut Window, cx: &mut Context<Self>) {
        self.clear_selection(cx);
    }

    pub(crate) fn on_sel_all(&mut self, _: &SelAll, window: &mut Window, cx: &mut Context<Self>) {
        self.select_all_blocks(window, cx);
    }

    /// Select every block of the page.
    pub(crate) fn select_all_blocks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sel) = Selection::all(&self.doc.blocks[..]) {
            self.apply_selection(sel, false, window, cx);
        }
    }

    /// Shift+Up/Down with blocks selected.
    fn extend_selection(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut sel) = self.sel.sel.clone() else { return };
        if sel.extend(&self.doc.blocks[..], down) {
            self.apply_selection(sel, true, window, cx);
        }
    }

    pub(crate) fn on_sel_extend_up(&mut self, _: &SelExtendUp, window: &mut Window, cx: &mut Context<Self>) {
        self.extend_selection(false, window, cx);
    }

    pub(crate) fn on_sel_extend_down(&mut self, _: &SelExtendDown, window: &mut Window, cx: &mut Context<Self>) {
        self.extend_selection(true, window, cx);
    }

    fn step_selection(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut sel) = self.sel.sel.clone() else { return };
        if sel.step(&self.doc.blocks[..], down) {
            self.apply_selection(sel, true, window, cx);
        }
    }

    pub(crate) fn on_sel_step_up(&mut self, _: &SelStepUp, window: &mut Window, cx: &mut Context<Self>) {
        self.step_selection(false, window, cx);
    }

    pub(crate) fn on_sel_step_down(&mut self, _: &SelStepDown, window: &mut Window, cx: &mut Context<Self>) {
        self.step_selection(true, window, cx);
    }

    /// Shift+Up / Shift+Down at the edge of the block being edited: leave the text and select
    /// that block.
    pub(crate) fn select_from_edge(&mut self, _up: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.editing_ix() {
            self.select_block(ix, window, cx);
        }
    }

    /// Enter with blocks selected: back to typing, at the end of the focused block.
    pub(crate) fn on_sel_edit(&mut self, _: &SelEdit, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sel) = self.sel.sel.clone() else { return };
        let target = self.doc.blocks.get(sel.focus).map(|b| (b.uid, b.source.len(), b.kind.is_editable() || matches!(b.kind, Kind::Table)));
        self.sel_forget();
        match target {
            Some((uid, len, true)) => self.start_editing(uid, len..len, false, true, window, cx),
            _ => cx.notify(),
        }
    }

    /// A printable key with blocks selected: back to typing in the focused block, the character
    /// typed at its end (the old app kept its caret in the clicked block, so typing just typed).
    pub(crate) fn on_sel_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selecting() {
            return;
        }
        let Some(s) = typed_char(ev) else { return };
        cx.stop_propagation();
        let Some(sel) = self.sel.sel.clone() else { return };
        let target = self.doc.blocks.get(sel.focus).map(|b| (b.uid, b.source.len(), b.kind.is_text()));
        self.sel_forget();
        match target {
            Some((uid, len, true)) => {
                self.start_editing(uid, len..len, false, true, window, cx);
                if let Some((e, _)) = self.editor.as_ref() {
                    e.update(cx, |e, cx| e.insert_text(&s, window, cx));
                }
            }
            _ => cx.notify(),
        }
    }

    // -- actions on the selected blocks ------------------------------------------------------

    /// Run a document edit that keeps the selection mode (the page stays unfocused from the
    /// text): mirrors the change into the list like `structural`, but puts no caret anywhere.
    pub(crate) fn structural_quiet<R>(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Doc, u64) -> Option<R>) -> Option<R> {
        if self.hdr.locked {
            self.locked_notice(cx);
            return None;
        }
        let old = self.visible_uids();
        let now = self.now_ms();
        let r = edit(&mut self.doc, now)?;
        self.sync_rows(&old);
        self.content_changed(cx);
        Some(r)
    }

    /// Re-measure the rows of blocks `range` (their depth or kind changed).
    fn remeasure_range(&self, range: Range<usize>) {
        for ix in range {
            self.remeasure_block(ix);
        }
    }

    pub(crate) fn on_sel_delete(&mut self, _: &SelDelete, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_selection(window, cx);
    }

    /// Delete the selected blocks with their children; one undo step.
    pub(crate) fn delete_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(roots) = self.sel_roots() else { return };
        self.structural(window, cx, |doc, now| doc.delete_roots(&roots, now));
    }

    pub(crate) fn on_sel_duplicate(&mut self, _: &SelDuplicate, window: &mut Window, cx: &mut Context<Self>) {
        self.duplicate_selection(window, cx);
    }

    /// Duplicate the selected blocks right after the last of them; the copies become the selection.
    pub(crate) fn duplicate_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(roots) = self.sel_roots() else { return };
        let Some((_, range)) = self.structural_quiet(cx, |doc, now| doc.duplicate_blocks(&roots, 0..0, now)) else { return };
        let (first, last) = (range.start, range.end.saturating_sub(1));
        let sel = Selection::between(&self.doc.blocks[..], first, last);
        self.apply_selection(sel, true, window, cx);
    }

    pub(crate) fn on_sel_indent(&mut self, _: &SelIndent, window: &mut Window, cx: &mut Context<Self>) {
        self.indent_selection(1, window, cx);
    }

    pub(crate) fn on_sel_outdent(&mut self, _: &SelOutdent, window: &mut Window, cx: &mut Context<Self>) {
        self.indent_selection(-1, window, cx);
    }

    /// Tab / Shift+Tab on the selection: every root moves a level with its children.
    pub(crate) fn indent_selection(&mut self, delta: i32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(roots) = self.sel_roots() else { return };
        let ranges = self.doc.root_ranges(&roots);
        if self.structural_quiet(cx, |doc, now| doc.indent_roots(&roots, delta, now)).is_none() {
            return;
        }
        if let (Some(f), Some(l)) = (ranges.first(), ranges.last()) {
            self.remeasure_range(f.start..l.end);
        }
        // The shape of the outline may have changed what each root covers.
        if let Some(sel) = self.sel.sel.clone() {
            self.apply_selection(sel, false, window, cx);
        }
    }

    /// Turn the text blocks of the selection (or of the block menu's block) into `kind`.
    pub(crate) fn convert_selection(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        let Some(roots) = self.sel_roots() else { return };
        let ranges = self.doc.root_ranges(&roots);
        if self.structural_quiet(cx, |doc, now| doc.convert_roots(&roots, &kind, now)).is_none() {
            return;
        }
        if let (Some(f), Some(l)) = (ranges.first(), ranges.last()) {
            self.remeasure_range(f.start..l.end);
        }
        if let Some(sel) = self.sel.sel.clone() {
            self.apply_selection(sel, false, window, cx);
        }
    }

    /// The blocks of the selection (children included) in document order.
    fn selected_blocks(&self) -> Vec<&DocBlock> {
        self.sel.ranges.iter().flat_map(|r| self.doc.blocks[r.clone()].iter()).collect()
    }

    pub(crate) fn on_sel_copy(&mut self, _: &SelCopy, _: &mut Window, cx: &mut Context<Self>) {
        self.copy_selection(cx);
    }

    /// Ctrl+C: the blocks as Markdown on the clipboard, and as blocks for a paste in Folio.
    pub(crate) fn copy_selection(&mut self, cx: &mut Context<Self>) -> bool {
        if self.sel_roots().is_none() {
            return false;
        }
        let blocks = self.selected_blocks();
        let text = to_markdown(&blocks);
        let core: Vec<Block> = blocks.iter().map(|b| b.to_core()).collect();
        port(cx).write(ClipboardItem::new_string(text.clone()), cx);
        cx.set_global(BlockClip { synced: false, text: normalise(&text), blocks: core });
        true
    }

    pub(crate) fn on_sel_cut(&mut self, _: &SelCut, window: &mut Window, cx: &mut Context<Self>) {
        if self.copy_selection(cx) {
            self.delete_selection(window, cx);
        }
    }

    pub(crate) fn on_sel_paste(&mut self, _: &SelPaste, window: &mut Window, cx: &mut Context<Self>) {
        self.paste_blocks(window, cx);
    }

    /// Paste the blocks copied inside Folio after the selection (or after the block being
    /// edited; an empty block is replaced). Returns false when the clipboard does not hold them.
    pub(crate) fn paste_blocks(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(text) = port(cx).read(cx).and_then(|i| i.text()) else { return false };
        let (mut items, synced) = match cx.try_global::<BlockClip>() {
            Some(c) if c.text == normalise(&text) => (c.blocks.clone(), c.synced),
            _ => return false,
        };
        if synced {
            self.synced_changed();
        } else {
            items.iter_mut().for_each(|b| drop(b.extra.remove(folio_store::SYNC_GROUP)));
        }
        self.insert_blocks(items, window, cx)
    }

    /// Insert `items` after the selection (or after the block being edited; an empty block is
    /// replaced): blocks copied inside Folio, or pasted Markdown.
    pub(crate) fn insert_blocks(&mut self, items: Vec<Block>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if items.is_empty() {
            return false;
        }
        // Where: after the last selected root's subtree, or after the block being edited.
        let (at, depth, replace) = match self.sel_roots() {
            Some(roots) => {
                let end = self.doc.root_ranges(&roots).last().map_or(0, |r| r.end);
                let depth = roots.last().map_or(0, |&r| self.doc.blocks[r].depth);
                (end, depth, 0)
            }
            None => match self.editing_ix() {
                Some(ix) => {
                    let b = &self.doc.blocks[ix];
                    let end = self.doc.subtree_end(ix);
                    let empty = b.kind.is_text() && crate::text::is_blank(&b.source) && end == ix + 1;
                    if empty { (ix, b.depth, 1) } else { (end, b.depth, 0) }
                }
                None => (self.doc.blocks.len(), 0, 0),
            },
        };
        let was_editing = self.editing;
        let Some((_, range)) = self.structural_quiet(cx, |doc, now| doc.insert_copies(at, replace, &items, depth, now)) else {
            return false;
        };
        if let Some(uid) = was_editing {
            self.remeasure_uid(uid);
        }
        // Typing goes on at the end of the last pasted text block; otherwise the new blocks are selected.
        let last_text = range.clone().rev().find(|&i| self.doc.blocks[i].kind.is_text());
        match (self.selecting(), last_text) {
            (false, Some(i)) => {
                let (uid, len) = (self.doc.blocks[i].uid, self.doc.blocks[i].source.len());
                self.start_editing(uid, len..len, false, true, window, cx);
            }
            _ => {
                let sel = Selection::between(&self.doc.blocks[..], range.start, range.end - 1);
                self.apply_selection(sel, true, window, cx);
            }
        }
        true
    }

    /// Alt+Shift+Up / Down: the selected run, or the block being edited, past its previous /
    /// next sibling with that sibling's subtree.
    pub(crate) fn move_blocks(&mut self, up: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.state, PageState::Ready) {
            return;
        }
        if let Some(roots) = self.sel_roots() {
            let uids: Vec<u64> = roots.iter().map(|&r| self.doc.blocks[r].uid).collect();
            let ranges = self.doc.root_ranges(&roots);
            let span = ranges.first().map_or(0, |r| r.start.saturating_sub(1))..ranges.last().map_or(0, |r| r.end + 1);
            if self.structural_quiet(cx, |doc, now| doc.move_run(&roots, up, 0..0, now)).is_none() {
                return;
            }
            self.remeasure_range(span.start..span.end.min(self.doc.blocks.len()));
            self.reselect_uids(&uids, window, cx);
            return;
        }
        if self.editing_title {
            return;
        }
        let (Some(ix), Some((_, sel))) = (self.editing_ix(), self.editor_state(cx)) else { return };
        self.structural(window, cx, |doc, now| doc.move_run(&[ix], up, sel, now));
    }

    pub(crate) fn on_move_up(&mut self, _: &MoveBlockUp, window: &mut Window, cx: &mut Context<Self>) {
        self.move_blocks(true, window, cx);
    }

    pub(crate) fn on_move_down(&mut self, _: &MoveBlockDown, window: &mut Window, cx: &mut Context<Self>) {
        self.move_blocks(false, window, cx);
    }

    /// Drop of a dragged selection: the blocks of `roots` go to `t`. Returns whether they moved.
    pub(crate) fn move_selection_to(&mut self, roots: &[usize], t: DropTarget, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let uids: Vec<u64> = roots.iter().filter_map(|&r| self.doc.blocks.get(r)).map(|b| b.uid).collect();
        let ranges = self.doc.root_ranges(roots);
        let lo = ranges.first().map_or(0, |r| r.start).min(t.to);
        let hi = ranges.last().map_or(0, |r| r.end).max(t.to);
        if self.structural_quiet(cx, |doc, now| doc.move_roots(roots, t.to, t.depth, now)).is_none() {
            return false;
        }
        self.remeasure_range(lo..hi.min(self.doc.blocks.len()));
        self.reselect_uids(&uids, window, cx);
        true
    }

    // -- the mouse -----------------------------------------------------------------------------

    /// The block under window y `y`: the nearest one when the pointer is above or below the rows.
    pub(crate) fn block_at_y(&self, y: f32) -> Option<usize> {
        if self.visible.is_empty() {
            return None;
        }
        let n_rows = self.visible.len() + 2;
        let first = self.list_state.logical_scroll_top().item_ix;
        let mut row = None;
        for r in first..n_rows.min(first + 120) {
            let Some(b) = self.list_state.bounds_for_item(r) else { break };
            row = Some(r);
            if y < f32::from(b.bottom()) {
                break;
            }
        }
        let r = row?.clamp(1, self.visible.len());
        self.visible.get(r - 1).copied()
    }

    /// A press on the empty part of the page: Shift extends the selection to the block there;
    /// any other press ends editing and the selection, and may start a drag that selects the
    /// blocks it crosses (a plain range by y, from the block where it began).
    pub(crate) fn on_background_press(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ready = matches!(self.state, PageState::Ready) && !self.doc.blocks.is_empty();
        if ready && ev.modifiers.shift {
            let y = f32::from(ev.position.y);
            if let Some(ix) = self.block_at_y(y) {
                let anchor = self.sel.sel.as_ref().map(|s| s.anchor).or_else(|| self.editing_ix()).unwrap_or(ix);
                self.select_between(anchor, ix, window, cx);
                return;
            }
        }
        let y = f32::from(ev.position.y);
        let below = !self.selecting() && self.row_bottom(self.visible.len()).is_some_and(|b| y > b);
        self.sel_forget();
        self.on_background_click(window, cx);
        if ready {
            self.sel.drag = Some(RangeDrag { y0: y, origin: self.block_at_y(y), moved: false, below });
        }
        cx.notify();
    }

    fn range_drag_move(&mut self, pos: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.sel.drag.as_mut() else { return };
        let y = f32::from(pos.y);
        if !d.moved {
            if (y - d.y0).abs() < 4. {
                return;
            }
            d.moved = true;
        }
        let Some(origin) = d.origin else { return };
        // Near the edges the page scrolls under the pointer.
        let vp = self.list_state.viewport_bounds();
        let (top, bottom) = (f32::from(vp.top()), f32::from(vp.bottom()));
        if y < top + 36. {
            self.list_state.scroll_by(px(-((top + 36. - y).min(40.)) / 2.));
        } else if y > bottom - 36. {
            self.list_state.scroll_by(px(((y - (bottom - 36.)).min(40.)) / 2.));
        }
        self.sb.cause.set(self.sb.cause.get() | CAUSE_OURS);
        let Some(cur) = self.block_at_y(y) else { return };
        let sel = Selection::between(&self.doc.blocks[..], origin, cur);
        if self.sel.sel.as_ref() != Some(&sel) {
            self.apply_selection(sel, false, window, cx);
        }
    }

    /// A text drag left the block being edited (`EditorEvent::DragOutOfText`): stop editing and
    /// go on as a block drag from that block, so the blocks the pointer crosses get selected.
    pub(crate) fn drag_out_of_text(&mut self, pos: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(origin) = self.editing_ix() else { return };
        self.on_background_click(window, cx);
        let y = f32::from(pos.y);
        self.sel.drag = Some(RangeDrag { y0: y, origin: Some(origin), moved: true, below: false });
        self.range_drag_move(pos, window, cx);
        cx.notify();
    }

    fn range_drag_end(&mut self) {
        self.sel.drag = None;
    }

    /// The press on the empty area ends: a drag over blocks, or a click under the last one. (A quick click is let go
    /// before `render_sel_layer` is there to hear it: the page tells too.)
    pub(crate) fn background_let_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sel.drag.take().is_some_and(|d| d.below && !d.moved) {
            self.write_at_end(window, cx);
        }
    }

    fn row_bottom(&self, row: usize) -> Option<f32> {
        self.list_state.bounds_for_item(row).map(|b| f32::from(b.bottom()))
    }

    /// Write after the last block: in the empty paragraph it ends with, or in a new one.
    fn write_at_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(last) = self.doc.blocks.last() else { return };
        if self.hdr.locked {
            return;
        }
        if matches!(last.kind, Kind::Paragraph) && last.source.is_empty() && self.slot(self.doc.blocks.len() - 1).is_none() {
            let uid = last.uid;
            self.start_editing(uid, 0..0, false, true, window, cx);
            return;
        }
        let ix = self.doc.blocks.len() - 1;
        self.structural(window, cx, |doc, now| {
            let p = doc.new_block(Kind::Paragraph, 0, String::new());
            let uid = p.uid;
            doc.insert_after(Some(ix), p, now);
            Some(crate::doc::Edited { caret: crate::history::Caret { uid, sel: 0..0 } })
        });
    }

    /// Window-wide mouse tracking while a drag over blocks is in progress.
    pub(crate) fn render_sel_layer(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        self.sel.drag.as_ref()?;
        let weak = cx.entity().downgrade();
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_0()
                .child(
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
                                        p.range_drag_end();
                                        cx.notify();
                                    } else {
                                        p.range_drag_move(ev.position, window, cx);
                                    }
                                })
                                .ok();
                            });
                            let w = weak.clone();
                            window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                                if phase == DispatchPhase::Bubble {
                                    w.update(cx, |p, cx| {
                                        p.background_let_go(window, cx);
                                        cx.notify();
                                    })
                                    .ok();
                                }
                            });
                        },
                    )
                    .absolute()
                    .size_0(),
                )
                .into_any_element(),
        )
    }

    /// Grip pressed: Ctrl toggles the block, Shift extends, otherwise a drag may begin.
    pub(crate) fn grip_down(&mut self, uid: u64, ctrl: bool, shift: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.index_of(uid) else { return };
        if ctrl {
            self.toggle_block(ix, window, cx);
        } else if shift {
            self.shift_click(uid, window, cx);
        } else {
            self.begin_block_drag(uid, cx);
            if folio_ui::touch::lifted() {
                self.hold_block_at(window.mouse_position().x, cx);
            }
        }
    }
}

// -- scripted actions (debug builds) --------------------------------------------------------

/// `FOLIO_TEST_ACTIONS="select:3-7;dup;wait:1500;undo"`: debug builds run these on the first
/// page shown, one every 450 ms, so every action can be exercised and screenshotted in the real
/// app (the keyboard modifiers cannot be driven from outside). Numbers are block indices.
#[cfg(debug_assertions)]
impl PageView {
    pub(crate) fn maybe_run_test_actions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sel.test_started || !matches!(self.state, PageState::Ready) || self.doc.blocks.is_empty() || self.timings.as_ref().is_none_or(|t| t.first_frame.is_none()) {
            return;
        }
        let Ok(script) = std::env::var("FOLIO_TEST_ACTIONS") else { return };
        self.sel.test_started = true;
        let steps: Vec<String> = script.split(';').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(600)).await;
            // With `FOLIO_TEST_SYNC=<dir>` the runner goes in lock step with the screenshot
            // driver: step N waits for the file `goN`, and leaves `doneN` when it has run.
            let sync = std::env::var_os("FOLIO_TEST_SYNC").map(std::path::PathBuf::from);
            let mut n = 0;
            for step in steps {
                if let Some(ms) = step.strip_prefix("wait:") {
                    cx.background_executor().timer(Duration::from_millis(ms.parse().unwrap_or(500))).await;
                    continue;
                }
                n += 1;
                if let Some(dir) = &sync {
                    while !dir.join(format!("go{n}")).exists() {
                        cx.background_executor().timer(Duration::from_millis(80)).await;
                    }
                }
                this.update_in(cx, |p, window, cx| p.run_test_action(&step, window, cx)).ok();
                cx.background_executor().timer(Duration::from_millis(450)).await;
                if let Some(dir) = &sync {
                    let _ = folio_store::fs::write(dir.join(format!("done{n}")), "");
                }
            }
        })
        .detach();
    }

    fn run_test_action(&mut self, step: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (name, arg) = step.split_once(':').unwrap_or((step, ""));
        let num = |s: &str| s.trim().parse::<usize>().unwrap_or(0);
        eprintln!("[folio-test] {step}");
        match name {
            "select" => {
                let (a, b) = arg.split_once('-').map_or((num(arg), num(arg)), |(a, b)| (num(a), num(b)));
                self.select_between(a, b, window, cx);
            }
            "seed" => {
                let blocks = crate::model::prepare_blocks(sample_blocks());
                self.set_blocks(blocks, Duration::ZERO, cx);
            }
            "all" => self.select_all_blocks(window, cx),
            "extend_down" => self.extend_selection(true, window, cx),
            "extend_up" => self.extend_selection(false, window, cx),
            "step_down" => self.step_selection(true, window, cx),
            "step_up" => self.step_selection(false, window, cx),
            "toggle" => self.toggle_block(num(arg), window, cx),
            "clear" => self.clear_selection(cx),
            "dup" => self.duplicate_selection(window, cx),
            "del" => self.delete_selection(window, cx),
            "indent" => self.indent_selection(1, window, cx),
            "outdent" => self.indent_selection(-1, window, cx),
            "copy" => {
                self.copy_selection(cx);
            }
            "cut" => {
                if self.copy_selection(cx) {
                    self.delete_selection(window, cx);
                }
            }
            "paste" => {
                self.paste_blocks(window, cx);
            }
            "moveup" => self.move_blocks(true, window, cx),
            "movedown" => self.move_blocks(false, window, cx),
            "undo" => self.run_undo(window, cx),
            "redo" => self.run_redo(window, cx),
            "edit" => {
                if let Some(b) = self.doc.blocks.get(num(arg)) {
                    let (uid, len) = (b.uid, b.source.len());
                    self.start_editing(uid, len..len, false, true, window, cx);
                }
            }
            "conv" => {
                let kind = match arg {
                    "h1" => Kind::H1,
                    "h2" => Kind::H2,
                    "h3" => Kind::H3,
                    "bullet" => Kind::Bullet,
                    "numbered" => Kind::Numbered(1),
                    "todo" => Kind::Todo,
                    "quote" => Kind::Quote,
                    _ => Kind::Paragraph,
                };
                self.convert_selection(kind, window, cx);
            }
            "menu" => {
                if let Some(b) = self.doc.blocks.get(num(arg)) {
                    let uid = b.uid;
                    let at = self.row_for_block(num(arg)).and_then(|r| self.list_state.bounds_for_item(r)).map_or(gpui::point(px(300.), px(200.)), |b| gpui::point(b.left() + px(60.), b.top() + px(20.)));
                    self.open_block_menu(uid, crate::page_ext::MenuKind::Block, at, cx);
                }
            }
            other => eprintln!("[folio-test] unknown action {other}"),
        }
    }
}

/// A small outline for the scripted runs (`seed`): headings, lists with children, to-dos, a
/// quote, a divider, code and a table.
#[cfg(debug_assertions)]
fn sample_blocks() -> Vec<Block> {
    let rows: [(&str, &str, u32); 18] = [
        ("h1", "Plan", 0),
        ("paragraph", "Intro paragraph with some **bold** words", 0),
        ("bullet", "Fruit", 0),
        ("bullet", "Apple", 1),
        ("bullet", "Red apple", 2),
        ("bullet", "Pear", 1),
        ("bullet", "Vegetables", 0),
        ("todo", "Buy milk", 0),
        ("todo", "Call mom", 1),
        ("quote", "A short quote", 0),
        ("numbered", "First step", 0),
        ("numbered", "Second step", 0),
        ("divider", "", 0),
        ("code", "let x = 1;\nlet y = x + 1;", 0),
        ("table", "", 0),
        ("paragraph", "Closing paragraph", 0),
        ("h2", "Section two", 0),
        ("paragraph", "Last block", 0),
    ];
    rows.iter()
        .enumerate()
        .map(|(i, (kind, text, depth))| Block {
            id: format!("seed_b{i}"),
            kind: (*kind).into(),
            text: if *kind == "table" { crate::table::Table::empty(3, 2).encode() } else { (*text).into() },
            depth: *depth,
            checked: (*kind == "todo").then_some(false),
            extra: Default::default(),
        })
        .collect()
}
