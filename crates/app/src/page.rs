//! The main pane: page title + blocks in a virtualized variable-height list,
//! and the glue between the text editor, the document model and the list.
//!
//! One `TextEditor` entity serves the whole page. `Doc` (no GPUI) owns the
//! blocks, undo history and dirty tracking; every structural change goes
//! through `structural`, which mirrors the change into the `ListState` with
//! `splice` (never a reset) so the scroll position survives.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use folio_core::Block;
use gpui::{
    AnyElement, App, Context, DispatchPhase, Entity, EventEmitter, FocusHandle, IntoElement,
    KeyBinding, ListAlignment, ListState, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Render, SharedString, Subscription, WeakEntity, Window, actions, canvas,
    div, list, point, prelude::*, px,
};

use crate::blocks::{RowCtx, render_block};
use crate::doc::{Doc, Edited};
use crate::editor::{EditorEvent, Nav, TextEditor};
use crate::history::{Applied, Caret, Class};
use crate::markup;
use crate::model::{DocBlock, Kind};
use crate::perf::Perf;
use crate::shortcuts;
use crate::text;
use crate::theme::Theme;

actions!(folio_page, [Undo, Redo]);

const CONTEXT: &str = "FolioPage";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-z", Undo, Some(CONTEXT)),
        KeyBinding::new("ctrl-y", Redo, Some(CONTEXT)),
        KeyBinding::new("ctrl-shift-z", Redo, Some(CONTEXT)),
    ]);
}

pub enum PageState {
    Empty(SharedString),
    Loading,
    Ready,
    Error(SharedString),
}

pub struct Timings {
    pub load: Duration,
    pub first_frame: Option<Duration>,
}

pub enum PageEvent {
    /// The number of modified blocks changed (for the status line).
    DirtyChanged,
}

impl EventEmitter<PageEvent> for PageView {}

pub struct PageView {
    pub title: SharedString,
    pub emoji: Option<SharedString>,
    pub state: PageState,
    doc: Doc,
    page_id: Option<String>,
    /// Indices into `doc.blocks` currently shown (children of collapsed
    /// toggles hidden); ascending.
    visible: Vec<usize>,
    pub list_state: ListState,
    pub timings: Option<Timings>,
    pending_first_frame: Option<Instant>,
    /// `uid` of the block being edited.
    editing: Option<u64>,
    editor: Option<(Entity<TextEditor>, Subscription)>,
    focus_handle: FocusHandle,
    /// List width for which unmeasured rows last got a height hint (see render).
    hinted_width: Option<Pixels>,
    clock: Instant,
    last_dirty: usize,
    /// While the scrollbar thumb is dragged: grab offset inside the thumb.
    scroll_drag: Option<Pixels>,
}

/// Rows before/after the blocks: the title header and a bottom spacer.
const HEADER_ROWS: usize = 1;
const FOOTER_ROWS: usize = 1;
/// Height hint for unmeasured rows, so the scrollbar is roughly right at once.
const ROW_HEIGHT_HINT: f32 = 34.;

impl PageView {
    pub fn new(perf: Rc<RefCell<Perf>>, cx: &mut Context<Self>) -> Self {
        let list_state = ListState::new(0, ListAlignment::Top, px(800.));
        list_state.set_scroll_handler(move |_, _, _| perf.borrow_mut().note_scroll());
        Self {
            title: SharedString::default(),
            emoji: None,
            state: PageState::Empty("Select a page".into()),
            doc: Doc::new(Vec::new(), None),
            page_id: None,
            visible: Vec::new(),
            list_state,
            timings: None,
            pending_first_frame: None,
            editing: None,
            editor: None,
            focus_handle: cx.focus_handle(),
            hinted_width: None,
            clock: Instant::now(),
            last_dirty: 0,
            scroll_drag: None,
        }
    }

    // -- model access --------------------------------------------------------

    pub fn block_count(&self) -> usize {
        self.doc.blocks.len()
    }

    pub fn visible_count(&self) -> usize {
        self.visible.len()
    }

    /// Number of blocks modified, created or deleted since the page was loaded.
    pub fn dirty_count(&self) -> usize {
        self.doc.dirty.count()
    }

    /// The page's current blocks, ready to be written by the save queue.
    #[allow(dead_code)] // consumed by the saving task
    pub fn blocks_snapshot(&self) -> Vec<Block> {
        self.doc.blocks_snapshot()
    }

    /// Called after every change of the page content: typing, structure
    /// changes, todo toggles, undo/redo.
    fn on_page_changed(&mut self, _cx: &mut Context<Self>) {
        // The save queue will be plugged in here (it can take
        // `self.blocks_snapshot()` or the dirty block ids). Intentionally empty:
        // edits live in memory only for now.
    }

    fn content_changed(&mut self, cx: &mut Context<Self>) {
        self.on_page_changed(cx);
        let dirty = self.doc.dirty.count();
        if dirty != self.last_dirty {
            self.last_dirty = dirty;
            cx.emit(PageEvent::DirtyChanged);
        }
        cx.notify();
    }

    fn now_ms(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    // -- loading ---------------------------------------------------------------

    pub fn set_loading(
        &mut self,
        title: SharedString,
        emoji: Option<SharedString>,
        page_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.title = title;
        self.emoji = emoji;
        self.page_id = page_id;
        self.state = PageState::Loading;
        self.editing = None;
        cx.notify();
    }

    pub fn set_error(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.state = PageState::Error(message.into());
        self.doc = Doc::new(Vec::new(), None);
        self.visible.clear();
        self.editing = None;
        self.list_state.reset(0);
        self.reset_dirty_state(cx);
        cx.notify();
    }

    pub fn set_empty(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.state = PageState::Empty(message.into());
        cx.notify();
    }

    pub fn set_blocks(&mut self, blocks: Vec<DocBlock>, load: Duration, cx: &mut Context<Self>) {
        self.doc = Doc::new(blocks, self.page_id.as_deref());
        self.editing = None;
        self.recompute_visible();
        self.list_state.reset_with_uniform_height(
            self.visible.len() + HEADER_ROWS + FOOTER_ROWS,
            px(ROW_HEIGHT_HINT),
        );
        self.hinted_width = None;
        self.state = PageState::Ready;
        self.timings = Some(Timings {
            load,
            first_frame: None,
        });
        self.pending_first_frame = Some(Instant::now());
        self.reset_dirty_state(cx);
        cx.notify();
    }

    fn reset_dirty_state(&mut self, cx: &mut Context<Self>) {
        if self.last_dirty != 0 {
            self.last_dirty = 0;
            cx.emit(PageEvent::DirtyChanged);
        }
    }

    // -- visibility / list sync -------------------------------------------------

    fn recompute_visible(&mut self) {
        self.visible.clear();
        let mut hide_deeper_than: Option<u32> = None;
        for (i, b) in self.doc.blocks.iter().enumerate() {
            if let Some(d) = hide_deeper_than {
                if b.depth > d {
                    continue;
                }
                hide_deeper_than = None;
            }
            self.visible.push(i);
            if matches!(b.kind, Kind::Toggle) && b.collapsed {
                hide_deeper_than = Some(b.depth);
            }
        }
    }

    fn visible_uids(&self) -> Vec<u64> {
        self.visible.iter().map(|&i| self.doc.blocks[i].uid).collect()
    }

    /// Recompute the visible rows after the document changed and mirror the
    /// difference to the list with one `splice`, so scrolling is undisturbed.
    fn sync_rows(&mut self, old: &[u64]) {
        self.recompute_visible();
        let new = self.visible_uids();
        let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let max_suffix = old.len().min(new.len()) - prefix;
        let suffix = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take(max_suffix)
            .take_while(|(a, b)| a == b)
            .count();
        let removed = old.len() - prefix - suffix;
        let added = new.len() - prefix - suffix;
        if removed > 0 || added > 0 {
            let start = HEADER_ROWS + prefix;
            self.list_state.splice(start..start + removed, added);
        }
    }

    fn row_for_block(&self, block_ix: usize) -> Option<usize> {
        self.visible
            .binary_search(&block_ix)
            .ok()
            .map(|r| r + HEADER_ROWS)
    }

    fn remeasure_block(&self, block_ix: usize) {
        if let Some(row) = self.row_for_block(block_ix) {
            self.list_state.remeasure_items(row..row + 1);
        }
    }

    fn remeasure_uid(&self, uid: u64) {
        if let Some(ix) = self.doc.index_of(uid) {
            self.remeasure_block(ix);
        }
    }

    /// The collapsed toggle hiding block `ix`, if any.
    fn hidden_by(&self, ix: usize) -> Option<usize> {
        let blocks = &self.doc.blocks;
        let mut min_depth = blocks.get(ix)?.depth;
        for j in (0..ix).rev() {
            if min_depth == 0 {
                return None;
            }
            let b = &blocks[j];
            if matches!(b.kind, Kind::Toggle) && b.collapsed && min_depth > b.depth {
                return Some(j);
            }
            min_depth = min_depth.min(b.depth);
        }
        None
    }

    /// Make sure block `ix` is shown (expands toggles hiding it).
    fn expand_to(&mut self, ix: usize) {
        let old = self.visible_uids();
        let mut changed = false;
        while let Some(j) = self.hidden_by(ix) {
            self.doc.blocks[j].collapsed = false;
            changed = true;
        }
        if changed {
            self.sync_rows(&old);
        }
    }

    pub fn toggle_todo(&mut self, uid: u64, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.index_of(uid) else {
            return;
        };
        let now = self.now_ms();
        if self.doc.toggle_todo(ix, now).is_some() {
            self.content_changed(cx);
        }
    }

    pub fn toggle_collapsed(&mut self, block_ix: usize, cx: &mut Context<Self>) {
        if block_ix >= self.doc.blocks.len() {
            return;
        }
        let old = self.visible_uids();
        let b = &mut self.doc.blocks[block_ix];
        b.collapsed = !b.collapsed;
        self.sync_rows(&old);
        self.remeasure_block(block_ix);
        cx.notify();
    }

    // -- editing ----------------------------------------------------------------

    fn ensure_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextEditor> {
        if let Some((editor, _)) = &self.editor {
            return editor.clone();
        }
        let editor = cx.new(|cx| TextEditor::new(window, cx));
        let sub = cx.subscribe_in(&editor, window, |this, _, ev: &EditorEvent, window, cx| {
            this.on_editor_event(ev, window, cx);
        });
        self.editor = Some((editor.clone(), sub));
        editor
    }

    fn editing_ix(&self) -> Option<usize> {
        self.editing.and_then(|uid| self.doc.index_of(uid))
    }

    fn editor_state(&self, cx: &App) -> Option<(String, Range<usize>)> {
        let (editor, _) = self.editor.as_ref()?;
        let e = editor.read(cx);
        Some((e.text().to_string(), e.selection()))
    }

    /// A click on read-only text: `display_ix` is the character index in the
    /// displayed (marker-free) text.
    pub fn start_editing_from_click(
        &mut self,
        uid: u64,
        display_ix: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.doc.index_of(uid) else {
            return;
        };
        let b = &self.doc.blocks[ix];
        let off = match display_ix {
            Some(d) => {
                let parsed = markup::parse(&b.source);
                text::snap_nearest(&b.source, markup::display_to_source(&parsed, &b.source, d))
            }
            None => b.source.len(),
        };
        self.start_editing(uid, off..off, true, false, window, cx);
    }

    /// Edit block `uid` with `sel` selected. `drag`: a mouse press is in
    /// progress (keep extending the selection). `reveal`: scroll it into view.
    pub fn start_editing(
        &mut self,
        uid: u64,
        sel: Range<usize>,
        drag: bool,
        reveal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut ix) = self.doc.index_of(uid) else {
            self.end_editing(Some(window), cx);
            return;
        };
        if !self.doc.blocks[ix].kind.is_editable() {
            self.end_editing(Some(window), cx);
            return;
        }
        self.expand_to(ix);
        if self.editing != Some(uid) {
            if let Some(prev) = self.editing {
                self.finish_block(prev);
            }
            // Moving between blocks ends the current typing run.
            self.doc.history.seal();
            ix = self.doc.index_of(uid).unwrap_or(ix);
        }
        let editor = self.ensure_editor(window, cx);
        let source = self.doc.blocks[ix].source.clone();
        editor.update(cx, |e, cx| {
            e.load(source, sel, window, cx);
            if drag {
                e.begin_drag();
            }
            e.focus(window, cx);
        });
        self.editing = Some(uid);
        self.remeasure_block(ix);
        if reveal && let Some(row) = self.row_for_block(ix) {
            self.list_state.scroll_to_reveal_item(row);
        }
        cx.notify();
    }

    /// Bring a block's read-only rendering up to date after editing it.
    fn finish_block(&mut self, uid: u64) {
        if let Some(ix) = self.doc.index_of(uid) {
            self.doc.blocks[ix].refresh();
            self.remeasure_block(ix);
        }
    }

    pub fn end_editing(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if let Some(uid) = self.editing.take() {
            self.finish_block(uid);
        }
        self.doc.history.seal();
        if let Some(window) = window {
            window.focus(&self.focus_handle, cx);
        }
        cx.notify();
    }

    fn on_editor_event(&mut self, ev: &EditorEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            EditorEvent::Edited {
                before,
                typed_space,
                command,
            } => self.on_edited(before.clone(), *typed_space, *command, window, cx),
            EditorEvent::Enter => self.on_enter(window, cx),
            EditorEvent::BackspaceAtStart => self.on_backspace_at_start(window, cx),
            EditorEvent::DeleteAtEnd => self.on_delete_at_end(window, cx),
            EditorEvent::Nav(nav) => self.navigate(*nav, window, cx),
            EditorEvent::Indent { outdent } => self.on_indent(*outdent, window, cx),
            EditorEvent::Moved => self.doc.history.seal(),
            EditorEvent::Escape => self.end_editing(Some(window), cx),
            EditorEvent::Blurred => {
                if self.editing.is_some() {
                    self.end_editing(None, cx);
                }
            }
        }
    }

    fn on_edited(
        &mut self,
        before: Range<usize>,
        typed_space: bool,
        command: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(ix), Some((text, sel))) = (self.editing_ix(), self.editor_state(cx)) else {
            return;
        };
        let now = self.now_ms();
        if self.doc.edit_text(ix, &text, before, sel.clone(), !command, now) {
            // Typing in a block only re-measures that block's row.
            self.remeasure_block(ix);
            self.content_changed(cx);
        }
        if typed_space && sel.is_empty() {
            self.try_shortcut(ix, &text, sel.end, window, cx);
        }
    }

    /// A space was just typed at `cursor`: `# `, `- `, `1. `, `[] `, `> `.
    fn try_shortcut(
        &mut self,
        ix: usize,
        text: &str,
        cursor: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cursor = text::clamp_char(text, cursor);
        let Some(prefix) = text[..cursor].strip_suffix(' ') else {
            return;
        };
        let Some(shortcut) = shortcuts::detect(prefix) else {
            return;
        };
        if !shortcuts::applies(&self.doc.blocks[ix].kind, shortcut) {
            return;
        }
        self.structural(window, cx, |doc, now| {
            doc.apply_shortcut(ix, shortcut, cursor, now)
        });
    }

    /// Run a structural document edit, mirror it into the list and put the
    /// caret where the edit says.
    fn structural(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Doc, u64) -> Option<Edited>,
    ) -> bool {
        let old = self.visible_uids();
        let now = self.now_ms();
        let was_editing = self.editing;
        let Some(edited) = edit(&mut self.doc, now) else {
            return false;
        };
        self.sync_rows(&old);
        if let Some(uid) = was_editing {
            self.remeasure_uid(uid);
        }
        self.focus_caret(edited.caret, window, cx);
        self.content_changed(cx);
        true
    }

    fn focus_caret(&mut self, caret: Caret, window: &mut Window, cx: &mut Context<Self>) {
        self.start_editing(caret.uid, caret.sel, false, true, window, cx);
    }

    fn on_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(ix), Some((_, sel))) = (self.editing_ix(), self.editor_state(cx)) else {
            return;
        };
        self.structural(window, cx, |doc, now| doc.enter(ix, sel, now));
    }

    fn visible_pos(&self, ix: usize) -> Option<usize> {
        self.visible.binary_search(&ix).ok()
    }

    fn on_backspace_at_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.editing_ix() else { return };
        let prev = self
            .visible_pos(ix)
            .and_then(|p| p.checked_sub(1))
            .map(|p| self.visible[p]);
        self.structural(window, cx, |doc, now| doc.backspace_at_start(ix, prev, now));
    }

    fn on_delete_at_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.editing_ix() else { return };
        let next = self
            .visible_pos(ix)
            .and_then(|p| self.visible.get(p + 1).copied());
        self.structural(window, cx, |doc, now| doc.delete_at_end(ix, next, now));
    }

    fn on_indent(&mut self, outdent: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(ix), Some((_, sel))) = (self.editing_ix(), self.editor_state(cx)) else {
            return;
        };
        let delta = if outdent { -1 } else { 1 };
        self.structural(window, cx, |doc, now| doc.indent(ix, delta, sel, now));
    }

    /// Move the caret to the previous/next editable block.
    fn navigate(&mut self, nav: Nav, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pos) = self.editing_ix().and_then(|ix| self.visible_pos(ix)) else {
            return;
        };
        let editable = |p: &usize| self.doc.blocks[self.visible[*p]].kind.is_editable();
        let target = match nav {
            Nav::Up(_) | Nav::Left => (0..pos).rev().find(editable),
            Nav::Down(_) | Nav::Right => (pos + 1..self.visible.len()).find(editable),
        };
        let Some(target) = target else { return };
        let block = &self.doc.blocks[self.visible[target]];
        let (uid, len) = (block.uid, block.source.len());
        let sel = match nav {
            Nav::Left => len..len,
            _ => 0..0,
        };
        self.start_editing(uid, sel, false, true, window, cx);
        let placement = match nav {
            Nav::Up(x) => Some((x, true)),
            Nav::Down(x) => Some((x, false)),
            _ => None,
        };
        if let (Some((x, bottom)), Some((editor, _))) = (placement, self.editor.as_ref()) {
            editor.update(cx, |e, cx| e.place_cursor_at(x, bottom, cx));
        }
    }

    // -- undo / redo ----------------------------------------------------------------

    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        let old = self.visible_uids();
        if let Some(applied) = self.doc.undo() {
            self.after_history(old, applied, window, cx);
        }
    }

    fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        let old = self.visible_uids();
        if let Some(applied) = self.doc.redo() {
            self.after_history(old, applied, window, cx);
        }
    }

    fn after_history(
        &mut self,
        old: Vec<u64>,
        applied: Applied<DocBlock>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_rows(&old);
        let end = (applied.at + applied.inserted_len).min(self.doc.blocks.len());
        for ix in applied.at..end {
            self.remeasure_block(ix);
        }
        self.focus_caret(applied.caret, window, cx);
        self.content_changed(cx);
    }

    // -- mouse -------------------------------------------------------------------------

    /// A press on the page that no block handled: the empty area.
    fn on_background_click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.is_some() {
            self.end_editing(Some(window), cx);
        } else {
            window.focus(&self.focus_handle, cx);
        }
        if matches!(self.state, PageState::Ready) && self.doc.blocks.is_empty() {
            // Nothing to click on: the first click creates the first paragraph.
            self.structural(window, cx, |doc, now| {
                let b = doc.new_block(Kind::Paragraph, 0, String::new());
                let caret = Caret { uid: b.uid, sel: 0..0 };
                doc.splice(0, 0, vec![b], caret.clone(), caret.clone(), Class::Discrete, now);
                Some(Edited { caret })
            });
        }
    }

    fn end_text_drag(&mut self, cx: &mut Context<Self>) {
        if let Some((editor, _)) = &self.editor {
            editor.update(cx, |e, _| e.end_drag());
        }
    }

    // -- scrollbar -------------------------------------------------------------------------

    /// (viewport top, viewport height, max scroll offset, thumb height, thumb top)
    fn scrollbar_geometry(&self) -> Option<(Pixels, Pixels, Pixels, Pixels, Pixels)> {
        let max_offset = self.list_state.max_offset_for_scrollbar().y;
        let offset = -self.list_state.scroll_px_offset_for_scrollbar().y;
        let bounds = self.list_state.viewport_bounds();
        let viewport = bounds.size.height;
        if max_offset <= px(0.) || viewport <= px(0.) {
            return None;
        }
        let total = viewport + max_offset;
        let thumb_h = (viewport * (viewport / total)).max(px(28.)).min(viewport);
        let frac = (offset / max_offset).clamp(0., 1.);
        let top = (viewport - thumb_h) * frac;
        Some((bounds.top(), viewport, max_offset, thumb_h, top))
    }

    fn begin_scroll_drag(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let Some((vp_top, _, _, thumb_h, top)) = self.scrollbar_geometry() else {
            return;
        };
        let rel = y - vp_top;
        // On the thumb: keep the grab point; on the track: centre the thumb there.
        let grab = if rel >= top && rel <= top + thumb_h {
            rel - top
        } else {
            thumb_h / 2.
        };
        self.scroll_drag = Some(grab);
        self.list_state.scrollbar_drag_started();
        self.drag_scrollbar(y, cx);
    }

    fn drag_scrollbar(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let Some(grab) = self.scroll_drag else { return };
        let Some((vp_top, viewport, max_offset, thumb_h, _)) = self.scrollbar_geometry() else {
            return;
        };
        let track = viewport - thumb_h;
        if track <= px(0.) {
            return;
        }
        let new_top = (y - vp_top - grab).max(px(0.)).min(track);
        let frac = new_top / track;
        self.list_state
            .set_offset_from_scrollbar(point(px(0.), -(max_offset * frac)));
        cx.notify();
    }

    fn end_scroll_drag(&mut self, cx: &mut Context<Self>) {
        if self.scroll_drag.take().is_some() {
            self.list_state.scrollbar_drag_ended();
            cx.notify();
        }
    }

    fn render_scrollbar(&self, theme: &Theme, cx: &Context<Self>) -> AnyElement {
        let Some((_, _, _, thumb_h, top)) = self.scrollbar_geometry() else {
            return div().into_any_element();
        };
        let dragging = self.scroll_drag.is_some();
        let weak = cx.entity().downgrade();
        div()
            .absolute()
            .top_0()
            .right_0()
            .w(theme.scrollbar_width)
            .h_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.begin_scroll_drag(ev.position.y, cx);
                }),
            )
            .child(
                div()
                    .absolute()
                    .top(top)
                    .right(px(2.))
                    .w(theme.scrollbar_thumb_width)
                    .h(thumb_h)
                    .rounded(theme.scrollbar_thumb_width / 2.)
                    .bg(if dragging {
                        theme.scrollbar_thumb_active
                    } else {
                        theme.scrollbar_thumb
                    }),
            )
            // While dragging, follow the mouse everywhere in the window.
            .when(dragging, |d| {
                d.child(
                    canvas(
                        |_, _, _| (),
                        move |_, _, window, _| {
                            let w = weak.clone();
                            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                                if phase != DispatchPhase::Bubble {
                                    return;
                                }
                                w.update(cx, |p, cx| {
                                    if ev.pressed_button != Some(MouseButton::Left) {
                                        p.end_scroll_drag(cx);
                                    } else {
                                        p.drag_scrollbar(ev.position.y, cx);
                                    }
                                })
                                .ok();
                            });
                            let w = weak.clone();
                            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                                if phase == DispatchPhase::Bubble {
                                    w.update(cx, |p, cx| p.end_scroll_drag(cx)).ok();
                                }
                            });
                        },
                    )
                    .absolute()
                    .size_0(),
                )
            })
            .into_any_element()
    }

    // -- rendering -------------------------------------------------------------------------

    fn render_row(&self, row: usize, weak: &WeakEntity<Self>, theme: &Theme) -> AnyElement {
        let inner: AnyElement = if row < HEADER_ROWS {
            self.render_header(theme)
        } else if let Some(&block_ix) = self.visible.get(row - HEADER_ROWS) {
            let block = &self.doc.blocks[block_ix];
            let editor = self
                .editing
                .filter(|&uid| uid == block.uid)
                .and_then(|_| self.editor.as_ref())
                .map(|(e, _)| e.clone().into_any_element());
            render_block(
                block,
                RowCtx {
                    theme,
                    page: weak,
                    block_ix,
                    collapsed: block.collapsed,
                    editor,
                },
            )
        } else {
            let mut footer = div().h(px(160.));
            if self.doc.blocks.is_empty() {
                footer = footer
                    .pt(px(8.))
                    .text_color(theme.text_faint)
                    .child("Click anywhere to start writing");
            }
            footer.into_any_element()
        };
        // Centered content column.
        div()
            .w_full()
            .flex()
            .justify_center()
            .child(
                div()
                    .w_full()
                    .max_w(theme.content_max_width + theme.content_pad_x * 2.)
                    .px(theme.content_pad_x)
                    .child(inner),
            )
            .into_any_element()
    }

    fn render_header(&self, theme: &Theme) -> AnyElement {
        div()
            .pt(px(64.))
            .pb(px(20.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .when_some(self.emoji.clone(), |d, emoji| {
                d.child(div().text_size(px(44.)).line_height(px(56.)).child(emoji))
            })
            .child(
                div()
                    .font_family(theme.serif.clone())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_size(theme.title_size)
                    .line_height(theme.title_size * 1.2)
                    .child(if self.title.is_empty() {
                        SharedString::from("Untitled")
                    } else {
                        self.title.clone()
                    }),
            )
            .into_any_element()
    }
}

impl Render for PageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(t0) = self.pending_first_frame.take() {
            // The callback runs when the next frame starts, i.e. once the frame
            // being built now has been drawn.
            cx.on_next_frame(window, move |this, _, cx| {
                let elapsed = t0.elapsed();
                if let Some(t) = this.timings.as_mut() {
                    t.first_frame = Some(elapsed);
                    eprintln!(
                        "[folio] page shown: {} blocks, load {:.1} ms, first frame {:.1} ms",
                        this.doc.blocks.len(),
                        t.load.as_secs_f64() * 1000.,
                        elapsed.as_secs_f64() * 1000.
                    );
                }
                cx.notify();
            });
        }

        // GPUI's list drops all size hints whenever its width changes (incl.
        // the very first layout), leaving unmeasured rows at height 0, so the
        // scrollbar would only know about rows seen so far. Re-apply the hint
        // once per new width; measured rows keep their real height as hint.
        let width = self.list_state.viewport_bounds().size.width;
        if matches!(self.state, PageState::Ready)
            && width > px(0.)
            && self.hinted_width != Some(width)
        {
            self.hinted_width = Some(width);
            let _ = self
                .list_state
                .clone()
                .with_uniform_item_height(px(ROW_HEIGHT_HINT));
        }

        let theme = cx.global::<Theme>();
        let center_msg = |msg: SharedString, color| {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(color)
                .child(msg)
                .into_any_element()
        };
        let body: AnyElement = match &self.state {
            PageState::Empty(msg) => center_msg(msg.clone(), theme.text_faint),
            PageState::Loading => center_msg("Loading…".into(), theme.text_faint),
            PageState::Error(msg) => center_msg(msg.clone(), theme.error),
            PageState::Ready => {
                let weak = cx.entity().downgrade();
                let rows = list(self.list_state.clone(), move |row, _window, cx| {
                    let Some(view) = weak.upgrade() else {
                        return div().into_any_element();
                    };
                    let theme = cx.global::<Theme>();
                    view.read(cx).render_row(row, &weak, theme)
                })
                .size_full();
                div()
                    .relative()
                    .size_full()
                    .child(rows)
                    .child(self.render_scrollbar(theme, cx))
                    .into_any_element()
            }
        };
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            // Blocks stop propagation of their own presses, so what reaches
            // here is the empty area of the page.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.on_background_click(window, cx)),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_text_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_text_drag(cx)),
            )
            .flex_1()
            .min_h_0()
            .w_full()
            .child(body)
    }
}
