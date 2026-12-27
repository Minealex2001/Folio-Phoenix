//! What other devices change in the open page, shown in place: other blocks at once, and the text of the
//! block being edited merged into the editor, with the caret, the selection and undo where they were.
//!
//! How it stays right without locking anything:
//! 1. The page is noted as it is (`base`) and the writer is asked, after everything queued so far, for
//!    the page's rows (`theirs`): `base` plus what the others did.
//! 2. When they arrive, the page may have moved on (`ours`): [`Doc::merge_remote`] puts both together
//!    with the functions the writer uses to save (`folio_store::merge`), so both get to the same text.
//! 3. If there were edits in between, one more look once the person is still: with none in between, the
//!    page ends exactly as stored.

use std::collections::{HashMap, HashSet};
use web_time::{Duration, Instant};

use folio_core::{Block, PageMeta};
use folio_store::merge::{map_offset, merge_block, merge_order, text_edits};
use gpui::{AppContext as _, Context, SharedString};

use crate::doc::Doc;
use crate::edit::BlockOp;
use crate::history::Shift;
use crate::model::{DocBlock, prepare_blocks, renumber};
use crate::page::{PageState, PageView};

/// The page is looked at once more when nobody has typed for this long.
const IDLE: Duration = Duration::from_secs(1);
/// More places added or removed at once than this: the steps of «undo» are forgotten rather than followed.
const MAX_SHIFTS: usize = 400;

/// Where the live reading of the page is.
#[derive(Default)]
pub(crate) struct Live {
    /// Rows asked for and not here yet.
    running: bool,
    /// Something else changed meanwhile.
    again: bool,
    /// A look for when the person stops is already waiting.
    settling: bool,
}

/// What [`Doc::merge_remote`] did.
#[derive(Default, Debug, PartialEq)]
pub(crate) struct Merged {
    /// Blocks (uid) whose content changed.
    pub changed: Vec<u64>,
    /// Blocks were added, removed or moved.
    pub moved: bool,
}

impl Doc {
    /// Bring the page up to date: `theirs` are the rows made from `base` (the page as it was when they were
    /// asked for) by other devices. `lost`: blocks typed in after someone deleted them, to put back.
    /// Undoing goes on taking back only what this person did.
    pub(crate) fn merge_remote(&mut self, base: &[Block], theirs: Vec<Block>, lost: &[String]) -> Merged {
        let ours = self.blocks_snapshot();
        let mut fresh: Vec<Option<DocBlock>> = prepare_blocks(theirs).into_iter().map(Some).collect();
        let theirs: Vec<Block> = fresh.iter().flatten().map(DocBlock::to_core).collect();
        let index = |v: &[Block]| v.iter().enumerate().map(|(i, b)| (b.id.clone(), i)).collect::<HashMap<_, _>>();
        let (bi, ti, oi) = (index(base), index(&theirs), index(&ours));
        let ids = |v: &[Block]| v.iter().map(|b| b.id.clone()).collect::<Vec<_>>();
        let order = merge_order(&ids(base), &ids(&theirs), &ids(&ours), |id| {
            // Deleted here: the store is told. Deleted there: it goes, unless it was written in since.
            !oi.contains_key(id) || (bi.get(id).is_some_and(|&b| base[b] == ours[oi[id]]) && !lost.iter().any(|l| l == id))
        });

        let mut out = Merged::default();
        let mut old: Vec<Option<DocBlock>> = std::mem::take(&mut self.blocks).into_iter().map(Some).collect();
        let old_uids: Vec<u64> = old.iter().flatten().map(|b| b.uid).collect();
        let mut news: HashMap<u64, (Block, Block)> = HashMap::new();
        let mut blocks: Vec<DocBlock> = Vec::with_capacity(order.len());
        for id in &order {
            let block = match (oi.get(id), ti.get(id)) {
                (Some(&o), Some(&t)) => {
                    let mine = old[o].take().expect("each id once");
                    let now = match bi.get(id).map(|&b| &base[b]) {
                        Some(b) if *b != ours[o] => merge_block(b, &theirs[t], &ours[o]),
                        Some(_) => theirs[t].clone(),
                        // Added here since; what is here is newer.
                        None => ours[o].clone(),
                    };
                    if now == ours[o] {
                        mine
                    } else {
                        let taken = if now == theirs[t] { fresh[t].take() } else { None };
                        let mut b = taken.unwrap_or_else(|| prepare_blocks(vec![now.clone()]).remove(0));
                        (b.uid, b.collapsed) = (mine.uid, mine.collapsed);
                        out.changed.push(b.uid);
                        news.insert(b.uid, (ours[o].clone(), now));
                        b
                    }
                }
                (Some(&o), None) => {
                    let mine = old[o].take().expect("each id once");
                    if bi.contains_key(id) {
                        // Someone deleted it while this person wrote in it: it comes back with the text.
                        let prev = blocks.last().map(|b: &DocBlock| b.id.clone());
                        let next = if prev.is_none() { order.get(1).cloned() } else { None };
                        self.push_op(BlockOp::Insert { prev, next, block: ours[o].clone() });
                    }
                    mine
                }
                (None, Some(&t)) => {
                    let mut b = fresh[t].take().expect("each id once");
                    b.uid = self.fresh_uid();
                    b
                }
                (None, None) => continue,
            };
            blocks.push(block);
        }
        self.blocks = blocks;
        let new_uids: Vec<u64> = self.blocks.iter().map(|b| b.uid).collect();
        out.moved = new_uids != old_uids;
        if out.moved {
            let shifts = shifts(&old_uids, &new_uids);
            if shifts.len() > MAX_SHIFTS {
                self.history.clear();
            } else {
                shifts.into_iter().for_each(|s| self.history.rebase(s));
            }
        }
        if !news.is_empty() {
            self.history.each(|b, caret| {
                let Some((was, now)) = news.get(&b.uid) else { return };
                let mine = b.to_core();
                let merged = merge_block(was, now, &mine);
                if merged == mine {
                    return;
                }
                if let Some(c) = caret.filter(|c| c.uid == b.uid) {
                    let e = text_edits(&mine.text, &merged.text);
                    let start = map_offset(&e, c.sel.start.min(mine.text.len()), false);
                    c.sel = start..map_offset(&e, c.sel.end.min(mine.text.len()), false).max(start);
                }
                let mut nb = prepare_blocks(vec![merged]).remove(0);
                (nb.uid, nb.collapsed) = (b.uid, b.collapsed);
                *b = nb;
            });
        }
        if out.moved || !out.changed.is_empty() {
            renumber(&mut self.blocks);
        }
        out
    }
}

/// The places removed and added, one after another, that turn `old` into `new` (both without repeats).
fn shifts(old: &[u64], new: &[u64]) -> Vec<Shift> {
    let at: HashMap<u64, usize> = old.iter().enumerate().map(|(i, u)| (*u, i)).collect();
    let common: Vec<(usize, usize)> = new.iter().enumerate().filter_map(|(j, u)| Some((*at.get(u)?, j))).collect();
    let keep = crate::edit::longest_increasing(&common.iter().map(|c| c.0).collect::<Vec<_>>());
    let (stay_old, stay_new): (HashSet<usize>, HashSet<usize>) = common.iter().zip(keep).filter(|(_, k)| *k).map(|(c, _)| *c).unzip();
    let removed = (0..old.len()).rev().filter(|i| !stay_old.contains(i)).map(Shift::Removed);
    removed.chain((0..new.len()).filter(|j| !stay_new.contains(j)).map(Shift::Added)).collect()
}

impl PageView {
    /// Other devices changed this page (or may have): bring it up to date.
    pub(crate) fn live_refresh(&mut self, cx: &mut Context<Self>) {
        if self.live.running {
            self.live.again = true;
            return;
        }
        let (Some(w), Some(page)) = (self.writer.clone(), self.page_id.clone()) else { return };
        if !matches!(self.state, PageState::Ready) {
            // Being read right now: once it is here.
            if matches!(self.state, PageState::Loading) {
                self.live_later(Duration::from_millis(200), cx);
            }
            return;
        }
        self.live.running = true;
        self.synced_changed();
        let base = self.doc.blocks_snapshot();
        let opened = self.doc_epoch;
        let rx = w.run_job("remote changes", {
            let page = page.clone();
            move |s| Ok((s.page_meta(&page)?, s.load_blocks(&page)?))
        });
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(30)) }).await;
            this.update(cx, |p, cx| {
                p.live.running = false;
                let same = p.doc_epoch == opened && p.page_id.as_deref() == Some(page.as_str()) && matches!(p.state, PageState::Ready);
                match r {
                    Ok(Ok((Some(meta), rows))) if same => {
                        let lost = w.take_lost(&page);
                        let moved_on = base != p.doc.blocks_snapshot();
                        p.live_meta(&meta, cx);
                        p.live_blocks(&base, rows, &lost, cx);
                        if moved_on || !lost.is_empty() {
                            p.live_later(IDLE, cx);
                        }
                    }
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => crate::diag::warn("sync: could not read the open page again", &[("error", crate::diag::text(&e))]),
                    Err(e) => crate::diag::warn("sync: could not read the open page again", &[("error", crate::diag::err(&e))]),
                }
                if std::mem::take(&mut p.live.again) {
                    p.live_refresh(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// [`Self::live_refresh`] once nobody has typed for `wait`.
    fn live_later(&mut self, wait: Duration, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.live.settling, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(wait).await;
                let still = this.update(cx, |p, cx| {
                    if p.last_edit.is_some_and(|t| t.elapsed() < wait) {
                        return false;
                    }
                    p.live.settling = false;
                    p.live_refresh(cx);
                    true
                });
                if still.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
    }

    fn live_blocks(&mut self, base: &[Block], rows: Vec<Block>, lost: &[String], cx: &mut Context<Self>) {
        let t0 = Instant::now();
        let old = self.visible_uids();
        let cell = self.editing_ix().zip(self.ext.editing_cell).filter(|(ix, _)| matches!(self.doc.blocks[*ix].kind, crate::model::Kind::Table)).map(|(ix, (r, c))| (self.doc.blocks[ix].table().clone(), r, c));
        let m = self.doc.merge_remote(base, rows, lost);
        self.send_changes();
        if m.changed.is_empty() && !m.moved {
            return;
        }
        crate::diag::debug("sync: open page brought up to date", &[("changed", m.changed.len().into()), ("moved", m.moved.into()), ("ms", crate::diag::since(t0))]);
        self.sync_rows(&old);
        for &uid in &m.changed {
            self.remeasure_uid(uid);
        }
        match (self.editing, self.editing_ix()) {
            // The block being edited is gone.
            (Some(_), None) => self.end_editing(None, cx),
            (Some(uid), Some(ix)) if m.changed.contains(&uid) => self.live_editor(ix, cell, cx),
            _ => {}
        }
        self.stats_dirty = true;
        self.ext.k.boards_dirty = true;
        self.ext.db.dirty = true;
        self.last_change = Instant::now();
        cx.emit(crate::page::PageEvent::Changed);
        cx.notify();
    }

    /// The text of the block being edited changed: the editor shows it.
    fn live_editor(&mut self, ix: usize, cell: Option<(std::sync::Arc<crate::table::Table>, usize, usize)>, cx: &mut Context<Self>) {
        let b = &self.doc.blocks[ix];
        let text = if matches!(b.kind, crate::model::Kind::Table) {
            let now = b.table();
            match (cell, self.ext.editing_cell) {
                // The same cell of a table of the same size; if rows or columns came or went, it may be another.
                (Some((was, r, c)), Some(_)) if was.row_count() == now.row_count() && was.cols == now.cols => now.cell(r, c).to_string(),
                _ => return self.end_editing(None, cx),
            }
        } else if crate::task_view::is_task(&b.kind) {
            match crate::task_block::parse(&b.source) {
                Some(t) => t.title,
                None => return self.end_editing(None, cx),
            }
        } else if b.kind.is_editable() {
            b.source.clone()
        } else {
            return;
        };
        let code = self.code_mode_of(ix);
        if let Some(e) = self.editor.as_ref().map(|(e, _)| e.clone()) {
            e.update(cx, |e, cx| {
                if e.is_code() == code.is_some() {
                    e.set_remote(&text, cx);
                } else {
                    e.set_code(code);
                    e.set_remote(&text, cx);
                    e.restyle(cx);
                }
            });
        }
    }

    /// The header: what others changed, except what is being typed here.
    fn live_meta(&mut self, meta: &PageMeta, cx: &mut Context<Self>) {
        if !self.hdr.loaded {
            return;
        }
        let now = crate::page_props::HeaderMeta::from_extra(&meta.extra);
        let emoji = meta.emoji.clone().filter(|e| !e.trim().is_empty()).map(SharedString::from);
        let locked = meta.extra.get("locked").and_then(serde_json::Value::as_bool) == Some(true);
        if now != self.hdr.meta {
            self.set_full_width_now(now.full_width, cx);
            if now.props_collapsed != self.hdr.meta.props_collapsed {
                let hold = folio_ui::tokens(cx).motion_base;
                self.hdr.fold.set(!now.props_collapsed, hold, cx);
            }
            self.hdr.meta = now;
            self.header_changed(cx);
        }
        if emoji != self.emoji {
            self.emoji = emoji;
            self.header_changed(cx);
        }
        if locked != self.hdr.lock.is_open() {
            let hold = folio_ui::tokens(cx).motion_base;
            self.hdr.lock.set(locked, hold, cx);
            self.apply_locked(locked, cx);
        }
        self.retitle(&meta.id, &meta.title, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Caret;
    use proptest::prelude::*;

    fn blk(id: &str, text: &str) -> Block {
        Block { id: id.into(), kind: "paragraph".into(), text: text.into(), depth: 0, checked: None, extra: Default::default() }
    }

    fn doc(list: &[(&str, &str)]) -> Doc {
        Doc::new(prepare_blocks(list.iter().map(|(i, t)| blk(i, t)).collect()), Some("p"))
    }

    fn shown(d: &Doc) -> Vec<(String, String)> {
        d.blocks.iter().map(|b| (b.id.clone(), b.source.clone())).collect()
    }

    fn list(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    fn typed(d: &mut Doc, ix: usize, text: &str) {
        let n = d.blocks[ix].source.len();
        d.edit_text(ix, text, n..n, text.len()..text.len(), true, 0);
    }

    #[test]
    fn letters_of_both_stay_and_undo_takes_back_only_ours() {
        let mut d = doc(&[("a", "one"), ("b", "two")]);
        let uid = d.blocks[0].uid;
        let base = d.blocks_snapshot();
        typed(&mut d, 0, "one, mine");
        let m = d.merge_remote(&base, vec![blk("n", "new"), blk("a", "The one"), blk("b", "two!")], &[]);
        assert_eq!(shown(&d), list(&[("n", "new"), ("a", "The one, mine"), ("b", "two!")]));
        assert_eq!((d.blocks[1].uid, m.moved, m.changed.len()), (uid, true, 2));
        let a = d.undo().unwrap();
        assert_eq!(shown(&d), list(&[("n", "new"), ("a", "The one"), ("b", "two!")]));
        assert_eq!(a.caret, Caret { uid, sel: 7..7 });
        d.redo().unwrap();
        assert_eq!(d.blocks[1].source, "The one, mine");
    }

    #[test]
    fn a_block_deleted_there_goes_unless_written_in() {
        let mut d = doc(&[("a", "one"), ("b", "two"), ("c", "three")]);
        let base = d.blocks_snapshot();
        d.take_ops();
        typed(&mut d, 1, "two, more");
        d.take_ops();
        d.merge_remote(&base, vec![blk("a", "one")], &[]);
        assert_eq!(shown(&d), list(&[("a", "one"), ("b", "two, more")]));
        assert!(matches!(d.take_ops().as_slice(), [BlockOp::Insert { prev: Some(p), block, .. }] if p == "a" && block.text == "two, more"));
        // Typed before the rows were asked for, but the save came too late.
        let base = d.blocks_snapshot();
        d.merge_remote(&base, vec![blk("a", "one")], &["b".to_string()]);
        assert_eq!(d.blocks.len(), 2);
        assert_eq!(d.take_ops().len(), 1);
        d.merge_remote(&base, vec![blk("a", "one")], &[]);
        assert_eq!(d.blocks.len(), 1);
    }

    #[test]
    fn nothing_new_changes_nothing() {
        let mut d = doc(&[("a", "one"), ("b", "two")]);
        let base = d.blocks_snapshot();
        assert_eq!(d.merge_remote(&base, base.clone(), &[]), Merged::default());
        typed(&mut d, 0, "one!");
        assert_eq!(d.merge_remote(&base, base.clone(), &[]), Merged::default());
        assert_eq!(d.blocks[0].source, "one!");
    }

    #[test]
    fn letters_that_came_in_between_are_not_saved_twice() {
        let text = |base: &str, text: &str| BlockOp::Text { id: "a".into(), text: text.into(), base: Some(base.into()) };
        let mut q = text("one", "one!");
        assert!(crate::edit::join_text(&mut q, Some("one!"), "one!!"));
        assert_eq!(q, text("one", "one!!"));
        // Their «The » is in the page by now.
        assert!(!crate::edit::join_text(&mut q, Some("The one!!"), "The one!!!"));
        assert_eq!(q, text("one", "one!!"));
    }

    #[test]
    fn a_locked_page_still_follows_the_others() {
        let mut d = doc(&[("a", "one")]);
        d.locked = true;
        let base = d.blocks_snapshot();
        d.merge_remote(&base, vec![blk("a", "two")], &[]);
        assert_eq!(d.blocks[0].source, "two");
    }

    // ------------------------------------------------------------ two people, any order

    #[derive(Clone, Debug)]
    enum Step {
        /// This person writes (inserts or deletes) in the open page.
        Type { block: usize, at: usize, del: bool },
        Split { block: usize },
        Join { block: usize },
        Move { block: usize, to: usize },
        /// Another device writes in the stored page.
        TheyType { block: usize, at: usize, del: bool },
        TheyAdd { at: usize },
        TheyDelete { block: usize },
        /// The writer saves one queued change.
        Save,
        /// The rows are asked for (everything queued is saved first), or have arrived.
        Ask,
        Arrive,
        Undo,
        Redo,
    }

    fn step() -> impl Strategy<Value = Step> {
        let n = || 0usize..12;
        prop_oneof![
            6 => (n(), n(), any::<bool>()).prop_map(|(block, at, del)| Step::Type { block, at, del }),
            1 => n().prop_map(|block| Step::Split { block }),
            1 => n().prop_map(|block| Step::Join { block }),
            1 => (n(), n()).prop_map(|(block, to)| Step::Move { block, to }),
            6 => (n(), n(), any::<bool>()).prop_map(|(block, at, del)| Step::TheyType { block, at, del }),
            1 => n().prop_map(|at| Step::TheyAdd { at }),
            1 => n().prop_map(|block| Step::TheyDelete { block }),
            3 => Just(Step::Save),
            2 => Just(Step::Ask),
            3 => Just(Step::Arrive),
            1 => Just(Step::Undo),
            1 => Just(Step::Redo),
        ]
    }

    /// Queue changes as the writer does.
    fn enqueue(queue: &mut std::collections::VecDeque<BlockOp>, ops: Vec<BlockOp>) {
        for op in ops {
            let last = queue.iter_mut().rev().find(|q| q.block_id() == op.block_id());
            if let (BlockOp::Text { text, base, .. }, Some(q)) = (&op, last)
                && crate::edit::join_text(q, base.as_deref(), text)
            {
                continue;
            }
            if let BlockOp::Delete { id } = &op {
                queue.retain(|q| !matches!(q, BlockOp::Text { id: i, .. } if i == id));
            }
            queue.push_back(op);
        }
    }

    fn change(s: &str, at: usize, del: bool, c: char) -> String {
        let mut v: Vec<char> = s.chars().collect();
        if del && !v.is_empty() {
            v.remove(at % v.len());
        } else {
            v.insert(at % (v.len() + 1), c);
        }
        v.into_iter().collect()
    }

    /// The stored page, as the writer and the other device change it.
    struct Rows(folio_store::Store, String, #[allow(dead_code)] tempfile::TempDir);

    impl Rows {
        fn new(d: &Doc) -> Rows {
            let dir = tempfile::TempDir::new().unwrap();
            let mut s = folio_store::Store::create(&dir.path().join("t.db"), Default::default()).unwrap();
            let p = s.create_page(None, "p").unwrap().id;
            for b in s.load_blocks(&p).unwrap() {
                s.delete_block(&p, &b.id).unwrap();
            }
            for b in d.blocks_snapshot() {
                s.insert_block(&p, None, None, &b).unwrap();
            }
            Rows(s, p, dir)
        }
        fn list(&self) -> Vec<Block> {
            self.0.load_blocks(&self.1).unwrap()
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, cases: std::env::var("FOLIO_CRDT_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(48), max_shrink_iters: 2000, .. ProptestConfig::default() })]
        /// Whatever the order of typing, saving and reading, the page ends as stored, and no letter that
        /// nobody deleted is lost.
        #[test]
        fn the_page_ends_as_stored(steps in proptest::collection::vec(step(), 1..50)) {
            let mut d = doc(&[("a", "first"), ("b", "second"), ("c", "")]);
            let mut rows = Rows::new(&d);
            let mut queue: std::collections::VecDeque<BlockOp> = Default::default();
            let mut lost: Vec<String> = Vec::new();
            let mut asked: Option<(Vec<Block>, Vec<Block>)> = None;
            let mut n = 0;
            let save = |rows: &mut Rows, q: &mut std::collections::VecDeque<BlockOp>, lost: &mut Vec<String>, all: bool| {
                while let Some(op) = q.pop_front() {
                    let page = rows.1.clone();
                    let ok = crate::edit::apply(&mut rows.0, &page, &op).unwrap();
                    if let (false, BlockOp::Text { id, .. }) = (ok, &op) {
                        lost.push(id.clone());
                    }
                    if !all {
                        break;
                    }
                }
            };
            for st in steps.into_iter().chain([Step::Arrive, Step::Ask, Step::Arrive, Step::Ask, Step::Arrive]) {
                n += 1;
                let len = d.blocks.len();
                match st {
                    Step::Type { block, at, del } if len > 0 => {
                        let ix = block % len;
                        let new = change(&d.blocks[ix].source, at, del, 'o');
                        d.edit_text(ix, &new, 0..0, 0..0, true, n * 400);
                    }
                    Step::Split { block } if len > 0 => {
                        let ix = block % len;
                        let k = d.blocks[ix].source.len() / 2;
                        d.enter(ix, k..k, n * 400);
                    }
                    Step::Join { block } if len > 1 => {
                        let ix = 1 + block % (len - 1);
                        d.backspace_at_start(ix, Some(ix - 1), n * 400);
                    }
                    Step::Move { block, to } if len > 1 => {
                        d.move_subtree(block % len, to % (len + 1), 0, n * 400);
                    }
                    Step::TheyType { block, at, del } => {
                        let l = rows.list();
                        if !l.is_empty() {
                            let b = &l[block % l.len()];
                            let (page, new) = (rows.1.clone(), change(&b.text, at, del, 't'));
                            rows.0.update_block_text(&page, &b.id, &new).unwrap();
                        }
                    }
                    Step::TheyAdd { at } => {
                        let l = rows.list();
                        let prev = (!l.is_empty()).then(|| l[at % l.len()].id.clone());
                        let page = rows.1.clone();
                        rows.0.insert_block(&page, prev.as_deref(), None, &blk(&format!("t{n}"), "tt")).unwrap();
                    }
                    Step::TheyDelete { block } => {
                        let l = rows.list();
                        if !l.is_empty() {
                            let page = rows.1.clone();
                            rows.0.delete_block(&page, &l[block % l.len()].id).unwrap();
                        }
                    }
                    Step::Save => save(&mut rows, &mut queue, &mut lost, false),
                    Step::Ask if asked.is_none() => {
                        let base = d.blocks_snapshot();
                        save(&mut rows, &mut queue, &mut lost, true);
                        asked = Some((base, rows.list()));
                    }
                    Step::Arrive => {
                        if let Some((base, theirs)) = asked.take() {
                            d.merge_remote(&base, theirs, &std::mem::take(&mut lost));
                        }
                    }
                    Step::Undo => {
                        d.undo();
                    }
                    Step::Redo => {
                        d.redo();
                    }
                    _ => {}
                }
                enqueue(&mut queue, d.take_ops());
                let mut seen = HashSet::new();
                prop_assert!(d.blocks.iter().all(|b| seen.insert(b.uid)) && d.blocks.iter().map(|b| &b.id).collect::<HashSet<_>>().len() == d.blocks.len());
            }
            save(&mut rows, &mut queue, &mut lost, true);
            let stored: Vec<_> = rows.list().into_iter().map(|b| (b.id, b.text)).collect();
            prop_assert_eq!(shown(&d), stored);
        }

        /// Two people only add letters to the same text, each letter its own: all are there, once.
        #[test]
        fn every_letter_is_there_once(steps in proptest::collection::vec((0usize..6, 0usize..40), 1..60)) {
            let mut d = doc(&[("a", "=")]);
            let mut rows = Rows::new(&d);
            let page = rows.1.clone();
            let mut queue = std::collections::VecDeque::new();
            let mut asked: Option<(Vec<Block>, Vec<Block>)> = None;
            let mut typed = 0u32;
            for (what, at) in steps.into_iter().chain([(5, 0), (4, 0), (5, 0)]) {
                let c = char::from_u32(0x4e00 + typed).unwrap();
                match what {
                    0 | 1 => {
                        typed += 1;
                        let new = change(&d.blocks[0].source, at, false, c);
                        d.edit_text(0, &new, 0..0, 0..0, true, u64::from(typed) * 400);
                        enqueue(&mut queue, d.take_ops());
                    }
                    2 => {
                        typed += 1;
                        let new = change(&rows.list()[0].text, at, false, c);
                        rows.0.update_block_text(&page, "a", &new).unwrap();
                    }
                    3 => {
                        if let Some(op) = queue.pop_front() {
                            crate::edit::apply(&mut rows.0, &page, &op).unwrap();
                        }
                    }
                    4 if asked.is_none() => {
                        let base = d.blocks_snapshot();
                        for op in queue.drain(..) {
                            crate::edit::apply(&mut rows.0, &page, &op).unwrap();
                        }
                        asked = Some((base, rows.list()));
                    }
                    _ => {
                        if let Some((base, theirs)) = asked.take() {
                            d.merge_remote(&base, theirs, &[]);
                        }
                    }
                }
            }
            let mut got: Vec<char> = d.blocks[0].source.chars().collect();
            got.sort();
            let want: Vec<char> = std::iter::once('=').chain((0..typed).map(|i| char::from_u32(0x4e00 + i).unwrap())).collect();
            prop_assert_eq!(got, want);
            prop_assert_eq!(&d.blocks[0].source, &rows.list()[0].text);
        }
    }
}
