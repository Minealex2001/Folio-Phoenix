//! Store-facing description of a document change: the narrowest store call
//! that reproduces it (`BlockOp`), the diff that derives those calls from a
//! splice of the block list, and the function that executes one on a `Store`.
//!
//! No GPUI types in here.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use folio_core::Block;
use folio_store::{BlockPatch, Store};

use crate::model::DocBlock;

/// One change to one page of the store.
#[derive(Debug, Clone, PartialEq)]
pub enum BlockOp {
    /// Only the text changed (typing, deleting, pasting). `base`: the text it was edited from, so what
    /// another device wrote meanwhile stays (`folio_store::merge`); `None`: the text as it is, whole.
    Text { id: String, text: String, base: Option<String> },
    /// Kind, depth, checked flag or extra fields changed. `base`: the extra fields they were edited from.
    Fields { id: String, patch: BlockPatch, base: Option<serde_json::Map<String, serde_json::Value>> },
    /// A new block directly after `prev`; with no `prev`, directly before
    /// `next`; with neither, at the end.
    Insert { prev: Option<String>, next: Option<String>, block: Block },
    Delete { id: String },
    /// An existing block moved (drag, undo of a drag): between `prev` and `next`,
    /// same conventions as `Insert`. The store only rewrites that block's sort key.
    Move { id: String, prev: Option<String>, next: Option<String> },
}

impl BlockOp {
    pub fn block_id(&self) -> &str {
        match self {
            BlockOp::Text { id, .. } | BlockOp::Fields { id, .. } | BlockOp::Delete { id } | BlockOp::Move { id, .. } => id,
            BlockOp::Insert { block, .. } => &block.id,
        }
    }
}

/// What differs between two versions of the same block, as store calls.
fn field_ops(old: &Block, new: &Block, out: &mut Vec<BlockOp>) {
    if old.text != new.text {
        out.push(BlockOp::Text { id: new.id.clone(), text: new.text.clone(), base: Some(old.text.clone()) });
    }
    let mut patch = BlockPatch::default();
    if old.kind != new.kind {
        patch.kind = Some(new.kind.clone());
    }
    if old.depth != new.depth {
        patch.depth = Some(new.depth);
    }
    if old.checked != new.checked {
        patch.checked = Some(new.checked);
    }
    if old.extra != new.extra {
        patch.extra = Some(new.extra.clone());
    }
    if patch != BlockPatch::default() {
        let base = patch.extra.is_some().then(|| old.extra.clone());
        out.push(BlockOp::Fields { id: new.id.clone(), patch, base });
    }
}

/// The document changed by replacing `removed` with `blocks[at..at + inserted_len]`
/// (`blocks` is the list after the change). Returns the store calls, in the order
/// they must run, that turn the stored page into `blocks`.
pub fn diff_splice(blocks: &[DocBlock], at: usize, removed: &[DocBlock], inserted_len: usize) -> Vec<BlockOp> {
    let at = at.min(blocks.len());
    let end = (at + inserted_len).min(blocks.len());
    let ins = &blocks[at..end];

    if let Some(ops) = rotation_ops(blocks, at, removed, ins) {
        return ops;
    }
    if let Some(ops) = permutation_ops(blocks, at, removed, ins) {
        return ops;
    }

    let mut rem_pos: HashMap<&str, usize> = HashMap::new();
    for (i, b) in removed.iter().enumerate() {
        rem_pos.entry(b.id.as_str()).or_insert(i);
    }
    let ins_ids: HashSet<&str> = ins.iter().map(|b| b.id.as_str()).collect();
    // Blocks kept by id must keep their relative order, else replace everything.
    let mut ordered = true;
    let mut last: Option<usize> = None;
    for b in ins {
        if let Some(&p) = rem_pos.get(b.id.as_str()) {
            if last.is_some_and(|l| p <= l) {
                ordered = false;
            }
            last = Some(p);
        }
    }
    let kept = |b: &DocBlock| ordered && rem_pos.contains_key(b.id.as_str());

    let mut ops = Vec::new();
    for r in removed {
        if !ordered || !ins_ids.contains(r.id.as_str()) {
            ops.push(BlockOp::Delete { id: r.id.clone() });
        }
    }
    for (k, b) in ins.iter().enumerate() {
        if kept(b) {
            let old = &removed[rem_pos[b.id.as_str()]];
            field_ops(&old.to_core(), &b.to_core(), &mut ops);
            continue;
        }
        let idx = at + k;
        let (prev, next) = if idx > 0 {
            (Some(blocks[idx - 1].id.clone()), None)
        } else {
            // First block of the page: put it before the first block that
            // already exists in the store (kept, or untouched after the run).
            let next = ins[k + 1..]
                .iter()
                .find(|x| kept(x))
                .or_else(|| blocks.get(end))
                .map(|x| x.id.clone());
            (None, next)
        };
        ops.push(BlockOp::Insert { prev, next, block: b.to_core() });
    }
    ops
}

/// The blocks of `removed` reappear in `ins` as a rotation of the same run
/// (`A B` became `B A`: a block, with its children, was dragged elsewhere).
/// Returns the cheapest store calls: a `Move` for each block of the shorter
/// part, plus the field changes (depth) of every block.
fn rotation_ops(blocks: &[DocBlock], at: usize, removed: &[DocBlock], ins: &[DocBlock]) -> Option<Vec<BlockOp>> {
    let n = removed.len();
    if n < 2 || ins.len() != n {
        return None;
    }
    let mut seen = HashSet::new();
    if !removed.iter().all(|b| seen.insert(b.id.as_str())) {
        return None;
    }
    if ins.iter().any(|b| !seen.contains(b.id.as_str())) {
        return None;
    }
    let mut seen2 = HashSet::new();
    if !ins.iter().all(|b| seen2.insert(b.id.as_str())) {
        return None;
    }
    // ins == removed[k..] + removed[..k] for some 0 < k < n
    let k = removed.iter().position(|b| b.id == ins[0].id)?;
    if k == 0 || !(0..n).all(|i| ins[i].id == removed[(i + k) % n].id) {
        return None;
    }
    // Part A = removed[..k] went to the end; part B = removed[k..] went to the front.
    // Move the shorter one (in the new order, so every `prev` is already in place).
    let (moved_lo, moved_hi) = if k <= n - k { (n - k, n) } else { (0, n - k) };
    let mut ops = Vec::new();
    for i in moved_lo..moved_hi {
        let idx = at + i;
        let (prev, next) = if i > 0 || at > 0 {
            (Some(blocks[idx - 1].id.clone()), None)
        } else {
            // first of the page: before the first block of `ins` that stays put
            (None, ins.iter().enumerate().find(|(j, _)| !(moved_lo..moved_hi).contains(j)).map(|(_, b)| b.id.clone()))
        };
        ops.push(BlockOp::Move { id: ins[i].id.clone(), prev, next });
    }
    let old: HashMap<&str, &DocBlock> = removed.iter().map(|b| (b.id.as_str(), b)).collect();
    for b in ins {
        field_ops(&old[b.id.as_str()].to_core(), &b.to_core(), &mut ops);
    }
    Some(ops)
}

/// The blocks of `removed` reappear in `ins` in another order that is not a rotation (several
/// blocks dragged together). Returns a `Move` for every block that is not part of the longest
/// run that kept its relative order, in the new order so every `prev` is already in place,
/// plus the field changes of every block.
fn permutation_ops(blocks: &[DocBlock], at: usize, removed: &[DocBlock], ins: &[DocBlock]) -> Option<Vec<BlockOp>> {
    let n = removed.len();
    if n < 2 || ins.len() != n {
        return None;
    }
    let mut old: HashMap<&str, usize> = HashMap::new();
    for (i, b) in removed.iter().enumerate() {
        if old.insert(b.id.as_str(), i).is_some() {
            return None;
        }
    }
    let mut pos = Vec::with_capacity(n);
    let mut seen = HashSet::new();
    for b in ins {
        let p = *old.get(b.id.as_str())?;
        if !seen.insert(p) {
            return None;
        }
        pos.push(p);
    }
    let keep = longest_increasing(&pos);
    let mut ops = Vec::new();
    for i in 0..n {
        if keep[i] {
            continue;
        }
        let idx = at + i;
        let (prev, next) = if idx > 0 {
            (Some(blocks[idx - 1].id.clone()), None)
        } else {
            let next = (i + 1..n).find(|&j| keep[j]).map(|j| ins[j].id.clone()).or_else(|| blocks.get(at + n).map(|b| b.id.clone()));
            (None, next)
        };
        ops.push(BlockOp::Move { id: ins[i].id.clone(), prev, next });
    }
    for (i, b) in ins.iter().enumerate() {
        field_ops(&removed[pos[i]].to_core(), &b.to_core(), &mut ops);
    }
    Some(ops)
}

/// Which elements of `v` (distinct numbers) belong to one longest strictly increasing subsequence.
pub(crate) fn longest_increasing(v: &[usize]) -> Vec<bool> {
    let mut tails: Vec<usize> = Vec::new(); // indices into v
    let mut prev: Vec<Option<usize>> = vec![None; v.len()];
    for i in 0..v.len() {
        let p = tails.partition_point(|&t| v[t] < v[i]);
        prev[i] = p.checked_sub(1).map(|q| tails[q]);
        if p == tails.len() {
            tails.push(i);
        } else {
            tails[p] = i;
        }
    }
    let mut keep = vec![false; v.len()];
    let mut cur = tails.last().copied();
    while let Some(i) = cur {
        keep[i] = true;
        cur = prev[i];
    }
    keep
}

/// Run one op against the store. `Ok(false)`: the block it addresses is gone.
pub fn apply(store: &mut Store, page: &str, op: &BlockOp) -> Result<bool> {
    Ok(match op {
        BlockOp::Text { id, text, base: Some(base) } => store.edit_block_text(page, id, base, text)?,
        BlockOp::Text { id, text, base: None } => store.update_block_text(page, id, text)?,
        BlockOp::Fields { id, patch, base: Some(base) } => store.edit_block_fields(page, id, base, patch)?,
        BlockOp::Fields { id, patch, base: None } => store.update_block_fields(page, id, patch)?,
        BlockOp::Insert { block, .. } if store.block_row(page, &block.id)?.is_some() => {
            // Put back twice (deleted by another device while it was removed here and undone).
            let patch = BlockPatch {
                text: Some(block.text.clone()),
                kind: Some(block.kind.clone()),
                depth: Some(block.depth),
                checked: Some(block.checked),
                extra: Some(block.extra.clone()),
            };
            store.update_block_fields(page, &block.id, &patch)?
        }
        BlockOp::Insert { prev, next, block } => {
            // Another device may have deleted the neighbour a moment ago: the other one, else the end.
            let prev = known(store, page, prev)?;
            let next = known(store, page, next)?;
            store.insert_block_between(page, prev, next, block)?;
            true
        }
        BlockOp::Delete { id } => store.delete_block(page, id)?,
        BlockOp::Move { id, prev, next } => {
            let (prev, next) = (known(store, page, prev)?, known(store, page, next)?);
            if store.block_row(page, id)?.is_none() {
                return Ok(false);
            }
            store.move_block(page, id, prev, next)?;
            true
        }
    })
}

/// Make `queued`, the newest change waiting for a block, say a later text edit of it too. Only when the edit
/// starts from the text `queued` leaves: if another device's letters came into the page in between, joining the
/// two would count them as written here, and saving would write them twice. False: the edit waits on its own.
pub(crate) fn join_text(queued: &mut BlockOp, base: Option<&str>, text: &str) -> bool {
    match queued {
        // (`base` stays the first one: the whole run was typed on it)
        BlockOp::Text { text: t, .. } | BlockOp::Insert { block: Block { text: t, .. }, .. } if base.is_none_or(|b| b == t) => {
            *t = text.to_string();
            true
        }
        _ => false,
    }
}

/// `id`, if the page still has that block.
fn known<'a>(store: &Store, page: &str, id: &'a Option<String>) -> Result<Option<&'a str>> {
    Ok(match id.as_deref() {
        Some(i) if store.block_row(page, i)?.is_some() => Some(i),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Kind, prepare_blocks};
    use serde_json::Map;

    fn doc(ids_texts: &[(&str, &str)]) -> Vec<DocBlock> {
        prepare_blocks(
            ids_texts
                .iter()
                .map(|(i, t)| Block {
                    id: (*i).into(),
                    kind: "paragraph".into(),
                    text: (*t).into(),
                    depth: 0,
                    checked: None,
                    extra: Map::new(),
                })
                .collect(),
        )
    }

    #[test]
    fn typing_is_a_single_text_op() {
        let before = doc(&[("a", "x"), ("b", "y")]);
        let mut after = before.clone();
        after[0].source = "xz".into();
        let ops = diff_splice(&after, 0, &before[0..1], 1);
        assert_eq!(ops, vec![BlockOp::Text { id: "a".into(), text: "xz".into(), base: Some("x".into()) }]);
    }

    #[test]
    fn kind_depth_checked_are_one_fields_op() {
        let before = doc(&[("a", "x")]);
        let mut after = before.clone();
        after[0].set_kind(Kind::Todo);
        after[0].checked = true;
        after[0].depth = 2;
        let ops = diff_splice(&after, 0, &before, 1);
        assert_eq!(
            ops,
            vec![BlockOp::Fields {
                id: "a".into(),
                patch: BlockPatch {
                    kind: Some("todo".into()),
                    depth: Some(2),
                    checked: Some(Some(true)),
                    ..Default::default()
                },
                base: None,
            }]
        );
    }

    #[test]
    fn split_updates_one_and_inserts_after() {
        let before = doc(&[("a", "hello world"), ("c", "tail")]);
        let mut after = doc(&[("a", "hello"), ("b", " world"), ("c", "tail")]);
        after[1].source = " world".into();
        let ops = diff_splice(&after, 0, &before[0..1], 2);
        assert_eq!(ops.len(), 2);
        assert!(matches!(&ops[0], BlockOp::Text { id, text, .. } if id == "a" && text == "hello"));
        assert!(
            matches!(&ops[1], BlockOp::Insert { prev: Some(p), next: None, block } if p == "a" && block.id == "b")
        );
    }

    #[test]
    fn merge_updates_first_and_deletes_second() {
        let before = doc(&[("a", "ab"), ("b", "cd")]);
        let after = doc(&[("a", "abcd")]);
        let ops = diff_splice(&after, 0, &before, 1);
        assert_eq!(
            ops,
            vec![BlockOp::Delete { id: "b".into() }, BlockOp::Text { id: "a".into(), text: "abcd".into(), base: Some("ab".into()) }]
        );
    }

    #[test]
    fn insert_at_start_goes_before_existing_block() {
        let after = doc(&[("x", ""), ("y", ""), ("z", "kept")]);
        let ops = diff_splice(&after, 0, &[], 2);
        assert!(matches!(&ops[0], BlockOp::Insert { prev: None, next: Some(n), block } if n == "z" && block.id == "x"));
        assert!(matches!(&ops[1], BlockOp::Insert { prev: Some(p), next: None, block } if p == "x" && block.id == "y"));
        // into an empty page
        let only = doc(&[("x", "")]);
        let ops = diff_splice(&only, 0, &[], 1);
        assert!(matches!(&ops[0], BlockOp::Insert { prev: None, next: None, .. }));
    }

    #[test]
    fn swapped_blocks_become_one_move() {
        let before = doc(&[("a", "1"), ("b", "2")]);
        let after = doc(&[("b", "2"), ("a", "1")]);
        let ops = diff_splice(&after, 0, &before, 2);
        assert_eq!(ops.len(), 1, "{ops:?}");
        assert!(matches!(&ops[0], BlockOp::Move { .. }));
    }

    #[test]
    fn identical_blocks_produce_no_ops() {
        let before = doc(&[("a", "x")]);
        assert!(diff_splice(&before, 0, &before, 1).is_empty());
    }
}
