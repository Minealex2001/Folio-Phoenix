//! Selecting whole blocks.
//!
//! This file is the pure model (no GPUI): which blocks are selected, how a selection
//! grows and shrinks, and the Markdown a selection is copied as. The page glue (keys,
//! mouse, rendering, actions) lives in [`glue`].
//!
//! The owner's rule is that every structural operation treats a block together with its
//! children, so a selection is a set of *roots*: blocks that are selected on their own
//! account, each standing for its whole subtree (the deeper blocks that follow it). No root
//! lies inside the subtree of another. Indices are positions in `Doc::blocks`.

use folio_i18n::tr;
use std::ops::Range;

use crate::model::{DocBlock, Kind};

mod glue;
pub(crate) use glue::{SelState, bind_keys, clip_blocks, copy_synced_block, is_block_clip, port};

/// How deep the blocks are; lets the model work on plain numbers in tests and on
/// `DocBlock`s in the app.
pub trait Depths {
    fn len(&self) -> usize;
    fn depth(&self, i: usize) -> u32;
}

impl Depths for [u32] {
    fn len(&self) -> usize {
        <[u32]>::len(self)
    }
    fn depth(&self, i: usize) -> u32 {
        self[i]
    }
}

impl Depths for [DocBlock] {
    fn len(&self) -> usize {
        <[DocBlock]>::len(self)
    }
    fn depth(&self, i: usize) -> u32 {
        self[i].depth
    }
}

/// One past the last block of the subtree rooted at `ix`.
pub fn subtree_end<D: Depths + ?Sized>(d: &D, ix: usize) -> usize {
    if ix >= d.len() {
        return ix;
    }
    let depth = d.depth(ix);
    let mut end = ix + 1;
    while end < d.len() && d.depth(end) > depth {
        end += 1;
    }
    end
}

/// The roots of the blocks `lo..=hi` taken in document order: `lo` is a root, so is the
/// first block after its subtree, and so on while the start is `<= hi`. Also returns where the
/// last root's subtree ends, which is where the selection really stops (it can lie beyond
/// `hi`: a selected block brings its children).
pub fn roots_between<D: Depths + ?Sized>(d: &D, lo: usize, hi: usize) -> (Vec<usize>, usize) {
    let mut roots = Vec::new();
    let mut i = lo;
    let hi = hi.min(d.len().saturating_sub(1));
    while i <= hi && i < d.len() {
        roots.push(i);
        i = subtree_end(d, i);
    }
    (roots, i)
}

/// The nearest block above `ix` that is at most as deep: its previous sibling (or its parent
/// when it is the first child). `None` at the top of the page.
pub fn previous_peer<D: Depths + ?Sized>(d: &D, ix: usize) -> Option<usize> {
    let depth = d.depth(ix);
    (0..ix).rev().find(|&j| d.depth(j) <= depth)
}

/// Merge the subtrees of `roots` (any order, nesting allowed) into sorted disjoint ranges.
pub fn root_ranges<D: Depths + ?Sized>(d: &D, roots: &[usize]) -> Vec<Range<usize>> {
    let mut roots: Vec<usize> = roots.iter().copied().filter(|&r| r < d.len()).collect();
    roots.sort_unstable();
    roots.dedup();
    let mut out: Vec<Range<usize>> = Vec::new();
    for r in roots {
        if let Some(last) = out.last_mut() {
            if r < last.end {
                continue; // inside the previous subtree
            }
            if r == last.end {
                last.end = subtree_end(d, r);
                continue; // touches the previous range: one continuous run
            }
        }
        out.push(r..subtree_end(d, r));
    }
    out
}

/// Whether `ix` lies in one of the sorted disjoint `ranges`.
pub fn in_ranges(ranges: &[Range<usize>], ix: usize) -> bool {
    let p = ranges.partition_point(|r| r.end <= ix);
    ranges.get(p).is_some_and(|r| r.start <= ix)
}

/// The selected blocks: the roots plus the end the next Shift+arrow moves (`anchor` stays,
/// `focus` moves).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub anchor: usize,
    pub focus: usize,
    roots: Vec<usize>,
}

impl Selection {
    /// Just block `ix` (with its subtree).
    pub fn single(ix: usize) -> Self {
        Selection { anchor: ix, focus: ix, roots: vec![ix] }
    }

    /// Everything between two blocks, in whichever order they are given.
    pub fn between<D: Depths + ?Sized>(d: &D, anchor: usize, focus: usize) -> Self {
        let n = d.len();
        let (anchor, focus) = (anchor.min(n.saturating_sub(1)), focus.min(n.saturating_sub(1)));
        let (roots, _) = roots_between(d, anchor.min(focus), anchor.max(focus));
        Selection { anchor, focus, roots }
    }

    /// Every block of the page.
    pub fn all<D: Depths + ?Sized>(d: &D) -> Option<Self> {
        (d.len() > 0).then(|| Self::between(d, 0, d.len() - 1))
    }

    /// The selected roots, ascending; none lies inside another's subtree.
    pub fn roots(&self) -> &[usize] {
        &self.roots
    }

    /// The selected blocks as sorted disjoint ranges (roots with their subtrees).
    pub fn ranges<D: Depths + ?Sized>(&self, d: &D) -> Vec<Range<usize>> {
        root_ranges(d, &self.roots)
    }

    /// Number of selected blocks, subtrees included.
    #[allow(dead_code)]
    pub fn block_count<D: Depths + ?Sized>(&self, d: &D) -> usize {
        self.ranges(d).iter().map(|r| r.len()).sum()
    }

    /// Whether every root still points at a block (the page did not shrink under us).
    pub fn is_valid(&self, len: usize) -> bool {
        !self.roots.is_empty() && self.roots.iter().all(|&r| r < len) && self.anchor < len && self.focus < len
    }

    /// Whether the selected blocks form one run (no gap between roots).
    #[allow(dead_code)]
    pub fn is_contiguous<D: Depths + ?Sized>(&self, d: &D) -> bool {
        self.ranges(d).len() == 1
    }

    /// Ctrl+click: add `ix` (with its subtree) or, if it is selected, take it out. Taking out a
    /// block that sits inside a selected root removes that whole root (a parent never stays
    /// selected without its children). Returns false when nothing is left.
    pub fn toggle<D: Depths + ?Sized>(&mut self, d: &D, ix: usize) -> bool {
        if ix >= d.len() {
            return !self.roots.is_empty();
        }
        let covering = self.roots.iter().copied().find(|&r| r <= ix && ix < subtree_end(d, r));
        match covering {
            Some(r) => {
                self.roots.retain(|&x| x != r);
                if self.roots.is_empty() {
                    return false;
                }
                let near = *self.roots.iter().min_by_key(|&&x| x.abs_diff(ix)).unwrap();
                self.anchor = near;
                self.focus = near;
            }
            None => {
                // The new block may swallow roots that sit in its subtree.
                let end = subtree_end(d, ix);
                self.roots.retain(|&x| x < ix || x >= end);
                self.roots.push(ix);
                self.roots.sort_unstable();
                self.anchor = ix;
                self.focus = ix;
            }
        }
        true
    }

    /// Shift+Down (`down`) / Shift+Up: grow or shrink the selection by one root at the end the
    /// focus is on. Returns false when nothing changed (page edge, or the last root left).
    pub fn extend<D: Depths + ?Sized>(&mut self, d: &D, down: bool) -> bool {
        let n = d.len();
        if n == 0 {
            return false;
        }
        let (lo, hi) = (self.anchor.min(self.focus), self.anchor.max(self.focus));
        let (roots, end) = roots_between(d, lo, hi);
        if roots.is_empty() {
            return false;
        }
        let new_focus = if down {
            if self.focus >= self.anchor {
                // grow at the bottom: the block after the selection
                (end < n).then_some(end)
            } else {
                // the top is the moving end: drop the first root, if the anchor stays inside
                let second = subtree_end(d, roots[0]);
                (second <= self.anchor).then_some(second)
            }
        } else if self.focus <= self.anchor {
            // grow at the top: the previous peer of the first block (its parent at a boundary)
            previous_peer(d, lo).or(lo.checked_sub(1))
        } else {
            // the bottom is the moving end: drop the last root
            (roots.len() >= 2).then(|| roots[roots.len() - 2])
        };
        let Some(f) = new_focus else { return false };
        *self = Selection::between(d, self.anchor, f);
        self.focus = f;
        true
    }

    /// Plain Up / Down with blocks selected: collapse to the neighbouring block (the block
    /// after the selection / the previous peer of its first block).
    pub fn step<D: Depths + ?Sized>(&mut self, d: &D, down: bool) -> bool {
        let n = d.len();
        let (lo, hi) = (self.anchor.min(self.focus), self.anchor.max(self.focus));
        let (_, end) = roots_between(d, lo, hi);
        let to = if down { (end < n).then_some(end) } else { previous_peer(d, lo).or(lo.checked_sub(1)) };
        match to {
            Some(t) => {
                *self = Selection::single(t);
                true
            }
            None => false,
        }
    }
}

// -- Markdown ---------------------------------------------------------------------------

/// The blocks as Markdown text: what Ctrl+C puts on the system clipboard next to the
/// internal copy. `blocks` are in document order; depth is shown relative to the shallowest.
pub fn to_markdown(blocks: &[&DocBlock]) -> String {
    let base = blocks.iter().map(|b| b.depth).min().unwrap_or(0);
    let mut out = String::new();
    let mut prev_list = false;
    for (i, b) in blocks.iter().enumerate() {
        let (text, list) = block_markdown(b, (b.depth - base) as usize);
        if i > 0 {
            out.push('\n');
            if !(list && prev_list) {
                out.push('\n');
            }
        }
        out.push_str(&text);
        prev_list = list;
    }
    out
}

/// Markdown of one block, and whether it is a list item (list items are not separated by
/// a blank line).
fn block_markdown(b: &DocBlock, indent: usize) -> (String, bool) {
    let pad = "  ".repeat(indent);
    let s = b.source.as_str();
    let line = |prefix: &str| -> String {
        // Later lines of a multi-line block continue under the first.
        let cont = " ".repeat(prefix.chars().count());
        let mut it = s.split('\n');
        let mut o = format!("{pad}{prefix}{}", it.next().unwrap_or(""));
        for l in it {
            o.push('\n');
            o.push_str(&pad);
            o.push_str(&cont);
            o.push_str(l);
        }
        o
    };
    match &b.kind {
        Kind::Paragraph => (line(""), false),
        Kind::H1 => (line("# "), false),
        Kind::H2 => (line("## "), false),
        Kind::H3 => (line("### "), false),
        Kind::Bullet | Kind::Toggle => (line("- "), true),
        Kind::Numbered(n) => (line(&format!("{n}. ")), true),
        Kind::Todo => (line(if b.checked { "- [x] " } else { "- [ ] " }), true),
        Kind::Quote | Kind::Callout { .. } => (line("> "), false),
        Kind::Divider => (format!("{pad}---"), false),
        Kind::Code { .. } => {
            let lang = b.extra.get("codeLanguage").and_then(|v| v.as_str()).unwrap_or("");
            (format!("{pad}```{lang}\n{s}\n{pad}```"), false)
        }
        Kind::Table => {
            let t = b.table();
            let mut rows = Vec::new();
            for r in 0..t.row_count() {
                let cells: Vec<String> = (0..t.cols).map(|c| t.cell(r, c).replace('\n', " ").replace('|', "\\|")).collect();
                rows.push(format!("{pad}| {} |", cells.join(" | ")));
                if r == 0 {
                    rows.push(format!("{pad}|{}|", vec![" --- "; t.cols].join("|")));
                }
            }
            (rows.join("\n"), false)
        }
        Kind::Image => {
            let r = crate::image::resolve(&b.source, &b.extra);
            let addr = b.source.lines().next().unwrap_or("");
            (format!("{pad}![{}]({addr})", r.caption), false)
        }
        Kind::Other(n) if &**n == "drive" => match crate::drive_data::DriveData::parse(&b.source) {
            Some(d) => (d.outline().lines().map(|l| format!("{pad}{l}")).collect::<Vec<_>>().join("\n"), false),
            None => (line(""), false),
        },
        Kind::Other(n) if folio_interop::composite::is_composite(n) => (crate::composite_view::copy_text(n, s, &pad), false),
        Kind::Other(n) if &**n == "database" => (crate::database::copy_text(&b.source, &pad), false),
        // A «Página incrustada» copies as a link to its page (pasting it back offers «Página incrustada»).
        Kind::Other(n) if &**n == crate::page_embed_data::KIND => match crate::page_embed_data::EmbedSpec::parse(&b.source).page_id() {
            Some(id) => (format!("{pad}[{}]({})", tr!("editor-blocks-embedded-page-md"), folio_store::links::folio_page_uri(id)), false),
            None => (line(""), false),
        },
        Kind::Other(_) => (line(""), false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::prepare_blocks;
    use folio_core::Block;

    // depths of: 0 a, 1 b, 2 c, 1 d, 0 e, 0 f, 1 g, 0 h
    const D: [u32; 8] = [0, 1, 2, 1, 0, 0, 1, 0];

    #[test]
    fn subtree_and_roots() {
        assert_eq!(subtree_end(&D[..], 0), 4);
        assert_eq!(subtree_end(&D[..], 1), 3);
        assert_eq!(subtree_end(&D[..], 5), 7);
        assert_eq!(subtree_end(&D[..], 7), 8);
        // between a block inside a subtree and a later one: the subtree of every root is whole
        let (roots, end) = roots_between(&D[..], 1, 5);
        assert_eq!(roots, [1, 3, 4, 5]);
        assert_eq!(end, 7);
        let (roots, end) = roots_between(&D[..], 0, 2);
        assert_eq!((roots, end), (vec![0], 4));
    }

    #[test]
    fn range_selection_implies_subtrees_and_ignores_order() {
        let s = Selection::between(&D[..], 4, 0);
        assert_eq!(s.roots(), [0, 4]);
        assert_eq!(s.ranges(&D[..]), [0..5]);
        assert_eq!(s.block_count(&D[..]), 5);
        // ending on a child brings the rest of its parent's subtree if the parent is a root
        let s = Selection::between(&D[..], 5, 6);
        assert_eq!(s.roots(), [5]);
        assert_eq!(s.ranges(&D[..]), [5..7]);
        let s = Selection::single(2);
        assert_eq!(s.ranges(&D[..]), [2..3]);
    }

    #[test]
    fn select_all_covers_the_page_by_top_level_roots() {
        let s = Selection::all(&D[..]).unwrap();
        assert_eq!(s.roots(), [0, 4, 5, 7]);
        assert_eq!(s.ranges(&D[..]), [0..8]);
        assert!(Selection::all(&Vec::<u32>::new()[..]).is_none());
    }

    #[test]
    fn ranges_merge_touching_roots_and_drop_nested_ones() {
        assert_eq!(root_ranges(&D[..], &[4, 0, 1, 7]), [0..5, 7..8]);
        assert_eq!(root_ranges(&D[..], &[5, 4]), [4..7]);
        assert_eq!(root_ranges(&D[..], &[99]), Vec::<Range<usize>>::new());
        let r = root_ranges(&D[..], &[0, 5]);
        assert!(in_ranges(&r, 2) && in_ranges(&r, 6) && !in_ranges(&r, 4) && !in_ranges(&r, 7));
    }

    #[test]
    fn extending_down_grows_by_one_root_and_back() {
        let mut s = Selection::single(0);
        assert!(s.extend(&D[..], true));
        assert_eq!(s.ranges(&D[..]), [0..5]); // a(+subtree) then e
        assert!(s.extend(&D[..], true));
        assert_eq!(s.ranges(&D[..]), [0..7]); // f has a child
        assert!(s.extend(&D[..], true));
        assert_eq!(s.ranges(&D[..]), [0..8]);
        assert!(!s.extend(&D[..], true), "page end");
        // shrink from the bottom with Shift+Up
        assert!(s.extend(&D[..], false));
        assert_eq!(s.ranges(&D[..]), [0..7]);
        assert!(s.extend(&D[..], false));
        assert!(s.extend(&D[..], false));
        assert_eq!(s.ranges(&D[..]), [0..4]);
        assert!(!s.extend(&D[..], false) || s.ranges(&D[..])[0].start == 0);
    }

    #[test]
    fn extending_up_selects_the_previous_peer_or_the_parent() {
        let mut s = Selection::single(4); // e
        assert!(s.extend(&D[..], false));
        assert_eq!(s.ranges(&D[..]), [0..5]); // a with its subtree
        assert!(!s.extend(&D[..], false), "top of the page");
        // a first child goes up to its parent
        let mut s = Selection::single(1);
        assert!(s.extend(&D[..], false));
        assert_eq!(s.ranges(&D[..]), [0..4]);
        // shrinking from the top
        let mut s = Selection::single(4);
        s.extend(&D[..], false);
        assert!(s.extend(&D[..], true));
        assert_eq!(s.roots(), [4]);
    }

    #[test]
    fn shrinking_never_drops_the_anchor() {
        // anchor is a child inside the first root: the top cannot shrink past it
        let mut s = Selection::between(&D[..], 2, 4);
        s.focus = 2;
        s.anchor = 4; // the top is the moving end
        assert!(!s.extend(&D[..], true) || s.ranges(&D[..])[0].end > 4);
        let mut one = Selection::single(3);
        assert!(!one.extend(&[0u32][..], true));
    }

    #[test]
    fn ctrl_click_toggles_roots() {
        let mut s = Selection::single(0);
        assert!(s.toggle(&D[..], 5));
        assert_eq!(s.roots(), [0, 5]);
        assert!(!s.is_contiguous(&D[..]));
        assert_eq!(s.ranges(&D[..]), [0..4, 5..7]);
        // toggling a child of a selected root removes the whole root
        assert!(s.toggle(&D[..], 2));
        assert_eq!(s.roots(), [5]);
        // adding a parent swallows its selected child
        let mut s = Selection::single(2);
        s.toggle(&D[..], 6);
        s.toggle(&D[..], 5);
        assert_eq!(s.roots(), [2, 5]);
        // the last one off leaves nothing
        let mut s = Selection::single(0);
        assert!(!s.toggle(&D[..], 1));
    }

    #[test]
    fn stepping_moves_a_single_selection() {
        let mut s = Selection::single(0);
        assert!(s.step(&D[..], true));
        assert_eq!(s, Selection::single(4));
        assert!(s.step(&D[..], false));
        assert_eq!(s, Selection::single(0));
        assert!(!s.step(&D[..], false));
    }

    #[test]
    fn validity_after_the_page_shrinks() {
        let s = Selection::between(&D[..], 2, 6);
        assert!(s.is_valid(8));
        assert!(!s.is_valid(5));
    }

    fn blk(kind: &str, text: &str, depth: u32) -> Block {
        Block { id: format!("p_{text}"), kind: kind.into(), text: text.into(), depth, checked: None, extra: Default::default() }
    }

    #[test]
    fn markdown_of_blocks_keeps_kind_and_nesting() {
        let mut t = blk("todo", "done", 1);
        t.checked = Some(true);
        let blocks = prepare_blocks(vec![
            blk("h2", "Title", 0),
            blk("paragraph", "text", 0),
            blk("bullet", "one", 0),
            blk("bullet", "two", 1),
            blk("numbered", "n", 1),
            t,
            blk("quote", "q", 0),
            blk("divider", "", 0),
        ]);
        let refs: Vec<&DocBlock> = blocks.iter().collect();
        assert_eq!(
            to_markdown(&refs),
            "## Title\n\ntext\n\n- one\n  - two\n  1. n\n  - [x] done\n\n> q\n\n---"
        );
        // depth is relative to the shallowest block
        let refs: Vec<&DocBlock> = blocks[3..6].iter().collect();
        assert_eq!(to_markdown(&refs), "- two\n1. n\n- [x] done");
    }

    #[test]
    fn markdown_of_code_tables_and_images() {
        let mut code = blk("code", "let x = 1;\nlet y = 2;", 0);
        code.extra.insert("codeLanguage".into(), "rust".into());
        let table = crate::table::Table::empty(2, 2).encode();
        let blocks = prepare_blocks(vec![code, blk("table", &table, 0), blk("image", "attachments/a.png", 0)]);
        let refs: Vec<&DocBlock> = blocks.iter().collect();
        let md = to_markdown(&refs);
        assert!(md.starts_with("```rust\nlet x = 1;\nlet y = 2;\n```\n\n| "), "{md}");
        assert!(md.contains("| --- | --- |"), "{md}");
        assert!(md.ends_with("![](attachments/a.png)"), "{md}");
    }
}
