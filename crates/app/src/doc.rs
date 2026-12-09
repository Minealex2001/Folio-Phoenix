//! The editable document of one page: the block list plus everything that
//! changes it. No GPUI types; `PageView` drives this and mirrors the changes
//! into the virtualized list.
//!
//! All mutations go through [`Doc::splice`], so history, dirty tracking and
//! numbering have exactly one place to hook into.

use std::collections::HashSet;
use std::ops::Range;

use folio_core::Block;

use crate::history::{Applied, Caret, Class, History};
use crate::ids;
use crate::model::{DocBlock, Kind, renumber};
use crate::ops::{self, BackspacePlan, EnterPlan};
use crate::shortcuts::Shortcut;

/// Which blocks differ from what was loaded (by persistent id).
#[derive(Debug, Default, Clone)]
pub struct Dirty {
    modified: HashSet<String>,
    created: HashSet<String>,
    deleted: HashSet<String>,
}

impl Dirty {
    /// Note that `removed` blocks were replaced by `inserted` ones.
    pub fn record(&mut self, removed: &[DocBlock], inserted: &[DocBlock]) {
        let in_ids: HashSet<&str> = inserted.iter().map(|b| b.id.as_str()).collect();
        let out_ids: HashSet<&str> = removed.iter().map(|b| b.id.as_str()).collect();
        for b in removed {
            if !in_ids.contains(b.id.as_str()) {
                self.modified.remove(&b.id);
                if !self.created.remove(&b.id) {
                    self.deleted.insert(b.id.clone());
                }
            }
        }
        for b in inserted {
            if out_ids.contains(b.id.as_str()) {
                if !self.created.contains(&b.id) {
                    self.modified.insert(b.id.clone());
                }
            } else if self.deleted.remove(&b.id) {
                self.modified.insert(b.id.clone());
            } else {
                self.created.insert(b.id.clone());
            }
        }
    }

    pub fn count(&self) -> usize {
        self.modified.len() + self.created.len() + self.deleted.len()
    }
}

pub struct Doc {
    pub blocks: Vec<DocBlock>,
    pub history: History<DocBlock>,
    pub dirty: Dirty,
    next_uid: u64,
    id_prefix: String,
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
            dirty: Dirty::default(),
            next_uid,
            id_prefix,
        }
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
        let at = at.min(self.blocks.len());
        let end = (at + remove).min(self.blocks.len());
        let removed: Vec<DocBlock> = self.blocks.splice(at..end, new.iter().cloned()).collect();
        self.dirty.record(&removed, &new);
        self.history.record(at, removed, new, before, after, class, now_ms);
        if class == Class::Discrete {
            renumber(&mut self.blocks);
        }
    }

    pub fn undo(&mut self) -> Option<Applied<DocBlock>> {
        let a = self.history.undo(&mut self.blocks)?;
        self.after_apply(&a);
        Some(a)
    }

    pub fn redo(&mut self) -> Option<Applied<DocBlock>> {
        let a = self.history.redo(&mut self.blocks)?;
        self.after_apply(&a);
        Some(a)
    }

    fn after_apply(&mut self, a: &Applied<DocBlock>) {
        let range = a.at..(a.at + a.inserted_len).min(self.blocks.len());
        for b in &mut self.blocks[range.clone()] {
            b.refresh();
        }
        self.dirty.record(&a.removed, &self.blocks[range]);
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
        let b = self.blocks.get(ix)?;
        if !b.kind.is_text() {
            return None;
        }
        let uid = b.uid;
        let before = Caret { uid, sel: sel.clone() };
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
                let depth = b.depth;
                let mut r = self.new_block(new_kind, depth, right);
                r.checked = false;
                let after = Caret { uid: r.uid, sel: 0..0 };
                self.splice(ix, 1, vec![l, r], before, after.clone(), Class::Discrete, now_ms);
                Some(Edited { caret: after })
            }
        }
    }

    /// Backspace at offset 0 of block `ix`. `prev` is the previous *visible*
    /// block, which must be adjacent to merge into it.
    pub fn backspace_at_start(
        &mut self,
        ix: usize,
        prev: Option<usize>,
        now_ms: u64,
    ) -> Option<Edited> {
        let b = self.blocks.get(ix)?;
        let uid = b.uid;
        let before = Caret { uid, sel: 0..0 };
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

    /// Tab / Shift+Tab.
    pub fn indent(&mut self, ix: usize, delta: i32, sel: Range<usize>, now_ms: u64) -> Option<Edited> {
        let b = self.blocks.get(ix)?;
        let depth = ops::indent(&b.kind, b.depth, delta)?;
        let mut nb = b.clone();
        nb.depth = depth;
        let caret = Caret { uid: b.uid, sel };
        self.splice(ix, 1, vec![nb], caret.clone(), caret.clone(), Class::Discrete, now_ms);
        Some(Edited { caret })
    }

    pub fn toggle_todo(&mut self, ix: usize, now_ms: u64) -> Option<Edited> {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::prepare_blocks;
    use serde_json::Map;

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
        assert_eq!(d.dirty.count(), 2); // one modified, one created
        let a = d.undo().unwrap();
        assert_eq!(texts(&d), ["hello world", "tail"]);
        assert_eq!(a.caret.sel, 5..5);
        assert_eq!(d.dirty.count(), 1); // created block is gone; first stays modified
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
        let mut d = doc(&[("bullet", "a"), ("paragraph", "p")]);
        assert!(d.indent(0, -1, 0..0, 0).is_none());
        d.indent(0, 1, 1..1, 0).unwrap();
        assert_eq!(d.blocks[0].depth, 1);
        assert!(d.indent(1, 1, 0..0, 1).is_none());
        for _ in 0..10 {
            d.indent(0, 1, 0..0, 2);
        }
        assert_eq!(d.blocks[0].depth, ops::MAX_DEPTH);
        d.undo().unwrap();
        assert_eq!(d.blocks[0].depth, ops::MAX_DEPTH - 1);
    }

    #[test]
    fn typing_coalesces_and_tracks_dirty() {
        let mut d = doc(&[("paragraph", "")]);
        d.edit_text(0, "a", 0..0, 1..1, true, 0);
        d.edit_text(0, "ab", 1..1, 2..2, true, 50);
        d.edit_text(0, "abc", 2..2, 3..3, true, 100);
        assert_eq!(d.dirty.count(), 1);
        let a = d.undo().unwrap();
        assert_eq!(texts(&d), [""]);
        assert_eq!(a.caret.sel, 0..0);
        assert!(!d.history.can_undo());
        assert!(!d.edit_text(0, "", 0..0, 0..0, true, 200)); // no change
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
        assert_eq!(d.dirty.count(), 0);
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
        assert_eq!(d.dirty.count(), 0);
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
}
