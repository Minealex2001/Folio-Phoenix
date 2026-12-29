//! The editable document of one page: the block list plus everything that
//! changes it. No GPUI types; `PageView` drives this and mirrors the changes
//! into the virtualized list.
//!
//! All mutations go through [`Doc::splice`] (or undo/redo), so history, the
//! list of store changes (`take_ops`) and numbering have exactly one place to
//! hook into.

use std::ops::Range;

use folio_core::Block;

use crate::edit::{BlockOp, diff_splice};
use crate::history::{Applied, Caret, Class, History};
use crate::ids;
use crate::model::{DocBlock, Kind, prepare_blocks, renumber};
use crate::ops::{self, BackspacePlan, EnterPlan};
use crate::shortcuts::Shortcut;

pub struct Doc {
    pub blocks: Vec<DocBlock>,
    pub history: History<DocBlock>,
    /// Store changes made since the last `take_ops`, in order.
    ops: Vec<BlockOp>,
    next_uid: u64,
    id_prefix: String,
    /// A locked page (`locked` in its meta): no edit changes the blocks, whoever asks (typing, Quill, a
    /// board inside the page). The backstop; the interface hides the controls and says why.
    pub locked: bool,
}

/// Result of a structural edit: where the caret goes afterwards.
#[derive(Debug, Clone, PartialEq)]
pub struct Edited {
    pub caret: Caret,
}

impl Doc {
    pub fn new(blocks: Vec<DocBlock>, page_id: Option<&str>) -> Self {
        // Existing ids set the style; the page id is the fallback for new pages.
        let id_prefix = ids::page_prefix(blocks.iter().map(|b| b.id.as_str()))
            .or_else(|| page_id.map(str::to_string))
            .unwrap_or_else(|| "new".to_string());
        let next_uid = blocks.iter().map(|b| b.uid + 1).max().unwrap_or(0);
        Doc {
            blocks,
            history: History::new(),
            ops: Vec::new(),
            next_uid,
            id_prefix,
            locked: false,
        }
    }

    /// The store changes made by edits since the last call.
    pub fn take_ops(&mut self) -> Vec<BlockOp> {
        std::mem::take(&mut self.ops)
    }

    pub fn index_of(&self, uid: u64) -> Option<usize> {
        self.blocks.iter().position(|b| b.uid == uid)
    }

    pub fn new_block(&mut self, kind: Kind, depth: u32, text: String) -> DocBlock {
        let uid = self.next_uid;
        self.next_uid += 1;
        DocBlock::new_text(uid, ids::new_block_id(&self.id_prefix), kind, depth, text)
    }

    /// Every block as a core `Block`, ready for saving.
    pub fn blocks_snapshot(&self) -> Vec<Block> {
        self.blocks.iter().map(DocBlock::to_core).collect()
    }

    /// Replace `blocks[at..at + remove]` by `new`, recording history.
    #[allow(clippy::too_many_arguments)]
    pub fn splice(
        &mut self,
        at: usize,
        remove: usize,
        new: Vec<DocBlock>,
        before: Caret,
        after: Caret,
        class: Class,
        now_ms: u64,
    ) {
        if self.locked {
            return;
        }
        let at = at.min(self.blocks.len());
        let end = (at + remove).min(self.blocks.len());
        let (at, end, new) = if class == Class::Discrete { crate::columns::keep_places(&self.blocks, at, end, new) } else { (at, end, new) };
        let inserted_len = new.len();
        let removed: Vec<DocBlock> = self.blocks.splice(at..end, new.iter().cloned()).collect();
        self.ops.extend(diff_splice(&self.blocks, at, &removed, inserted_len));
        self.history.record(at, removed, new, before, after, class, now_ms);
        if class == Class::Discrete {
            renumber(&mut self.blocks);
        }
    }

    /// A store change that is not an edit of the person (see `page_live.rs`).
    pub(crate) fn push_op(&mut self, op: BlockOp) {
        self.ops.push(op);
    }

    pub(crate) fn fresh_uid(&mut self) -> u64 {
        self.next_uid += 1;
        self.next_uid - 1
    }

    pub fn undo(&mut self) -> Option<Applied<DocBlock>> {
        if self.locked {
            return None;
        }
        let a = self.history.undo(&mut self.blocks)?;
        self.after_apply(&a);
        Some(a)
    }

    pub fn redo(&mut self) -> Option<Applied<DocBlock>> {
        if self.locked {
            return None;
        }
        let a = self.history.redo(&mut self.blocks)?;
        self.after_apply(&a);
        Some(a)
    }

    fn after_apply(&mut self, a: &Applied<DocBlock>) {
        let range = a.at..(a.at + a.inserted_len).min(self.blocks.len());
        for b in &mut self.blocks[range] {
            b.refresh();
        }
        self.ops.extend(diff_splice(&self.blocks, a.at, &a.removed, a.inserted_len));
        renumber(&mut self.blocks);
    }

    // -- edits -------------------------------------------------------------

    /// The text of block `ix` became `new_text` (typing, deleting, pasting).
    /// Returns false if nothing changed.
    pub fn edit_text(
        &mut self,
        ix: usize,
        new_text: &str,
        before: Range<usize>,
        after: Range<usize>,
        coalesce: bool,
        now_ms: u64,
    ) -> bool {
        if self.locked {
            return false;
        }
        let Some(old) = self.blocks.get(ix) else {
            return false;
        };
        if old.source == new_text {
            return false;
        }
        let uid = old.uid;
        let class = match new_text.len().cmp(&old.source.len()) {
            _ if !coalesce => Class::Discrete,
            std::cmp::Ordering::Greater if new_text.len() - old.source.len() <= 16 => {
                Class::Insert(uid)
            }
            std::cmp::Ordering::Less => Class::Delete(uid),
            _ => Class::Discrete,
        };
        let mut nb = old.clone();
        nb.source = new_text.to_string();
        // Edited by hand: no longer «written by Quill» (the old app cleared `aiGenerated` the same way).
        for k in [crate::page_quill::MARK, crate::page_quill::MARK_MODEL, crate::page_quill::MARK_AT] {
            nb.extra.remove(k);
        }
        self.splice(
            ix,
            1,
            vec![nb],
            Caret { uid, sel: before },
            Caret { uid, sel: after },
            class,
            now_ms,
        );
        true
    }

    /// Enter at selection `sel` in block `ix`.
    pub fn enter(&mut self, ix: usize, sel: Range<usize>, now_ms: u64) -> Option<Edited> {
        if self.locked {
            return None;
        }
        let b = self.blocks.get(ix)?;
        if !b.kind.is_text() {
            return None;
        }
        let uid = b.uid;
        let before = Caret { uid, sel: sel.clone() };
        // Enter in an empty line at the end of a callout goes out of it.
        if matches!(b.kind, Kind::Paragraph) && crate::text::is_blank(&b.source) && self.ends_callout(ix) {
            let mut nb = b.clone();
            nb.depth -= 1;
            self.splice(ix, 1, vec![nb], before.clone(), before.clone(), Class::Discrete, now_ms);
            return Some(Edited { caret: before });
        }
        match ops::enter_plan(&b.kind, &b.source, sel) {
            EnterPlan::ToParagraph => {
                let mut nb = b.clone();
                nb.set_kind(Kind::Paragraph);
                nb.checked = false;
                nb.source.clear();
                let after = Caret { uid, sel: 0..0 };
                self.splice(ix, 1, vec![nb], before, after.clone(), Class::Discrete, now_ms);
                Some(Edited { caret: after })
            }
            EnterPlan::Split {
                left,
                right,
                new_kind,
            } => {
                let mut l = b.clone();
                l.source = left;
                // What is written after a callout's own words is inside of it.
                let depth = b.depth + u32::from(matches!(b.kind, Kind::Callout { .. }) && b.depth < ops::MAX_DEPTH);
                let mut r = self.new_block(new_kind, depth, right);
                r.checked = false;
                let after = Caret { uid: r.uid, sel: 0..0 };
                self.splice(ix, 1, vec![l, r], before, after.clone(), Class::Discrete, now_ms);
                Some(Edited { caret: after })
            }
        }
    }

    /// Whether the block at `ix` is right under a callout, and the last of it.
    fn ends_callout(&self, ix: usize) -> bool {
        let depth = self.blocks[ix].depth;
        let up = self.blocks[..ix].iter().rposition(|b| b.depth < depth);
        up.is_some_and(|p| matches!(self.blocks[p].kind, Kind::Callout { .. }) && self.blocks[p].depth + 1 == depth && self.subtree_end(p) == ix + 1)
    }

    /// Backspace at offset 0 of block `ix`. `prev` is the previous *visible*
    /// block, which must be adjacent to merge into it.
    pub fn backspace_at_start(
        &mut self,
        ix: usize,
        prev: Option<usize>,
        now_ms: u64,
    ) -> Option<Edited> {
        if self.locked {
            return None;
        }
        let b = self.blocks.get(ix)?;
        let uid = b.uid;
        let before = Caret { uid, sel: 0..0 };
        if matches!(b.kind, Kind::Code { .. }) {
            // Backspace at the start of an empty code block turns it back into a paragraph;
            // with code in it nothing happens (code only ever merges with code, and the
            // old app does not even do that on Backspace).
            if !b.source.is_empty() {
                return None;
            }
            let mut nb = b.clone();
            nb.set_kind(Kind::Paragraph);
            nb.extra.remove("codeLanguage");
            nb.extra.remove("codeWrap");
            self.splice(ix, 1, vec![nb], before.clone(), before.clone(), Class::Discrete, now_ms);
            return Some(Edited { caret: before });
        }
        match ops::backspace_plan(&b.kind) {
            BackspacePlan::ToParagraph => {
                if !b.kind.is_text() {
                    return None;
                }
                let mut nb = b.clone();
                nb.set_kind(Kind::Paragraph);
                nb.checked = false;
                self.splice(ix, 1, vec![nb], before.clone(), before.clone(), Class::Discrete, now_ms);
                Some(Edited { caret: before })
            }
            BackspacePlan::MergeIntoPrevious => {
                let p = prev.filter(|&p| p + 1 == ix)?;
                let prev_block = self.blocks.get(p)?;
                if prev_block.kind.is_text() {
                    let (text, join) = ops::merge_text(&prev_block.source, &b.source);
                    let mut np = prev_block.clone();
                    np.source = text;
                    let after = Caret { uid: np.uid, sel: join..join };
                    self.splice(p, 2, vec![np], before, after.clone(), Class::Discrete, now_ms);
                    Some(Edited { caret: after })
                } else if crate::text::is_blank(&b.source) {
                    // An empty paragraph after a divider/code block just goes away.
                    let after = Caret { uid: prev_block.uid, sel: 0..0 };
                    self.splice(ix, 1, Vec::new(), before, after.clone(), Class::Discrete, now_ms);
                    Some(Edited { caret: after })
                } else {
                    None
                }
            }
        }
    }

    /// Delete at the end of block `ix`: pull the next block's text in.
    /// `next` is the next *visible* block, which must be adjacent.
    pub fn delete_at_end(&mut self, ix: usize, next: Option<usize>, now_ms: u64) -> Option<Edited> {
        if self.locked {
            return None;
        }
        let b = self.blocks.get(ix)?;
        let n = next.filter(|&n| n == ix + 1)?;
        let next_block = self.blocks.get(n)?;
        if !b.kind.is_text() || !next_block.kind.is_text() {
            return None;
        }
        let (text, join) = ops::merge_text(&b.source, &next_block.source);
        let mut nb = b.clone();
        nb.source = text;
        let caret = Caret { uid: b.uid, sel: join..join };
        self.splice(ix, 2, vec![nb], caret.clone(), caret.clone(), Class::Discrete, now_ms);
        Some(Edited { caret })
    }

    /// Replace kind (and optionally text) of block `ix`.
    #[allow(clippy::too_many_arguments)]
    pub fn convert(
        &mut self,
        ix: usize,
        kind: Kind,
        checked: bool,
        new_text: Option<String>,
        before: Caret,
        after: Caret,
        now_ms: u64,
    ) -> Option<Edited> {
        if self.locked {
            return None;
        }
        let b = self.blocks.get(ix)?;
        let mut nb = b.clone();
        nb.set_kind(kind);
        nb.checked = checked;
        if let Some(t) = new_text {
            nb.source = t;
        }
        self.splice(ix, 1, vec![nb], before, after.clone(), Class::Discrete, now_ms);
        Some(Edited { caret: after })
    }

    /// Index one past the last block of the subtree rooted at `ix`: the block
    /// and the deeper blocks that follow it.
    pub fn subtree_end(&self, ix: usize) -> usize {
        let Some(b) = self.blocks.get(ix) else { return ix };
        let d = b.depth;
        let mut end = ix + 1;
        while end < self.blocks.len() && self.blocks[end].depth > d {
            end += 1;
        }
        end
    }

    /// Drag: move the subtree rooted at `from` so that it sits before block
    /// `to` (an index into the current list, `blocks.len()` = the end) and
    /// give its root depth `depth` (the children keep their offset). One undo
    /// step; the store only sees `Move`s (see `edit::rotation_ops`).
    pub fn move_subtree(&mut self, from: usize, to: usize, depth: u32, now_ms: u64) -> Option<Edited> {
        if self.locked {
            return None;
        }
        let end = self.subtree_end(from);
        if from >= self.blocks.len() || to > self.blocks.len() {
            return None;
        }
        let root_depth = self.blocks[from].depth;
        let same_place = (from..=end).contains(&to);
        if same_place && depth == root_depth {
            return None;
        }
        // The affected run and where the chunk lands inside it.
        let (lo, hi) = if same_place { (from, end) } else { (from.min(to), end.max(to)) };
        let chunk: Vec<DocBlock> = self.blocks[from..end]
            .iter()
            .map(|b| {
                let mut nb = b.clone();
                nb.depth = (b.depth + depth).saturating_sub(root_depth);
                nb
            })
            .collect();
        let mut run: Vec<DocBlock> = self.blocks[lo..hi].to_vec();
        let uid = self.blocks[from].uid;
        let at_in_run = if same_place {
            0
        } else if to < from {
            // chunk goes before `to`, which is inside the run at to - lo
            run.drain(from - lo..end - lo);
            to - lo
        } else {
            run.drain(0..end - from);
            to - end
        };
        if same_place {
            run.splice(0..chunk.len(), chunk);
        } else {
            run.splice(at_in_run..at_in_run, chunk);
        }
        let caret = Caret { uid, sel: 0..0 };
        self.splice(lo, hi - lo, run, caret.clone(), caret.clone(), Class::Discrete, now_ms);
        Some(Edited { caret })
    }

    /// A table block's cell text changed: `table` is the new content, written
    /// in the encoding the block had. Coalesces like typing when `coalesce`.
    pub fn set_table(
        &mut self,
        ix: usize,
        table: &crate::table::Table,
        before: Range<usize>,
        after: Range<usize>,
        coalesce: bool,
        now_ms: u64,
    ) -> bool {
        if self.locked {
            return false;
        }
        let text = table.encode();
        if !self.edit_text(ix, &text, before, after, coalesce, now_ms) {
            return false;
        }
        self.blocks[ix].refresh();
        true
    }

    /// Replace block `ix` by `kind` with `text` (slash menu: divider, table, ...).
    pub fn convert_to(&mut self, ix: usize, kind: Kind, text: String, now_ms: u64) -> Option<Edited> {
        if self.locked {
            return None;
        }
        let uid = self.blocks.get(ix)?.uid;
        let caret = Caret { uid, sel: 0..0 };
        self.convert(ix, kind, false, Some(text), caret.clone(), caret, now_ms)
    }

    /// Set (or, with `None`, remove) one extra field of block `ix` (`imageWidth`, ...).
    pub fn set_extra(&mut self, ix: usize, key: &str, value: Option<serde_json::Value>, now_ms: u64) -> bool {
        if self.locked {
            return false;
        }
        let Some(b) = self.blocks.get(ix) else { return false };
        if b.extra.get(key) == value.as_ref() {
            return false;
        }
        let mut nb = b.clone();
        match value {
            Some(v) => {
                nb.extra.insert(key.to_string(), v);
            }
            None => {
                nb.extra.remove(key);
            }
        }
        nb.refresh();
        let caret = Caret { uid: nb.uid, sel: 0..0 };
        self.splice(ix, 1, vec![nb], caret.clone(), caret, Class::Discrete, now_ms);
        true
    }

    /// Set the language of code block `ix` (a picker id). One undo step.
    pub fn set_code_language(&mut self, ix: usize, id: &str, now_ms: u64) -> bool {
        if self.locked {
            return false;
        }
        let Some(b) = self.blocks.get(ix) else { return false };
        if !matches!(b.kind, Kind::Code { .. }) || b.extra.get("codeLanguage").and_then(|v| v.as_str()) == Some(id) {
            return false;
        }
        let mut nb = b.clone();
        nb.extra.insert("codeLanguage".into(), serde_json::Value::from(id));
        nb.kind = Kind::Code { language: Some(std::sync::Arc::from(id)) };
        nb.refresh();
        let caret = Caret { uid: nb.uid, sel: nb.source.len()..nb.source.len() };
        self.splice(ix, 1, vec![nb], caret.clone(), caret, Class::Discrete, now_ms);
        true
    }

    /// A copy of block `src` (new id) in place of block `at` (`replace`) or right after it.
    pub fn duplicate_to(&mut self, src: usize, at: usize, replace: bool, now_ms: u64) -> Option<Edited> {
        if self.locked {
            return None;
        }
        if crate::columns::holds(self.blocks.get(src)?) {
            return self.duplicate_blocks(&[src], 0..0, now_ms).map(|r| r.0);
        }
        let mut b = self.blocks.get(src)?.clone();
        let fresh = self.new_block(Kind::Paragraph, 0, String::new());
        b.uid = fresh.uid;
        b.id = fresh.id;
        let caret = Caret { uid: b.uid, sel: b.source.len()..b.source.len() };
        let before = Caret { uid: self.blocks.get(at)?.uid, sel: 0..0 };
        if replace {
            self.splice(at, 1, vec![b], before, caret.clone(), Class::Discrete, now_ms);
        } else {
            self.splice(at + 1, 0, vec![b], before, caret.clone(), Class::Discrete, now_ms);
        }
        Some(Edited { caret })
    }

    /// Ctrl+D: copy the blocks rooted at `roots` (indices, any order; each with the deeper
    /// blocks that follow it) and insert the copies, in document order, right after the
    /// last of them. Copies get new ids (the old app's `cloneBlocksWithNewIds`) and do not
    /// keep `syncGroupId`. One undo step. The caret goes to the copy of the first root,
    /// with selection `sel`. Returns the range of the new blocks.
    pub fn duplicate_blocks(&mut self, roots: &[usize], sel: Range<usize>, now_ms: u64) -> Option<(Edited, Range<usize>)> {
        if self.locked {
            return None;
        }
        let mut roots: Vec<usize> = roots.iter().copied().filter(|&r| r < self.blocks.len()).collect();
        roots.sort_unstable();
        roots.dedup();
        // The subtree ranges, merged where one root sits inside the subtree of an earlier one.
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for r in roots {
            if ranges.last().is_some_and(|l| r < l.end) {
                continue;
            }
            ranges.push(r..self.subtree_end(r));
        }
        let first = ranges.first()?.start;
        let at = ranges.last()?.end;
        let originals: Vec<DocBlock> = ranges.iter().flat_map(|r| self.blocks[r.clone()].iter().cloned()).collect();
        let mut copies = Vec::with_capacity(originals.len());
        let mut names = std::collections::HashMap::new();
        for mut b in originals {
            let fresh = self.new_block(Kind::Paragraph, 0, String::new());
            b.uid = fresh.uid;
            names.insert(std::mem::replace(&mut b.id, fresh.id.clone()), fresh.id);
            b.extra.remove("syncGroupId");
            copies.push(b);
        }
        crate::columns::rename(&mut copies, &names);
        let first_copy_uid = copies.first()?.uid;
        let len = self.blocks[first].source.len();
        let sel = crate::text::clamp_char(&self.blocks[first].source, sel.start.min(len))
            ..crate::text::clamp_char(&self.blocks[first].source, sel.end.min(len));
        let caret = Caret { uid: first_copy_uid, sel };
        let before = Caret { uid: self.blocks[first].uid, sel: 0..0 };
        let n = copies.len();
        self.splice(at, 0, copies, before, caret.clone(), Class::Discrete, now_ms);
        Some((Edited { caret }, at..at + n))
    }

    /// Delete the block at `ix` together with the deeper blocks that follow it. One undo
    /// step. A page never ends up empty: the last block is replaced by an empty paragraph.
    /// The caret goes to the end of the block above, or to the start of the one below.
    pub fn delete_subtree(&mut self, ix: usize, now_ms: u64) -> Option<Edited> {
        if self.locked {
            return None;
        }
        if ix >= self.blocks.len() {
            return None;
        }
        let end = self.subtree_end(ix);
        let before = Caret { uid: self.blocks[ix].uid, sel: 0..0 };
        if ix == 0 && end == self.blocks.len() {
            let empty = self.new_block(Kind::Paragraph, 0, String::new());
            let caret = Caret { uid: empty.uid, sel: 0..0 };
            self.splice(0, end, vec![empty], before, caret.clone(), Class::Discrete, now_ms);
            return Some(Edited { caret });
        }
        let caret = match ix.checked_sub(1) {
            Some(p) => {
                let len = if matches!(self.blocks[p].kind, Kind::Table) { 0 } else { self.blocks[p].source.len() };
                Caret { uid: self.blocks[p].uid, sel: len..len }
            }
            None => Caret { uid: self.blocks[end].uid, sel: 0..0 },
        };
        self.splice(ix, end - ix, Vec::new(), before, caret.clone(), Class::Discrete, now_ms);
        Some(Edited { caret })
    }

    /// Insert `block` right after index `ix` (`None`: at the start).
    pub fn insert_after(&mut self, ix: Option<usize>, block: DocBlock, now_ms: u64) -> Option<Edited> {
        if self.locked {
            return None;
        }
        let at = ix.map_or(0, |i| if crate::columns::holds(&self.blocks[i.min(self.blocks.len() - 1)]) { self.subtree_end(i) } else { i + 1 }).min(self.blocks.len());
        let caret = Caret { uid: block.uid, sel: 0..0 };
        let before = Caret { uid: self.blocks.get(at.saturating_sub(1)).map_or(block.uid, |b| b.uid), sel: 0..0 };
        self.splice(at, 0, vec![block], before, caret.clone(), Class::Discrete, now_ms);
        Some(Edited { caret })
    }

    /// Tab / Shift+Tab: move the block one level, together with the deeper blocks that
    /// follow it, so the outline under it keeps its shape. One undo step.
    pub fn indent(&mut self, ix: usize, delta: i32, sel: Range<usize>, now_ms: u64) -> Option<Edited> {
        if self.locked {
            return None;
        }
        let b = self.blocks.get(ix)?;
        let mut depth = ops::indent(&b.kind, b.depth, delta)?;
        if delta > 0 {
            // A block can sit at most one level under the block above it.
            let max = ix.checked_sub(1).map_or(0, |p| self.blocks[p].depth + 1);
            depth = depth.min(max);
            if depth <= b.depth {
                return None;
            }
        }
        if !crate::columns::stays(&self.blocks, ix, depth) {
            return None;
        }
        let shift = depth as i64 - b.depth as i64;
        let end = self.subtree_end(ix);
        // Refuse rather than flatten the outline when a child is already at the limit.
        if self.blocks[ix..end].iter().any(|c| c.depth as i64 + shift > ops::MAX_DEPTH as i64) {
            return None;
        }
        let moved: Vec<DocBlock> = self.blocks[ix..end]
            .iter()
            .map(|c| {
                let mut c = c.clone();
                c.depth = (c.depth as i64 + shift) as u32;
                c
            })
            .collect();
        let caret = Caret { uid: b.uid, sel };
        self.splice(ix, end - ix, moved, caret.clone(), caret.clone(), Class::Discrete, now_ms);
        Some(Edited { caret })
    }

    // -- several blocks at once (block selection) ----------------------------------------
    //
    // Each takes the selected *roots* (indices, see `selection`) and treats every root together
    // with its children; each is one undo step.

    /// The subtrees of `roots` as sorted disjoint ranges.
    pub fn root_ranges(&self, roots: &[usize]) -> Vec<Range<usize>> {
        crate::selection::root_ranges(&self.blocks[..], roots)
    }

    /// Delete the blocks rooted at `roots` with their children. A page never ends up empty:
    /// when everything goes, one empty paragraph is left. The caret goes to the end of the block
    /// above the first root, or to the start of the block below.
    pub fn delete_roots(&mut self, roots: &[usize], now_ms: u64) -> Option<Edited> {
        if self.locked {
            return None;
        }
        let ranges = self.root_ranges(roots);
        let first = ranges.first()?.start;
        let last_end = ranges.last()?.end;
        let before = Caret { uid: self.blocks[first].uid, sel: 0..0 };
        let kept: Vec<DocBlock> = (first..last_end)
            .filter(|&i| !crate::selection::in_ranges(&ranges, i))
            .map(|i| self.blocks[i].clone())
            .collect();
        if first == 0 && last_end == self.blocks.len() {
            let empty = self.new_block(Kind::Paragraph, 0, String::new());
            let caret = Caret { uid: empty.uid, sel: 0..0 };
            self.splice(0, last_end, vec![empty], before, caret.clone(), Class::Discrete, now_ms);
            return Some(Edited { caret });
        }
        let caret = match first.checked_sub(1) {
            Some(p) => {
                let len = if matches!(self.blocks[p].kind, Kind::Table) { 0 } else { self.blocks[p].source.len() };
                Caret { uid: self.blocks[p].uid, sel: len..len }
            }
            None => {
                let next = kept.first().or_else(|| self.blocks.get(last_end))?;
                Caret { uid: next.uid, sel: 0..0 }
            }
        };
        self.splice(first, last_end - first, kept, before, caret.clone(), Class::Discrete, now_ms);
        Some(Edited { caret })
    }

    /// Tab / Shift+Tab on several roots: every root moves one level with its children, in order,
    /// each under the same rules as [`Doc::indent`] (at most one level under the block above,
    /// never beyond the depth limit); roots that cannot move stay. `None` when none could.
    pub fn indent_roots(&mut self, roots: &[usize], delta: i32, now_ms: u64) -> Option<Edited> {
        if self.locked {
            return None;
        }
        let mut roots: Vec<usize> = roots.iter().copied().filter(|&r| r < self.blocks.len()).collect();
        roots.sort_unstable();
        roots.dedup();
        let mut top: Vec<usize> = Vec::new();
        let mut covered = 0;
        for r in roots {
            if r >= covered {
                covered = self.subtree_end(r);
                top.push(r);
            }
        }
        let (lo, hi) = (*top.first()?, covered);
        let mut run: Vec<DocBlock> = self.blocks[lo..hi].to_vec();
        let mut changed = false;
        for &r in &top {
            let b = &run[r - lo];
            let Some(mut depth) = ops::indent(&b.kind, b.depth, delta) else { continue };
            if delta > 0 {
                let above = r.checked_sub(1).map(|j| if j >= lo { run[j - lo].depth } else { self.blocks[j].depth });
                depth = depth.min(above.map_or(0, |d| d + 1));
                if depth <= b.depth {
                    continue;
                }
            }
            if !crate::columns::stays(&self.blocks, r, depth) {
                continue;
            }
            let old = b.depth;
            let shift = depth as i64 - old as i64;
            let mut end = r - lo + 1;
            while end < run.len() && run[end].depth > old {
                end += 1;
            }
            if run[r - lo..end].iter().any(|c| c.depth as i64 + shift > ops::MAX_DEPTH as i64) {
                continue;
            }
            for c in &mut run[r - lo..end] {
                c.depth = (c.depth as i64 + shift) as u32;
            }
            changed = true;
        }
        if !changed {
            return None;
        }
        let caret = Caret { uid: self.blocks[lo].uid, sel: 0..0 };
        self.splice(lo, hi - lo, run, caret.clone(), caret.clone(), Class::Discrete, now_ms);
        Some(Edited { caret })
    }

    /// Turn every text block among the blocks of `roots` (children included) into `kind`; other
    /// blocks stay as they are. `None` when nothing changed.
    pub fn convert_roots(&mut self, roots: &[usize], kind: &Kind, now_ms: u64) -> Option<Edited> {
        if self.locked {
            return None;
        }
        let ranges = self.root_ranges(roots);
        let (lo, hi) = (ranges.first()?.start, ranges.last()?.end);
        let mut run: Vec<DocBlock> = self.blocks[lo..hi].to_vec();
        let mut changed = false;
        for (k, b) in run.iter_mut().enumerate() {
            if !crate::selection::in_ranges(&ranges, lo + k) || !b.kind.is_text() || b.kind.same_family(kind) {
                continue;
            }
            b.set_kind(kind.clone());
            b.checked = false;
            changed = true;
        }
        if !changed {
            return None;
        }
        let caret = Caret { uid: self.blocks[lo].uid, sel: 0..0 };
        self.splice(lo, hi - lo, run, caret.clone(), caret.clone(), Class::Discrete, now_ms);
        Some(Edited { caret })
    }

    /// Drag a selection: move the blocks of `roots` (with children, in their order) so that they
    /// sit together before block `to` (`blocks.len()` = the end); the first root gets `depth`, the
    /// rest keep their offset to it. `None` if `to` lies inside a moved subtree or nothing would
    /// change. One undo step; the store only sees `Move`s where it can (see `edit`).
    pub fn move_roots(&mut self, roots: &[usize], to: usize, depth: u32, now_ms: u64) -> Option<Edited> {
        if self.locked {
            return None;
        }
        let ranges = self.root_ranges(roots);
        let (first, last_end) = (ranges.first()?.start, ranges.last()?.end);
        if to > self.blocks.len() || ranges.iter().any(|r| r.start < to && to < r.end) {
            return None;
        }
        let delta = depth as i64 - self.blocks[first].depth as i64;
        let (lo, hi) = (first.min(to), last_end.max(to));
        let chunk: Vec<DocBlock> = ranges
            .iter()
            .flat_map(|r| self.blocks[r.clone()].iter())
            .map(|b| {
                let mut nb = b.clone();
                nb.depth = (b.depth as i64 + delta).clamp(0, ops::MAX_DEPTH as i64) as u32;
                nb
            })
            .collect();
        let mut run: Vec<DocBlock> = Vec::with_capacity(hi - lo);
        for i in lo..hi {
            if i == to {
                run.extend(chunk.iter().cloned());
            }
            if !crate::selection::in_ranges(&ranges, i) {
                run.push(self.blocks[i].clone());
            }
        }
        if to >= hi {
            run.extend(chunk.iter().cloned());
        }
        let same = run.len() == hi - lo
            && run.iter().zip(&self.blocks[lo..hi]).all(|(a, b)| a.uid == b.uid && a.depth == b.depth);
        if same {
            return None;
        }
        let caret = Caret { uid: self.blocks[first].uid, sel: 0..0 };
        self.splice(lo, hi - lo, run, caret.clone(), caret.clone(), Class::Discrete, now_ms);
        Some(Edited { caret })
    }

    /// Alt+Shift+Up / Down: move the selected run (`roots` must form one run) past the previous /
    /// next sibling with its subtree. `None` at the edge of the parent (the structure is not
    /// changed by this shortcut), or when the roots are not one run.
    pub fn move_run(&mut self, roots: &[usize], up: bool, sel: Range<usize>, now_ms: u64) -> Option<Edited> {
        if self.locked {
            return None;
        }
        let ranges = self.root_ranges(roots);
        if ranges.len() != 1 {
            return None;
        }
        let run = ranges[0].clone();
        let mut sorted: Vec<usize> = roots.to_vec();
        sorted.sort_unstable();
        let uid = self.blocks[run.start].uid;
        // In a column, the place is where its entry is; what is written after it moves among its own.
        let places = crate::columns::slots(&self.blocks);
        if let Some(s) = places[run.start] {
            if s.lead == run.start {
                let mut nb = self.blocks[s.list].clone();
                nb.source = folio_core::columns::shift(&nb.source, &self.blocks[s.lead].id, up)?;
                nb.refresh();
                let caret = Caret { uid, sel };
                self.splice(s.list, 1, vec![nb], caret.clone(), caret.clone(), Class::Discrete, now_ms);
                return Some(Edited { caret });
            }
            let peer = if up { crate::selection::previous_peer(&self.blocks[..], run.start)? } else { run.end };
            if places.get(peer).copied().flatten() != Some(s) || peer == s.lead {
                return None;
            }
        }
        let (at, new): (usize, Vec<DocBlock>) = if up {
            let ps = crate::selection::previous_peer(&self.blocks[..], run.start)?;
            if self.blocks[ps].depth != self.blocks[run.start].depth {
                return None;
            }
            let mut v = self.blocks[run.clone()].to_vec();
            v.extend(self.blocks[ps..run.start].iter().cloned());
            (ps, v)
        } else {
            let last_root = *sorted.last()?;
            let next = run.end;
            if next >= self.blocks.len() || self.blocks[next].depth != self.blocks[last_root].depth {
                return None;
            }
            let ne = self.subtree_end(next);
            let mut v = self.blocks[next..ne].to_vec();
            v.extend(self.blocks[run.clone()].iter().cloned());
            (run.start, v)
        };
        let len = if up { run.end - at } else { new.len() };
        let before = Caret { uid, sel: sel.clone() };
        let after = Caret { uid, sel };
        self.splice(at, len, new, before, after.clone(), Class::Discrete, now_ms);
        Some(Edited { caret: after })
    }

    /// Insert copies of `items` (new ids; the first gets `depth`, the others keep their offset)
    /// at index `at`, replacing `replace` blocks there (an empty block the paste lands in). One
    /// undo step. A `syncGroupId` they bring is kept: only a synced block is pasted with it. Returns the range of the new blocks.
    pub fn insert_copies(
        &mut self,
        at: usize,
        replace: usize,
        items: &[Block],
        depth: u32,
        now_ms: u64,
    ) -> Option<(Edited, Range<usize>)> {
        if self.locked {
            return None;
        }
        let base = items.first()?.depth;
        let at = at.min(self.blocks.len());
        let mut new = prepare_blocks(folio_core::columns::scatter(items.to_vec()));
        let mut names = std::collections::HashMap::new();
        for b in &mut new {
            let fresh = self.new_block(Kind::Paragraph, 0, String::new());
            b.uid = fresh.uid;
            names.insert(std::mem::replace(&mut b.id, fresh.id.clone()), fresh.id);
            b.depth = (b.depth as i64 + depth as i64 - base as i64).clamp(0, ops::MAX_DEPTH as i64) as u32;
        }
        crate::columns::rename(&mut new, &names);
        let n = new.len();
        let caret = Caret { uid: new[0].uid, sel: 0..0 };
        let before = Caret { uid: self.blocks.get(at.saturating_sub(1)).map_or(caret.uid, |b| b.uid), sel: 0..0 };
        self.splice(at, replace, new, before, caret.clone(), Class::Discrete, now_ms);
        Some((Edited { caret }, at..at + n))
    }

    pub fn toggle_todo(&mut self, ix: usize, now_ms: u64) -> Option<Edited> {
        if self.locked {
            return None;
        }
        let b = self.blocks.get(ix)?;
        if !matches!(b.kind, Kind::Todo) {
            return None;
        }
        let mut nb = b.clone();
        nb.checked = !nb.checked;
        let caret = Caret { uid: b.uid, sel: nb.source.len()..nb.source.len() };
        self.splice(ix, 1, vec![nb], caret.clone(), caret.clone(), Class::Discrete, now_ms);
        Some(Edited { caret })
    }

    /// A typed space completed a Markdown shortcut: the text up to `cursor`
    /// (prefix and space) is dropped and the kind changes.
    pub fn apply_shortcut(
        &mut self,
        ix: usize,
        shortcut: Shortcut,
        cursor: usize,
        now_ms: u64,
    ) -> Option<Edited> {
        if self.locked {
            return None;
        }
        let b = self.blocks.get(ix)?;
        let cursor = crate::text::clamp_char(&b.source, cursor);
        let rest = b.source[cursor..].to_string();
        let uid = b.uid;
        self.convert(
            ix,
            shortcut.kind(),
            shortcut.checked(),
            Some(rest),
            Caret { uid, sel: cursor..cursor },
            Caret { uid, sel: 0..0 },
            now_ms,
        )
    }

    /// The same shortcut typed on a later line of a paragraph, which starts at `line`: what is before stays, and the
    /// line becomes a block of its own under it. One undo step.
    pub fn apply_line_shortcut(&mut self, ix: usize, line: usize, shortcut: Shortcut, cursor: usize, now_ms: u64) -> Option<Edited> {
        if self.locked {
            return None;
        }
        let b = self.blocks.get(ix)?.clone();
        if !matches!(b.kind, Kind::Paragraph) || line == 0 || line > cursor || !b.source.is_char_boundary(line) || !b.source.is_char_boundary(cursor) {
            return None;
        }
        let mut nb = self.new_block(shortcut.kind(), b.depth, b.source[cursor..].to_string());
        nb.checked = shortcut.checked();
        let caret = Caret { uid: nb.uid, sel: 0..0 };
        let mut head = b.clone();
        head.source = b.source[..line - 1].to_string();
        head.refresh();
        self.history.seal();
        self.splice(ix, 1, vec![head, nb], Caret { uid: b.uid, sel: cursor..cursor }, caret.clone(), Class::Discrete, now_ms);
        Some(Edited { caret })
    }

    /// A paragraph that only says ```` ```lang ```` becomes an empty block of code in that language.
    pub fn fence_to_code(&mut self, ix: usize, lang: &str, now_ms: u64) -> Option<Edited> {
        if self.locked {
            return None;
        }
        let b = self.blocks.get(ix)?;
        let (uid, end) = (b.uid, b.source.len());
        let mut nb = b.clone();
        nb.set_kind(Kind::Code { language: Some(lang.into()) });
        nb.source = String::new();
        nb.extra.insert("codeLanguage".into(), serde_json::Value::from(lang));
        nb.refresh();
        let caret = Caret { uid, sel: 0..0 };
        self.history.seal();
        self.splice(ix, 1, vec![nb], Caret { uid, sel: end..end }, caret.clone(), Class::Discrete, now_ms);
        Some(Edited { caret })
    }

    /// Give a callout its icon (`None`: the usual one).
    pub fn set_callout_icon(&mut self, ix: usize, icon: Option<&str>, now_ms: u64) -> bool {
        if !matches!(self.blocks.get(ix).map(|b| &b.kind), Some(Kind::Callout { .. })) || self.locked {
            return false;
        }
        let mut nb = self.blocks[ix].clone();
        nb.set_kind(Kind::Callout { icon: icon.map(Into::into) });
        match icon {
            Some(i) => nb.extra.insert("icon".into(), serde_json::Value::from(i)),
            None => nb.extra.remove("icon"),
        };
        nb.refresh();
        let caret = Caret { uid: nb.uid, sel: 0..0 };
        self.splice(ix, 1, vec![nb], caret.clone(), caret, Class::Discrete, now_ms);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::prepare_blocks;
    use serde_json::Map;
    use std::collections::HashSet;

    fn doc(items: &[(&str, &str)]) -> Doc {
        let blocks = items
            .iter()
            .enumerate()
            .map(|(i, (k, t))| Block {
                id: format!("page_b{i}"),
                kind: (*k).into(),
                text: (*t).into(),
                depth: 0,
                checked: None,
                extra: Map::new(),
            })
            .collect();
        Doc::new(prepare_blocks(blocks), None)
    }

    fn texts(d: &Doc) -> Vec<String> {
        d.blocks.iter().map(|b| b.source.clone()).collect()
    }

    #[test]
    fn a_locked_doc_refuses_every_edit_and_undo() {
        let mut d = doc(&[("paragraph", "uno"), ("paragraph", "dos")]);
        assert!(d.enter(0, 1..1, 1).is_some());
        d.locked = true;
        let before = texts(&d);
        assert!(d.enter(0, 0..0, 2).is_none());
        assert!(d.delete_subtree(0, 2).is_none());
        assert!(d.delete_roots(&[0], 2).is_none());
        assert!(d.toggle_todo(0, 2).is_none());
        assert!(d.move_subtree(0, 2, 0, 2).is_none());
        assert!(!d.set_extra(0, "k", Some(serde_json::json!(1)), 2));
        assert!(d.undo().is_none() && d.redo().is_none());
        assert_eq!(texts(&d), before);
        d.locked = false;
        assert!(d.undo().is_some(), "the history survives the lock");
    }

    fn kinds(d: &Doc) -> Vec<String> {
        d.blocks.iter().map(|b| b.kind.type_name()).collect()
    }

    #[test]
    fn split_creates_unique_id_in_page_style_and_undoes() {
        let mut d = doc(&[("paragraph", "hello world"), ("paragraph", "tail")]);
        let e = d.enter(0, 5..5, 0).unwrap();
        assert_eq!(texts(&d), ["hello", " world", "tail"]);
        assert_eq!(e.caret.uid, d.blocks[1].uid);
        assert!(d.blocks[1].id.starts_with("page_"));
        assert_ne!(d.blocks[1].id, d.blocks[0].id);
        let uids: HashSet<_> = d.blocks.iter().map(|b| b.uid).collect();
        assert_eq!(uids.len(), 3);
        let ops = d.take_ops();
        assert_eq!(ops.len(), 2); // text of the first, insert of the second
        assert!(matches!(ops[1], BlockOp::Insert { .. }));
        let a = d.undo().unwrap();
        assert_eq!(texts(&d), ["hello world", "tail"]);
        assert_eq!(a.caret.sel, 5..5);
        let ops = d.take_ops();
        assert!(matches!(ops.as_slice(), [BlockOp::Delete { .. }, BlockOp::Text { .. }]));
        d.redo().unwrap();
        assert_eq!(texts(&d), ["hello", " world", "tail"]);
    }

    #[test]
    fn enter_in_list_continues_and_numbers() {
        let mut d = doc(&[("numbered", "a"), ("numbered", "b")]);
        d.enter(0, 1..1, 0).unwrap();
        assert_eq!(kinds(&d), ["numbered", "numbered", "numbered"]);
        let nums: Vec<_> = d.blocks.iter().map(|b| b.kind.clone()).collect();
        assert_eq!(nums, [Kind::Numbered(1), Kind::Numbered(2), Kind::Numbered(3)]);
    }

    #[test]
    fn enter_on_empty_bullet_makes_paragraph() {
        let mut d = doc(&[("bullet", "")]);
        d.enter(0, 0..0, 0).unwrap();
        assert_eq!(kinds(&d), ["paragraph"]);
        d.undo().unwrap();
        assert_eq!(kinds(&d), ["bullet"]);
    }

    #[test]
    fn heading_enter_gives_paragraph() {
        let mut d = doc(&[("h2", "Title")]);
        d.enter(0, 5..5, 0).unwrap();
        assert_eq!(kinds(&d), ["h2", "paragraph"]);
    }

    #[test]
    fn backspace_converts_then_merges() {
        let mut d = doc(&[("paragraph", "ab"), ("bullet", "cd")]);
        let e = d.backspace_at_start(1, Some(0), 0).unwrap();
        assert_eq!(kinds(&d), ["paragraph", "paragraph"]);
        assert_eq!(e.caret.sel, 0..0);
        let e = d.backspace_at_start(1, Some(0), 1).unwrap();
        assert_eq!(texts(&d), ["abcd"]);
        assert_eq!(e.caret.sel, 2..2);
        assert_eq!(e.caret.uid, d.blocks[0].uid);
        d.undo().unwrap();
        assert_eq!(texts(&d), ["ab", "cd"]);
        d.undo().unwrap();
        assert_eq!(kinds(&d), ["paragraph", "bullet"]);
    }

    #[test]
    fn a_callout_takes_what_is_written_after_it() {
        let mut d = doc(&[("callout", "ojo"), ("paragraph", "fuera")]);
        d.enter(0, 3..3, 0).unwrap();
        assert_eq!((texts(&d), d.blocks[1].depth), (vec!["ojo".to_string(), String::new(), "fuera".into()], 1));
        // One empty line is the way out; one that is not empty is one more.
        d.edit_text(1, "dentro", 0..0, 6..6, false, 1);
        d.enter(1, 6..6, 2).unwrap();
        assert_eq!((d.blocks[2].depth, d.blocks.len()), (1, 4));
        d.enter(2, 0..0, 3).unwrap();
        assert_eq!((d.blocks[2].depth, d.blocks.len()), (0, 4));
        d.undo().unwrap();
        assert_eq!(d.blocks[2].depth, 1);
    }

    #[test]
    fn backspace_edge_cases() {
        let mut d = doc(&[("paragraph", "only")]);
        assert!(d.backspace_at_start(0, None, 0).is_none());
        let mut d = doc(&[("divider", ""), ("paragraph", "x")]);
        assert!(d.backspace_at_start(1, Some(0), 0).is_none());
        let mut d = doc(&[("divider", ""), ("paragraph", "")]);
        let e = d.backspace_at_start(1, Some(0), 0).unwrap();
        assert_eq!(d.blocks.len(), 1);
        assert_eq!(e.caret.uid, d.blocks[0].uid);
        // Hidden blocks in between: not adjacent, nothing happens.
        let mut d = doc(&[("toggle", "t"), ("paragraph", "hidden"), ("paragraph", "x")]);
        assert!(d.backspace_at_start(2, Some(0), 0).is_none());
        assert!(d.backspace_at_start(9, None, 0).is_none());
    }

    #[test]
    fn delete_at_end_merges_next() {
        let mut d = doc(&[("bullet", "ab"), ("paragraph", "cd"), ("divider", "")]);
        let e = d.delete_at_end(0, Some(1), 0).unwrap();
        assert_eq!(texts(&d), ["abcd", ""]);
        assert_eq!(kinds(&d), ["bullet", "divider"]);
        assert_eq!(e.caret.sel, 2..2);
        assert!(d.delete_at_end(0, Some(1), 1).is_none()); // next is a divider
        assert!(d.delete_at_end(1, None, 1).is_none());
    }

    #[test]
    fn indent_clamps_and_undoes() {
        let mut d = doc(&[("paragraph", "top"), ("bullet", "a"), ("paragraph", "p")]);
        // The first block has nothing above it to hang from.
        assert!(d.indent(0, 1, 0..0, 0).is_none());
        assert!(d.indent(1, -1, 0..0, 0).is_none());
        d.indent(1, 1, 1..1, 0).unwrap();
        assert_eq!(d.blocks[1].depth, 1);
        // At most one level under the block above.
        assert!(d.indent(1, 1, 0..0, 1).is_none());
        // Any kind of block can be indented, not only lists.
        d.indent(2, 1, 0..0, 2).unwrap();
        d.indent(2, 1, 0..0, 3).unwrap();
        assert_eq!(d.blocks[2].depth, 2);
        assert!(d.indent(2, 1, 0..0, 4).is_none());
        d.undo().unwrap();
        assert_eq!(d.blocks[2].depth, 1);
        d.indent(2, -1, 0..0, 5).unwrap();
        assert_eq!(d.blocks[2].depth, 0);
    }

    #[test]
    fn indent_carries_the_children() {
        let mut d = doc(&[("paragraph", "top"), ("bullet", "a"), ("bullet", "b"), ("bullet", "c"), ("paragraph", "end")]);
        d.indent(2, 1, 0..0, 0).unwrap();
        d.indent(3, 1, 0..0, 1).unwrap();
        d.indent(3, 1, 0..0, 2).unwrap();
        let depths = |d: &Doc| d.blocks.iter().map(|b| b.depth).collect::<Vec<_>>();
        assert_eq!(depths(&d), [0, 0, 1, 2, 0]);
        d.indent(1, 1, 0..0, 3).unwrap();
        assert_eq!(depths(&d), [0, 1, 2, 3, 0]);
        d.undo().unwrap();
        assert_eq!(depths(&d), [0, 0, 1, 2, 0]);
        d.indent(2, -1, 0..0, 4).unwrap();
        assert_eq!(depths(&d), [0, 0, 0, 1, 0]);
    }

    #[test]
    fn delete_subtree_removes_children_and_undoes() {
        let mut d = doc(&[("paragraph", "a"), ("bullet", "b"), ("bullet", "c"), ("paragraph", "d")]);
        d.indent(2, 1, 0..0, 0).unwrap();
        let e = d.delete_subtree(1, 1).unwrap();
        assert_eq!(d.blocks.iter().map(|b| b.source.as_str()).collect::<Vec<_>>(), ["a", "d"]);
        assert_eq!(e.caret.uid, d.blocks[0].uid);
        assert_eq!(e.caret.sel, 1..1);
        d.undo().unwrap();
        assert_eq!(d.blocks.len(), 4);
        // Deleting the first block puts the caret on the next one.
        let e = d.delete_subtree(0, 2).unwrap();
        assert_eq!(e.caret.uid, d.blocks[0].uid);
        // Deleting everything leaves one empty paragraph.
        while d.blocks.len() > 1 {
            d.delete_subtree(0, 3).unwrap();
        }
        d.delete_subtree(0, 4).unwrap();
        assert_eq!(d.blocks.len(), 1);
        assert!(d.blocks[0].source.is_empty());
        assert!(d.delete_subtree(5, 5).is_none());
    }

    #[test]
    fn editing_by_hand_drops_the_quill_mark() {
        let mut d = doc(&[("paragraph", "Escrito por Quill")]);
        for (k, v) in [("aiGenerated", serde_json::json!(true)), ("aiModel", serde_json::json!("m")), ("aiGeneratedAt", serde_json::json!(1))] {
            d.blocks[0].extra.insert(k.into(), v);
        }
        d.blocks[0].extra.insert("color".into(), serde_json::json!("red"));
        d.edit_text(0, "Escrito por Quill.", 17..17, 18..18, true, 0);
        let x = &d.blocks[0].extra;
        assert!(!x.contains_key("aiGenerated") && !x.contains_key("aiModel") && !x.contains_key("aiGeneratedAt"));
        assert_eq!(x.get("color"), Some(&serde_json::json!("red")), "other fields stay");
        d.undo();
        assert_eq!(d.blocks[0].extra.get("aiGenerated"), Some(&serde_json::json!(true)), "undo brings the mark back");
    }

    #[test]
    fn typing_coalesces_in_history_and_emits_text_ops() {
        let mut d = doc(&[("paragraph", "")]);
        d.edit_text(0, "a", 0..0, 1..1, true, 0);
        d.edit_text(0, "ab", 1..1, 2..2, true, 50);
        d.edit_text(0, "abc", 2..2, 3..3, true, 100);
        assert_eq!(d.take_ops().len(), 3); // one text change per keystroke; the writer coalesces
        let a = d.undo().unwrap();
        assert_eq!(texts(&d), [""]);
        assert_eq!(a.caret.sel, 0..0);
        assert!(!d.history.can_undo());
        assert!(!d.edit_text(0, "", 0..0, 0..0, true, 200)); // no change
    }

    #[test]
    fn a_marker_on_a_later_line_splits_the_paragraph() {
        let mut d = doc(&[("paragraph", "uno\n- dos"), ("paragraph", "tres")]);
        let e = d.apply_line_shortcut(0, 4, Shortcut::Bullet, 6, 0).unwrap();
        assert_eq!(d.blocks.iter().map(|b| b.source.as_str()).collect::<Vec<_>>(), ["uno", "dos", "tres"]);
        assert_eq!((&d.blocks[1].kind, e.caret.uid), (&Kind::Bullet, d.blocks[1].uid));
        d.undo().unwrap();
        assert_eq!((d.blocks.len(), d.blocks[0].source.as_str()), (2, "uno\n- dos"));
        assert!(doc(&[("bullet", "uno\n- dos")]).apply_line_shortcut(0, 4, Shortcut::Todo { checked: false }, 6, 0).is_none());
    }

    #[test]
    fn a_fence_becomes_code_and_a_callout_changes_its_icon() {
        let mut d = doc(&[("paragraph", "```rust"), ("callout", "ojo")]);
        d.fence_to_code(0, "rust", 0).unwrap();
        assert_eq!((d.blocks[0].code_language(), d.blocks[0].source.as_str()), ("rust", ""));
        d.undo().unwrap();
        assert_eq!((&d.blocks[0].kind, d.blocks[0].source.as_str()), (&Kind::Paragraph, "```rust"));
        assert!(d.set_callout_icon(1, Some("🔥"), 1));
        assert_eq!(d.blocks_snapshot()[1].extra.get("icon").and_then(|v| v.as_str()), Some("🔥"));
        assert!(d.set_callout_icon(1, None, 2));
        assert_eq!((&d.blocks[1].kind, d.blocks_snapshot()[1].extra.get("icon")), (&Kind::Callout { icon: None }, None));
        assert!(!d.set_callout_icon(0, Some("🔥"), 3));
    }

    #[test]
    fn shortcut_converts_and_undo_restores_prefix() {
        let mut d = doc(&[("paragraph", "## title")]);
        let e = d.apply_shortcut(0, Shortcut::Heading(2), 3, 0).unwrap();
        assert_eq!(kinds(&d), ["h2"]);
        assert_eq!(texts(&d), ["title"]);
        assert_eq!(e.caret.sel, 0..0);
        let a = d.undo().unwrap();
        assert_eq!(texts(&d), ["## title"]);
        assert_eq!(kinds(&d), ["paragraph"]);
        assert_eq!(a.caret.sel, 3..3);
    }

    #[test]
    fn todo_shortcut_and_toggle() {
        let mut d = doc(&[("paragraph", "[x] done")]);
        d.apply_shortcut(0, Shortcut::Todo { checked: true }, 4, 0).unwrap();
        assert!(d.blocks[0].checked);
        d.toggle_todo(0, 1).unwrap();
        assert!(!d.blocks[0].checked);
        let snap = d.blocks_snapshot();
        assert_eq!(snap[0].kind, "todo");
        assert_eq!(snap[0].checked, Some(false));
        assert_eq!(snap[0].text, "done");
    }

    #[test]
    fn snapshot_of_untouched_doc_equals_loaded_blocks() {
        let d = doc(&[("text", "x"), ("heading1", "y"), ("weird", "z")]);
        let snap = d.blocks_snapshot();
        assert_eq!(snap[0].kind, "text");
        assert_eq!(snap[1].kind, "heading1");
        assert_eq!(snap[2].kind, "weird");
        let mut d = d;
        assert!(d.take_ops().is_empty());
    }

    fn doc_depths(items: &[(&str, &str, u32)]) -> Doc {
        let blocks = items
            .iter()
            .enumerate()
            .map(|(i, (k, t, d))| Block {
                id: format!("page_b{i}"),
                kind: (*k).into(),
                text: (*t).into(),
                depth: *d,
                checked: None,
                extra: Map::new(),
            })
            .collect();
        Doc::new(prepare_blocks(blocks), None)
    }

    #[test]
    fn duplicating_a_block_copies_its_subtree_after_it_with_new_ids_and_undoes() {
        let mut d = doc_depths(&[("paragraph", "a", 0), ("bullet", "b", 0), ("bullet", "c", 1), ("bullet", "d", 2), ("paragraph", "e", 0)]);
        d.take_ops();
        let (e, range) = d.duplicate_blocks(&[1], 1..1, 0).unwrap();
        assert_eq!(texts(&d), ["a", "b", "c", "d", "b", "c", "d", "e"]);
        assert_eq!(range, 4..7);
        assert_eq!(d.blocks[4].depth, 0);
        assert_eq!(d.blocks[5].depth, 1);
        assert_eq!(d.blocks[6].depth, 2);
        assert_eq!(e.caret, Caret { uid: d.blocks[4].uid, sel: 1..1 });
        let ids: HashSet<_> = d.blocks.iter().map(|b| b.id.clone()).collect();
        assert_eq!(ids.len(), 8, "every copy has its own id");
        let uids: HashSet<_> = d.blocks.iter().map(|b| b.uid).collect();
        assert_eq!(uids.len(), 8);
        assert_eq!(d.take_ops().iter().filter(|o| matches!(o, BlockOp::Insert { .. })).count(), 3);
        // One undo step takes all three copies away.
        d.undo().unwrap();
        assert_eq!(texts(&d), ["a", "b", "c", "d", "e"]);
        d.redo().unwrap();
        assert_eq!(d.blocks.len(), 8);
    }

    #[test]
    fn duplicating_a_selection_keeps_order_merges_nested_roots_and_lands_after_the_last() {
        let mut d = doc_depths(&[("paragraph", "a", 0), ("paragraph", "b", 0), ("bullet", "c", 0), ("bullet", "d", 1), ("paragraph", "e", 0)]);
        // Out of order, a duplicate and a root (3) that already sits inside root 2's subtree.
        let (_, range) = d.duplicate_blocks(&[2, 0, 3, 0], 0..0, 0).unwrap();
        assert_eq!(texts(&d), ["a", "b", "c", "d", "a", "c", "d", "e"]);
        assert_eq!(range, 4..7);
        assert!(d.duplicate_blocks(&[], 0..0, 1).is_none());
        assert!(d.duplicate_blocks(&[99], 0..0, 1).is_none());
        assert_eq!(d.blocks.len(), 8);
    }

    #[test]
    fn duplicates_do_not_join_the_sync_group_and_keep_other_fields() {
        let mut b = Block { id: "page_b0".into(), kind: "code".into(), text: "x = 1".into(), depth: 0, checked: None, extra: Map::new() };
        b.extra.insert("syncGroupId".into(), serde_json::Value::from("g1"));
        b.extra.insert("codeLanguage".into(), serde_json::Value::from("python"));
        let mut d = Doc::new(prepare_blocks(vec![b]), None);
        d.duplicate_blocks(&[0], 0..0, 0).unwrap();
        let snap = d.blocks_snapshot();
        assert!(snap[0].extra.contains_key("syncGroupId"));
        assert!(!snap[1].extra.contains_key("syncGroupId"));
        assert_eq!(snap[1].extra.get("codeLanguage").and_then(|v| v.as_str()), Some("python"));
        assert_eq!(snap[1].text, "x = 1");
    }

    #[test]
    fn code_language_and_wrap_are_stored_like_the_old_app() {
        let mut d = doc(&[("code", "let x = 1;")]);
        assert_eq!(d.blocks[0].code_language(), "dart");
        assert!(d.set_code_language(0, "rust", 0));
        assert!(!d.set_code_language(0, "rust", 1), "no change, no step");
        assert!(d.set_extra(0, "codeWrap", Some(serde_json::Value::Bool(true)), 2));
        let snap = d.blocks_snapshot();
        assert_eq!(snap[0].kind, "code");
        assert_eq!(snap[0].text, "let x = 1;");
        assert_eq!(snap[0].extra.get("codeLanguage").and_then(|v| v.as_str()), Some("rust"));
        assert_eq!(snap[0].extra.get("codeWrap").and_then(|v| v.as_bool()), Some(true));
        assert!(!d.blocks[0].code_tokens().is_empty(), "highlighted as rust");
        d.set_extra(0, "codeWrap", None, 3);
        assert!(!d.blocks_snapshot()[0].extra.contains_key("codeWrap"), "wrap off = key absent");
        d.undo().unwrap();
        assert!(d.blocks[0].code_wrap());
        // Not a code block: refused.
        let mut p = doc(&[("paragraph", "x")]);
        assert!(!p.set_code_language(0, "rust", 0));
    }

    #[test]
    fn backspace_at_the_start_of_code_only_removes_an_empty_block() {
        let mut d = doc(&[("paragraph", "a"), ("code", "x")]);
        assert!(d.backspace_at_start(1, Some(0), 0).is_none());
        let mut d = doc(&[("paragraph", "a"), ("code", "")]);
        let e = d.backspace_at_start(1, Some(0), 0).unwrap();
        assert_eq!(kinds(&d), ["paragraph", "paragraph"]);
        assert_eq!(e.caret.uid, d.blocks[1].uid);
    }

    #[test]
    fn empty_doc_is_fine() {
        let mut d = Doc::new(Vec::new(), Some("pg"));
        assert!(d.enter(0, 0..0, 0).is_none());
        assert!(d.undo().is_none());
        let b = d.new_block(Kind::Paragraph, 0, String::new());
        assert!(b.id.starts_with("pg_"));
        d.splice(
            0,
            0,
            vec![b.clone()],
            Caret { uid: b.uid, sel: 0..0 },
            Caret { uid: b.uid, sel: 0..0 },
            Class::Discrete,
            0,
        );
        assert_eq!(d.blocks.len(), 1);
        d.undo().unwrap();
        assert!(d.blocks.is_empty());
        assert_eq!(d.take_ops().len(), 2); // insert, then its undo (delete)
    }

    #[test]
    fn unicode_split_and_merge_do_not_panic() {
        let mut d = doc(&[("paragraph", "日本👨‍👩‍👧語é")]);
        let mid = "日本".len();
        d.enter(0, mid..mid, 0).unwrap();
        assert_eq!(d.blocks[0].source, "日本");
        let e = d.backspace_at_start(1, Some(0), 1).unwrap();
        assert_eq!(d.blocks.len(), 1);
        assert_eq!(e.caret.sel, mid..mid);
        assert_eq!(d.blocks[0].source, "日本👨‍👩‍👧語é");
    }

    // -- several blocks at once ----------------------------------------------------------

    fn depths(d: &Doc) -> Vec<u32> {
        d.blocks.iter().map(|b| b.depth).collect()
    }

    /// a b(1) c(2) d e f(1) g
    fn outline() -> Doc {
        doc_depths(&[
            ("paragraph", "a", 0),
            ("bullet", "b", 1),
            ("bullet", "c", 2),
            ("paragraph", "d", 0),
            ("paragraph", "e", 0),
            ("bullet", "f", 1),
            ("paragraph", "g", 0),
        ])
    }

    #[test]
    fn deleting_roots_takes_the_children_and_is_one_undo_step() {
        let mut d = outline();
        d.take_ops();
        // roots a (with b, c) and e (with f); d stays between them
        let e = d.delete_roots(&[0, 4], 0).unwrap();
        assert_eq!(texts(&d), ["d", "g"]);
        assert_eq!(e.caret.uid, d.blocks[0].uid, "no block above: the caret goes to the one below");
        assert_eq!(d.take_ops().iter().filter(|o| matches!(o, BlockOp::Delete { .. })).count(), 5);
        d.undo().unwrap();
        assert_eq!(texts(&d), ["a", "b", "c", "d", "e", "f", "g"]);
        assert!(!d.history.can_undo(), "one step");
        // a child root inside a parent root is not deleted twice
        let e = d.delete_roots(&[3, 1, 0], 1).unwrap();
        assert_eq!(texts(&d), ["e", "f", "g"]);
        assert_eq!(e.caret.uid, d.blocks[0].uid);
        // below the first block: the caret goes to the end of the block above
        let mut d = outline();
        let e = d.delete_roots(&[3], 0).unwrap();
        assert_eq!(e.caret, Caret { uid: d.blocks[2].uid, sel: 1..1 });
    }

    #[test]
    fn deleting_everything_leaves_an_empty_paragraph() {
        let mut d = outline();
        d.delete_roots(&[0, 3, 4, 6], 0).unwrap();
        assert_eq!(d.blocks.len(), 1);
        assert!(d.blocks[0].source.is_empty());
        d.undo().unwrap();
        assert_eq!(d.blocks.len(), 7);
        assert!(d.delete_roots(&[], 1).is_none());
        assert!(d.delete_roots(&[99], 1).is_none());
    }

    #[test]
    fn indenting_roots_keeps_their_structure_and_the_clamp() {
        let mut d = doc_depths(&[("paragraph", "a", 0), ("bullet", "b", 0), ("bullet", "c", 1), ("bullet", "d", 0), ("bullet", "e", 0)]);
        // b (with c) and d and e: b goes under a, d under c's block, e under d
        d.indent_roots(&[1, 3, 4], 1, 0).unwrap();
        assert_eq!(depths(&d), [0, 1, 2, 1, 1]);
        d.undo().unwrap();
        assert_eq!(depths(&d), [0, 0, 1, 0, 0]);
        assert!(!d.history.can_undo());
        // the first block has nothing above it: it stays, the others move
        d.indent_roots(&[0, 1], 1, 1).unwrap();
        assert_eq!(depths(&d), [0, 1, 2, 0, 0]);
        // outdent: all move one level up, children with them
        d.indent_roots(&[1], -1, 2).unwrap();
        assert_eq!(depths(&d), [0, 0, 1, 0, 0]);
        // nothing can move: None
        assert!(d.indent_roots(&[0], -1, 3).is_none());
        assert!(d.indent_roots(&[0], 1, 3).is_none());
        // a subtree already at the depth limit refuses to go deeper
        let mut d = doc_depths(&[("paragraph", "a", 5), ("bullet", "b", 5), ("bullet", "c", 6)]);
        assert!(d.indent_roots(&[1], 1, 0).is_none());
    }

    #[test]
    fn converting_roots_changes_text_blocks_only_including_children() {
        let mut d = doc_depths(&[("paragraph", "a", 0), ("bullet", "b", 1), ("divider", "", 1), ("code", "x", 0), ("paragraph", "z", 0)]);
        d.convert_roots(&[0, 3], &Kind::H2, 0).unwrap();
        assert_eq!(kinds(&d), ["h2", "h2", "divider", "code", "paragraph"]);
        assert!(d.convert_roots(&[0], &Kind::H2, 1).is_none(), "nothing to change");
        d.convert_roots(&[0], &Kind::Todo, 2).unwrap();
        assert_eq!(kinds(&d)[..2], ["todo", "todo"]);
        d.undo().unwrap();
        assert_eq!(kinds(&d)[..2], ["h2", "h2"]);
        // numbering follows
        d.convert_roots(&[4], &Kind::Numbered(1), 3).unwrap();
        assert_eq!(d.blocks[4].kind, Kind::Numbered(1));
    }

    #[test]
    fn moving_roots_together_keeps_order_offsets_and_sends_moves() {
        let mut d = outline();
        d.take_ops();
        // move a(+b,c) and e(+f) to the end, as a group
        d.move_roots(&[0, 4], 7, 0, 0).unwrap();
        assert_eq!(texts(&d), ["d", "g", "a", "b", "c", "e", "f"]);
        assert_eq!(depths(&d), [0, 0, 0, 1, 2, 0, 1]);
        let ops = d.take_ops();
        assert!(ops.iter().all(|o| !matches!(o, BlockOp::Insert { .. } | BlockOp::Delete { .. })), "{ops:?}");
        d.undo().unwrap();
        assert_eq!(texts(&d), ["a", "b", "c", "d", "e", "f", "g"]);
        // into the middle at another depth: the offsets between the roots stay
        d.move_roots(&[4], 3, 1, 1).unwrap();
        assert_eq!(texts(&d), ["a", "b", "c", "e", "f", "d", "g"]);
        assert_eq!(depths(&d), [0, 1, 2, 1, 2, 0, 0]);
        // dropping inside a moved subtree, or where it already is: refused
        let mut d = outline();
        assert!(d.move_roots(&[0], 2, 0, 0).is_none());
        assert!(d.move_roots(&[0], 0, 0, 0).is_none());
        assert!(d.move_roots(&[3], 4, 0, 0).is_none());
        assert!(d.move_roots(&[3], 99, 0, 0).is_none());
    }

    #[test]
    fn alt_shift_moves_a_run_past_the_sibling_subtree() {
        let mut d = outline();
        d.take_ops();
        // d goes above a's whole subtree
        d.move_run(&[3], true, 0..0, 0).unwrap();
        assert_eq!(texts(&d), ["d", "a", "b", "c", "e", "f", "g"]);
        // and the other way: past e with f
        d.move_run(&[0], false, 0..0, 1).unwrap();
        assert_eq!(texts(&d), ["a", "b", "c", "d", "e", "f", "g"]);
        d.move_run(&[3], false, 0..0, 2).unwrap();
        assert_eq!(texts(&d), ["a", "b", "c", "e", "f", "d", "g"]);
        // the top and the bottom of the page, and the edge of a parent
        let mut d = outline();
        assert!(d.move_run(&[0], true, 0..0, 3).is_none());
        assert!(d.move_run(&[6], false, 0..0, 3).is_none());
        assert!(d.move_run(&[1], true, 0..0, 3).is_none(), "b is the first child of a");
        assert!(d.move_run(&[2], false, 0..0, 3).is_none(), "c is the last descendant of a; d is shallower");
        // a run of two roots
        let mut d = outline();
        d.move_run(&[3, 4], true, 0..0, 4).unwrap();
        assert_eq!(texts(&d), ["d", "e", "f", "a", "b", "c", "g"]);
        // roots with a gap are not one run
        assert!(d.move_run(&[0, 3], false, 0..0, 5).is_none());
        d.undo().unwrap();
        assert_eq!(texts(&d), ["a", "b", "c", "d", "e", "f", "g"]);
    }

    #[test]
    fn pasting_copies_gets_new_ids_depth_offsets_and_replaces_an_empty_block() {
        let src = outline();
        let items: Vec<Block> = src.blocks[1..3].iter().map(|b| b.to_core()).collect(); // b(1) c(2)
        let mut d = doc(&[("paragraph", "x"), ("paragraph", ""), ("paragraph", "y")]);
        let (e, range) = d.insert_copies(1, 1, &items, 0, 0).unwrap();
        assert_eq!(texts(&d), ["x", "b", "c", "y"]);
        assert_eq!(depths(&d), [0, 0, 1, 0], "the first one takes the asked depth, the rest keep their offset");
        assert_eq!(range, 1..3);
        assert_eq!(e.caret.uid, d.blocks[1].uid);
        let ids: HashSet<_> = d.blocks.iter().map(|b| b.id.clone()).collect();
        assert_eq!(ids.len(), 4);
        assert_ne!(d.blocks[1].id, src.blocks[1].id);
        d.undo().unwrap();
        assert_eq!(texts(&d), ["x", "", "y"]);
        // after a block, deeper than the limit: clamped
        let (_, r) = d.insert_copies(3, 0, &items, 6, 1).unwrap();
        assert_eq!(r, 3..5);
        assert_eq!(depths(&d)[3..], [6, 6]);
        assert!(d.insert_copies(0, 0, &[], 0, 2).is_none());
    }
}
