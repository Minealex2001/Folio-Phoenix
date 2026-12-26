//! The `kanban` block of a page: one `BoardView` per block, kept in step with the page. The
//! cards are the page's `task` blocks, so the host reads them from the document, and writes every
//! change the board asks for back into it as ONE undo step (see `kanban_board.rs`).

use folio_i18n::tr;
use gpui::{AnimationExt, AppContext, Context, Window};

use crate::clock::Clock;
use crate::doc::Doc;
use crate::history::{Caret, Class};
use crate::kanban::{self, Card, ConfigEdit, DropPlan, Place};
use folio_connect::linked;

use crate::kanban_board::{BoardData, BoardEvent, BoardLink, BoardView, Host};
use crate::model::{DocBlock, Kind};
use crate::page::PageView;
use crate::task_block::{self, Edit};

pub fn is_board(b: &DocBlock) -> bool {
    matches!(&b.kind, Kind::Other(n) if &**n == "kanban")
}

fn is_task(b: &DocBlock) -> bool {
    matches!(&b.kind, Kind::Other(n) if &**n == "task")
}

/// `edits` applied one after the other to the task text `src`.
pub fn apply_edits(src: &str, edits: &[Edit]) -> Option<String> {
    let mut text = src.to_string();
    for e in edits {
        text = task_block::apply(&text, e)?;
    }
    Some(text)
}

/// Apply a drop to the document: the task's edits and, for manual order, its new place (the block
/// with its children), written by ONE splice so that undo takes it all back in one step.
pub fn drop_on_doc(doc: &mut Doc, plan: &DropPlan, now: u64) -> bool {
    let key = |k: &str| doc.blocks.iter().position(|b| b.id == k && is_task(b));
    let Some(from) = key(&plan.key) else { return false };
    let new = apply_edits(&doc.blocks[from].source, &plan.edits);
    let moved = plan.place.as_ref().and_then(|p| {
        let (anchor, before) = match p {
            Place::Before(k) => (k, true),
            Place::After(k) => (k, false),
        };
        let a = key(anchor)?;
        let end = doc.subtree_end(from);
        let to = kanban::insertion_index(from, end, a, doc.subtree_end(a), before)?;
        kanban::moved_run(&doc.blocks, from, end, to)
    });
    let uid = doc.blocks[from].uid;
    let caret = Caret { uid, sel: 0..0 };
    let Some((lo, hi, mut run)) = moved else {
        let Some(text) = new else { return false };
        doc.history.seal();
        let changed = doc.edit_text(from, &text, 0..0, 0..0, false, now);
        doc.history.seal();
        doc.blocks[from].refresh();
        return changed;
    };
    if let Some(text) = new
        && let Some(b) = run.iter_mut().find(|b| b.uid == uid)
    {
        b.source = text;
        b.refresh();
    }
    doc.history.seal();
    doc.splice(lo, hi - lo, run, caret.clone(), caret, Class::Discrete, now);
    doc.history.seal();
    true
}

impl PageView {
    /// Every task block of the page, in block order (a card each).
    pub(crate) fn board_cards(&self) -> Vec<Card> {
        self.doc
            .blocks
            .iter()
            .filter(|b| is_task(b))
            .filter_map(|b| Some(Card { key: b.id.clone(), data: task_block::parse(&b.source)?, page: None }))
            .collect()
    }

    /// Create, update and drop the board entities so they match the page.
    pub(crate) fn refresh_boards(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ext.k.boards_dirty = false;
        let uids: Vec<u64> = self.doc.blocks.iter().filter(|b| is_board(b)).map(|b| b.uid).collect();
        self.ext.k.boards.retain(|u, _| uids.contains(u));
        if uids.is_empty() {
            return;
        }
        let cards = self.board_cards();
        let exts: std::collections::HashMap<_, _> = self.doc.blocks.iter().filter(|b| is_task(b)).filter_map(|b| Some((b.id.clone(), linked::ext(&b.source)?))).collect();
        let now = Clock::now();
        let title = self.title.to_string();
        for uid in uids {
            let Some(ix) = self.doc.index_of(uid) else { continue };
            let board = &self.doc.blocks[ix];
            let config = kanban::parse_config(&board.source);
            let link = self.page_id.clone().map(|page| BoardLink { page, block: board.id.clone(), link: linked::link(&board.source), exts: exts.clone() });
            let existing = self.ext.k.boards.get(&uid).map(|(e, _)| e.clone());
            // The clock only changes when the day does (otherwise every frame would be new data).
            let clock = existing.as_ref().map(|e| e.read(cx).data().clock).filter(|c| c.today() == now.today()).unwrap_or(now);
            let data = BoardData { config, cards: cards.clone(), clock, title: folio_i18n::tr!("views-kanban-board").into(), subtitle: Some(title.clone()), link };
            match existing {
                Some(e) => e.update(cx, |b, cx| b.set_data(data, cx)),
                None => {
                    let e = cx.new(|cx| BoardView::new(Host::Page, data, cx));
                    let sub = cx.subscribe_in(&e, window, move |this, _, ev: &BoardEvent, window, cx| this.on_board_event(uid, ev, window, cx));
                    self.ext.k.boards.insert(uid, (e, sub));
                }
            }
        }
    }

    fn write_block_source(&mut self, ix: usize, new: &str, cx: &mut Context<Self>) -> bool {
        let now = self.now_ms();
        self.doc.history.seal();
        if !self.doc.edit_text(ix, new, 0..0, 0..0, false, now) {
            return false;
        }
        self.doc.history.seal();
        self.doc.blocks[ix].refresh();
        self.remeasure_block(ix);
        self.rows_dirty = true;
        self.content_changed(cx);
        true
    }

    pub(crate) fn block_source(&self, id: &str) -> Option<String> {
        self.doc.blocks.iter().find(|b| b.id == id).map(|b| b.source.clone())
    }

    fn task_ix(&self, key: &str) -> Option<usize> {
        self.doc.blocks.iter().position(|b| b.id == key && is_task(b))
    }

    /// One task changed by `edits` (a single undo step).
    pub(crate) fn board_edit(&mut self, key: &str, edits: &[Edit], cx: &mut Context<Self>) -> bool {
        let Some(ix) = self.task_ix(key) else { return false };
        let Some(new) = apply_edits(&self.doc.blocks[ix].source, edits) else { return false };
        let new = self.next_date_of(ix, new, cx);
        self.write_block_source(ix, &new, cx)
    }

    /// A drop: the task's changes and its new place in the page, as ONE undo step.
    pub(crate) fn board_drop(&mut self, plan: &DropPlan, cx: &mut Context<Self>) -> bool {
        // A repeating card dropped on «done» is open again on its next date: it has no place among the done ones.
        if let Some(ix) = self.task_ix(&plan.key) {
            let src = &self.doc.blocks[ix].source;
            if apply_edits(src, &plan.edits).is_some_and(|new| task_block::rolled(src, &new, Clock::now().today()).is_some()) {
                return self.board_edit(&plan.key, &plan.edits, cx);
            }
        }
        let old = self.visible_uids();
        let now = self.now_ms();
        if !drop_on_doc(&mut self.doc, plan, now) {
            return false;
        }
        self.sync_rows(&old);
        self.rows_dirty = true;
        self.content_changed(cx);
        true
    }

    /// A new task for lane `lane`, after the page's last task (or the board). Returns its block id.
    fn board_add(&mut self, board: u64, lane: &str, title: &str, cx: &mut Context<Self>) -> Option<String> {
        let bix = self.doc.index_of(board)?;
        let cfg = kanban::parse_config(&self.doc.blocks[bix].source);
        let day = Clock::now().today();
        let text = kanban::new_task_text(title, &kanban::edits_for_new_card(cfg.group, lane, day))?;
        let after = self.doc.blocks.iter().rposition(is_task).map_or(bix, |t| self.doc.subtree_end(t) - 1);
        let old = self.visible_uids();
        let now = self.now_ms();
        self.doc.history.seal();
        let j = crate::kinds::insert_kind(&mut self.doc, Some(after), "task", text, &|_| {}, now)?;
        self.doc.history.seal();
        self.sync_rows(&old);
        self.rows_dirty = true;
        let id = self.doc.blocks[j].id.clone();
        self.content_changed(cx);
        Some(id)
    }

    /// A task (its block's text) at the end of the page.
    pub(crate) fn add_task_at_end(&mut self, text: String, cx: &mut Context<Self>) -> bool {
        if self.hdr.locked {
            self.locked_notice(cx);
            return false;
        }
        let (old, now) = (self.visible_uids(), self.now_ms());
        self.doc.history.seal();
        let last = self.doc.blocks.len().checked_sub(1);
        let mut b = self.doc.new_block(Kind::Other("task".into()), 0, text);
        b.refresh();
        if self.doc.insert_after(last, b, now).is_none() {
            return false;
        }
        self.doc.history.seal();
        self.sync_rows(&old);
        self.rows_dirty = true;
        self.content_changed(cx);
        true
    }

    /// Ask the window where task `key` goes.
    pub(crate) fn ask_move_task(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(ix) = self.task_ix(key) else { return };
        let title = task_block::parse(&self.doc.blocks[ix].source).map(|t| t.title).unwrap_or_default();
        cx.emit(crate::page::PageEvent::MoveTask { block: key.to_string(), title });
    }

    fn board_delete(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(ix) = self.task_ix(key) else { return };
        let end = self.doc.subtree_end(ix);
        let (old, now) = (self.visible_uids(), self.now_ms());
        let uid = self.doc.blocks[ix].uid;
        let caret = Caret { uid, sel: 0..0 };
        self.doc.history.seal();
        self.doc.splice(ix, end - ix, Vec::new(), caret.clone(), caret, Class::Discrete, now);
        self.doc.history.seal();
        self.sync_rows(&old);
        self.rows_dirty = true;
        self.content_changed(cx);
    }

    pub(crate) fn on_board_event(&mut self, uid: u64, ev: &BoardEvent, window: &mut Window, cx: &mut Context<Self>) {
        // A locked page's board can be looked at and opened full screen, nothing else; the board is put back as stored.
        if self.hdr.locked && !matches!(ev, BoardEvent::OpenPage { .. } | BoardEvent::Fullscreen(_)) {
            self.locked_notice(cx);
            self.refresh_boards(window, cx);
            return;
        }
        match ev {
            BoardEvent::Config(e) => self.board_config(uid, e, cx),
            BoardEvent::Edit { key, edits } => {
                self.board_edit(key, edits, cx);
            }
            BoardEvent::Drop(plan) => {
                self.board_drop(plan, cx);
            }
            BoardEvent::AddCard { lane, title } => {
                self.board_add(uid, lane, title, cx);
            }
            BoardEvent::AddTask => {
                let first = self.doc.index_of(uid).and_then(|i| {
                    let cfg = kanban::parse_config(&self.doc.blocks[i].source);
                    (cfg.group == kanban::Group::Status).then(|| cfg.columns.iter().find(|c| !c.hidden).map(|c| c.id.clone())).flatten()
                });
                let lane = first.unwrap_or_default();
                if let Some(id) = self.board_add(uid, &lane, "", cx) {
                    self.refresh_boards(window, cx);
                    if let Some((b, _)) = self.ext.k.boards.get(&uid) {
                        b.update(cx, |b, cx| b.open_sheet(&id, window, cx));
                    }
                }
            }
            BoardEvent::Move { key } => self.ask_move_task(key, cx),
            BoardEvent::Link => {
                if let Some(ix) = self.doc.index_of(uid) {
                    cx.emit(crate::page::PageEvent::LinkBoard { block: self.doc.blocks[ix].id.clone() });
                }
            }
            BoardEvent::Sync => {
                let (Some(ix), Some(page), Some(links)) = (self.doc.index_of(uid), self.page_id.clone(), crate::links::links(cx)) else { return };
                let b = &self.doc.blocks[ix];
                if let Some(l) = linked::link(&b.source) {
                    let id = b.id.clone();
                    links.update(cx, |x, cx| x.sync_now(&page, &id, &l.conn, cx));
                }
            }
            BoardEvent::Settle { key, here } => {
                let (Some(bix), Some(ix)) = (self.doc.index_of(uid), self.task_ix(key)) else { return };
                let board = &self.doc.blocks[bix].source;
                if let Some(new) = linked::link(board).and_then(|l| linked::settle(&self.doc.blocks[ix].source, *here, &l, &kanban::parse_config(board).columns)) {
                    self.write_block_source(ix, &new, cx);
                }
            }
            BoardEvent::Delete { key } => self.board_delete(key, cx),
            BoardEvent::OpenPage { key } => {
                if let Some((b, _)) = self.ext.k.boards.get(&uid) {
                    b.update(cx, |b, cx| b.close_sheet(cx));
                }
                self.scroll_to_block_id(key);
            }
            BoardEvent::Fullscreen(on) => self.set_board_fullscreen(uid, *on, window, cx),
        }
        self.refresh_boards(window, cx);
    }

    fn board_config(&mut self, uid: u64, e: &ConfigEdit, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.index_of(uid) else { return };
        if let Some(new) = kanban::edit_config(&self.doc.blocks[ix].source, e) {
            self.write_block_source(ix, &new, cx);
        }
    }

    /// Expand the board to the whole page area (`on`), or bring it back to its place.
    pub(crate) fn set_board_fullscreen(&mut self, uid: u64, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(board) = self.ext.k.boards.get(&uid).map(|b| b.0.clone()) else { return };
        let hold = folio_ui::tokens(cx).motion_slow;
        if on {
            let page = self.ext.k.page_bounds.get();
            let root = board.read(cx).geo.borrow().root;
            let from = gpui::Bounds::new(root.origin - page.origin, root.size);
            self.ext.k.full = Some((uid, from));
            self.ext.k.full_presence.set(true, hold, cx);
            board.update(cx, |b, cx| {
                b.set_full(true, cx);
                window.focus(&b.focus, cx);
            });
        } else {
            self.ext.k.full_presence.set(false, hold, cx);
            window.focus(&self.focus_handle, cx);
        }
    }

    /// The full-screen board: grows out of the block's place and shrinks back into it.
    pub(crate) fn render_board_full(&mut self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        use gpui::{IntoElement, ParentElement, Styled, canvas, div, px};
        if self.ext.k.boards.is_empty() {
            return Vec::new();
        }
        let cell = self.ext.k.page_bounds.clone();
        let probe = canvas(move |b, _, _| cell.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full().into_any_element();
        let mut out = vec![probe];
        let Some((uid, from)) = self.ext.k.full else { return out };
        if !self.ext.k.full_presence.mounted() {
            // Gone: the block gets its board back.
            self.ext.k.full = None;
            if let Some((b, _)) = self.ext.k.boards.get(&uid) {
                b.update(cx, |b, cx| b.set_full(false, cx));
            }
            cx.notify();
            return out;
        }
        let Some((board, _)) = self.ext.k.boards.get(&uid) else { return out };
        let t = folio_ui::tokens(cx).clone();
        let page = self.ext.k.page_bounds.get();
        let (w, h) = (page.size.width, page.size.height);
        let opening = self.ext.k.full_presence.is_open();
        let id = folio_ui::motion::replay_id("kb-full", self.ext.k.full_presence.epoch());
        let still = t.reduce_motion;
        let panel = div()
            .absolute()
            .bg(t.bg_content)
            .overflow_hidden()
            .child(board.clone())
            .with_animation(id, folio_ui::motion::anim(&t, if opening { t.motion_slow } else { t.motion_base }, if opening { t.ease_out } else { t.ease_in }), move |e, v| {
                // 0 = where the block is, 1 = the whole page area.
                let k = if still { 1. } else if opening { v } else { 1. - v };
                let lerp = |a: f32, b: f32| px(a + (b - a) * k);
                e.left(lerp(f32::from(from.origin.x), 0.))
                    .top(lerp(f32::from(from.origin.y), 0.))
                    .w(lerp(f32::from(from.size.width), f32::from(w)))
                    .h(lerp(f32::from(from.size.height), f32::from(h)))
            });
        out.push(div().absolute().top_0().left_0().size_full().child(panel).into_any_element());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drop_on_the_page_is_one_undo_step() {
        use crate::doc::Doc;
        use crate::model::prepare_blocks;
        use crate::kanban::Place;
        use crate::task_block::Status;
        use folio_core::Block;
        let task = |i: usize, col: &str, depth: u32| Block {
            id: format!("p_{i}"),
            kind: "task".into(),
            text: format!(r#"{{"columnId":"{col}","status":"{col}","title":"t{i}","v":4}}"#),
            depth,
            checked: None,
            extra: serde_json::Map::new(),
        };
        let blocks = vec![
            Block { id: "p_h".into(), kind: "kanban".into(), text: String::new(), depth: 0, checked: None, extra: serde_json::Map::new() },
            task(1, "todo", 0),
            task(2, "todo", 0),
            task(3, "in_progress", 0),
            task(4, "done", 0),
        ];
        let mut doc = Doc::new(prepare_blocks(blocks), None);
        let order = |d: &Doc| d.blocks.iter().map(|b| b.id.clone()).collect::<Vec<_>>();
        let texts = |d: &Doc| d.blocks.iter().map(|b| b.source.clone()).collect::<Vec<_>>();
        let (ids0, texts0) = (order(&doc), texts(&doc));
        // Task 1 goes to "En progreso", before task 3: status, column and place in one step.
        let plan = DropPlan {
            key: "p_1".into(),
            edits: vec![Edit::Column { id: "in_progress".into(), status: Some(Status::InProgress) }],
            place: Some(Place::Before("p_3".into())),
        };
        assert!(drop_on_doc(&mut doc, &plan, 10));
        assert_eq!(order(&doc), ["p_h", "p_2", "p_1", "p_3", "p_4"]);
        assert!(doc.blocks[2].source.contains(r#""status":"in_progress""#));
        assert!(doc.undo().is_some());
        assert_eq!((order(&doc), texts(&doc)), (ids0.clone(), texts0.clone()), "one undo restores order and text");
        // A drop without a place only rewrites the text (also one step).
        let plan = DropPlan { key: "p_4".into(), edits: vec![Edit::Column { id: "todo".into(), status: Some(Status::Todo) }], place: None };
        assert!(drop_on_doc(&mut doc, &plan, 20));
        assert!(doc.blocks[4].source.contains(r#""status":"todo""#));
        assert_eq!(order(&doc), ids0);
        assert!(doc.undo().is_some());
        assert_eq!(texts(&doc), texts0);
    }
}
