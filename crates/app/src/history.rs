//! Per-page undo/redo as a stack of block-list splices.
//!
//! Every edit, from typing a letter to merging two blocks, is described as
//! "at index `at`, the blocks `removed` were replaced by `inserted`". Undo
//! swaps them back, redo swaps them forward. That one primitive covers text
//! edits, split, merge, kind changes and indentation. Consecutive typing in
//! one block is coalesced into a single entry.

use std::ops::Range;

/// Where the caret goes after undoing/redoing: a block (by `uid`) and a
/// selection in its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caret {
    pub uid: u64,
    pub sel: Range<usize>,
}

/// Entries of the same class and key may be merged while typing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// Not coalescible (structure, kind change, paste, ...).
    Discrete,
    /// Typing characters in the block with this uid.
    Insert(u64),
    /// Deleting characters in the block with this uid.
    Delete(u64),
}

#[derive(Debug, Clone)]
struct Entry<T> {
    at: usize,
    removed: Vec<T>,
    inserted: Vec<T>,
    before: Caret,
    after: Caret,
    class: Class,
    time_ms: u64,
}

/// Typing pauses longer than this start a new undo step.
const COALESCE_MS: u64 = 1000;
/// Keep the stack bounded.
const MAX_ENTRIES: usize = 2000;

/// See [`History::rebase`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shift {
    Added(usize),
    Removed(usize),
}

#[derive(Debug, Clone)]
pub struct History<T> {
    undo: Vec<Entry<T>>,
    redo: Vec<Entry<T>>,
    /// Set by caret moves and undo/redo: the next edit starts a new step.
    sealed: bool,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            sealed: true,
        }
    }
}

/// What an undo/redo changed: `blocks[at..at + inserted_len]` now holds
/// the restored blocks, `removed` are the blocks they replaced, and `caret`
/// says where the cursor goes.
#[derive(Debug, Clone)]
pub struct Applied<T> {
    pub at: usize,
    pub removed: Vec<T>,
    pub inserted_len: usize,
    pub caret: Caret,
}

impl<T: Clone> History<T> {
    pub fn new() -> Self {
        Self::default()
    }

    /// The next edit starts a new undo step (caret moved, focus changed, ...).
    pub fn seal(&mut self) {
        self.sealed = true;
    }

    /// Record an edit that has already been applied to the blocks.
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        at: usize,
        removed: Vec<T>,
        inserted: Vec<T>,
        before: Caret,
        after: Caret,
        class: Class,
        now_ms: u64,
    ) {
        self.redo.clear();
        if !self.sealed
            && class != Class::Discrete
            && removed.len() == 1
            && inserted.len() == 1
            && let Some(last) = self.undo.last_mut()
            && last.class == class
            && last.at == at
            && last.inserted.len() == 1
            && now_ms.saturating_sub(last.time_ms) <= COALESCE_MS
        {
            last.inserted = inserted;
            last.after = after;
            last.time_ms = now_ms;
            return;
        }
        self.sealed = class == Class::Discrete;
        self.undo.push(Entry {
            at,
            removed,
            inserted,
            before,
            after,
            class,
            time_ms: now_ms,
        });
        if self.undo.len() > MAX_ENTRIES {
            self.undo.remove(0);
        }
    }

    /// The list changed from outside (another device): a place was added (`Shift::Added`) or removed
    /// before, between or after what each step replaces. Steps whose own blocks moved apart cannot be
    /// taken back any more: they go, with the ones behind them.
    pub fn rebase(&mut self, shift: Shift) {
        fn walk<T>(stack: &mut Vec<Entry<T>>, shift: Shift, undo: bool) {
            let (mut p, added) = match shift {
                Shift::Added(p) => (p, true),
                Shift::Removed(p) => (p, false),
            };
            for i in (0..stack.len()).rev() {
                let e = &mut stack[i];
                let (now, then) = if undo { (e.inserted.len(), e.removed.len()) } else { (e.removed.len(), e.inserted.len()) };
                if p < e.at || (added && p == e.at) {
                    if added { e.at += 1 } else { e.at -= 1 }
                } else if p >= e.at + now {
                    p = p - now + then;
                } else {
                    stack.drain(..=i);
                    return;
                }
            }
        }
        walk(&mut self.undo, shift, true);
        walk(&mut self.redo, shift, false);
        self.sealed = true;
    }

    /// Bring the blocks remembered by the steps up to date (what another device changed in them stays
    /// after undoing). `f` changes one block and the caret in it.
    pub fn each(&mut self, mut f: impl FnMut(&mut T, Option<&mut Caret>)) {
        for e in self.undo.iter_mut().chain(&mut self.redo) {
            for b in &mut e.removed {
                f(b, Some(&mut e.before));
            }
            for b in &mut e.inserted {
                f(b, Some(&mut e.after));
            }
        }
        self.sealed = true;
    }

    pub fn clear(&mut self) {
        *self = Self { undo: Vec::new(), redo: Vec::new(), sealed: true };
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self, blocks: &mut Vec<T>) -> Option<Applied<T>> {
        let e = self.undo.pop()?;
        let applied = swap(blocks, e.at, e.inserted.len(), e.removed.clone(), e.before.clone());
        self.redo.push(e);
        self.sealed = true;
        Some(applied)
    }

    pub fn redo(&mut self, blocks: &mut Vec<T>) -> Option<Applied<T>> {
        let e = self.redo.pop()?;
        let applied = swap(blocks, e.at, e.removed.len(), e.inserted.clone(), e.after.clone());
        self.undo.push(e);
        self.sealed = true;
        Some(applied)
    }
}

/// Replace `blocks[at..at + old_len]` by `new` (clamped to the list size so a
/// corrupted entry cannot panic).
fn swap<T>(
    blocks: &mut Vec<T>,
    at: usize,
    old_len: usize,
    new: Vec<T>,
    caret: Caret,
) -> Applied<T> {
    let at = at.min(blocks.len());
    let end = (at + old_len).min(blocks.len());
    let inserted_len = new.len();
    let removed: Vec<T> = blocks.splice(at..end, new).collect();
    Applied {
        at,
        removed,
        inserted_len,
        caret,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caret(uid: u64) -> Caret {
        Caret { uid, sel: 0..0 }
    }

    fn typed(h: &mut History<String>, v: &mut Vec<String>, ix: usize, new: &str, t: u64) {
        let old = std::mem::replace(&mut v[ix], new.to_string());
        h.record(
            ix,
            vec![old],
            vec![new.to_string()],
            caret(ix as u64),
            caret(ix as u64),
            Class::Insert(ix as u64),
            t,
        );
    }

    #[test]
    fn typing_coalesces_within_window() {
        let mut h = History::new();
        let mut v = vec!["".to_string()];
        typed(&mut h, &mut v, 0, "a", 0);
        typed(&mut h, &mut v, 0, "ab", 100);
        typed(&mut h, &mut v, 0, "abc", 200);
        assert_eq!(h.undo.len(), 1);
        h.undo(&mut v).unwrap();
        assert_eq!(v, [""]);
        h.redo(&mut v).unwrap();
        assert_eq!(v, ["abc"]);
    }

    #[test]
    fn pause_or_seal_splits_steps() {
        let mut h = History::new();
        let mut v = vec!["".to_string()];
        typed(&mut h, &mut v, 0, "a", 0);
        typed(&mut h, &mut v, 0, "ab", 5000);
        h.seal();
        typed(&mut h, &mut v, 0, "abc", 5100);
        assert_eq!(h.undo.len(), 3);
        h.undo(&mut v);
        assert_eq!(v, ["ab"]);
        h.undo(&mut v);
        assert_eq!(v, ["a"]);
        h.undo(&mut v);
        assert_eq!(v, [""]);
        assert!(h.undo(&mut v).is_none());
    }

    #[test]
    fn insert_and_delete_do_not_coalesce() {
        let mut h = History::new();
        let mut v = vec!["ab".to_string()];
        typed(&mut h, &mut v, 0, "abc", 0);
        let old = std::mem::replace(&mut v[0], "ab".into());
        h.record(0, vec![old], vec!["ab".into()], caret(0), caret(0), Class::Delete(0), 10);
        assert_eq!(h.undo.len(), 2);
    }

    #[test]
    fn structural_split_and_merge_roundtrip() {
        let mut h = History::new();
        let mut v: Vec<String> = vec!["hello world".into(), "tail".into()];
        // split block 0 into two
        let old = v[0].clone();
        v.splice(0..1, ["hello ".to_string(), "world".to_string()]);
        h.record(
            0,
            vec![old],
            vec!["hello ".into(), "world".into()],
            Caret { uid: 0, sel: 6..6 },
            Caret { uid: 9, sel: 0..0 },
            Class::Discrete,
            0,
        );
        assert_eq!(v, ["hello ", "world", "tail"]);
        let a = h.undo(&mut v).unwrap();
        assert_eq!(v, ["hello world", "tail"]);
        assert_eq!(a.caret, Caret { uid: 0, sel: 6..6 });
        assert_eq!((a.removed.len(), a.inserted_len), (2, 1));
        let a = h.redo(&mut v).unwrap();
        assert_eq!(v, ["hello ", "world", "tail"]);
        assert_eq!(a.caret.uid, 9);
        assert!(h.undo(&mut v).is_some());
        assert!(!h.can_undo());
        assert!(h.can_redo());
    }

    #[test]
    fn new_edit_clears_redo_and_does_not_merge_into_undone() {
        let mut h = History::new();
        let mut v = vec!["".to_string()];
        typed(&mut h, &mut v, 0, "a", 0);
        h.undo(&mut v);
        assert!(h.can_redo());
        typed(&mut h, &mut v, 0, "x", 10);
        assert!(!h.can_redo());
        assert_eq!(h.undo.len(), 1);
    }

    #[test]
    fn undo_follows_a_list_changed_from_outside() {
        let mut h = History::new();
        let mut v: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        typed(&mut h, &mut v, 1, "b1", 0);
        h.seal();
        typed(&mut h, &mut v, 2, "c1", 5000);
        v.insert(0, "new".into());
        h.rebase(Shift::Added(0));
        v.insert(3, "mid".into());
        h.rebase(Shift::Added(3));
        assert_eq!(v, ["new", "a", "b1", "mid", "c1"]);
        h.undo(&mut v);
        assert_eq!(v, ["new", "a", "b1", "mid", "c"]);
        v.remove(1);
        h.rebase(Shift::Removed(1));
        h.undo(&mut v);
        assert_eq!(v, ["new", "b", "mid", "c"]);
        h.redo(&mut v);
        h.redo(&mut v);
        assert_eq!(v, ["new", "b1", "mid", "c1"]);
        // The block of a step is gone: that step and the older ones go.
        v.remove(3);
        h.rebase(Shift::Removed(3));
        assert!(!h.can_undo());
    }

    #[test]
    fn corrupted_entries_do_not_panic() {
        let mut h: History<String> = History::new();
        let mut v = vec!["a".to_string()];
        h.record(5, vec!["x".into()], vec!["y".into(), "z".into()], caret(0), caret(0), Class::Discrete, 0);
        assert!(h.undo(&mut v).is_some());
        assert!(h.redo(&mut v).is_some());
    }

    #[test]
    fn bounded() {
        let mut h: History<u8> = History::new();
        for i in 0..MAX_ENTRIES + 50 {
            h.record(0, vec![0], vec![1], caret(0), caret(0), Class::Discrete, i as u64);
        }
        assert_eq!(h.undo.len(), MAX_ENTRIES);
    }
}
