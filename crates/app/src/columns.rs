//! The blocks of the page that are drawn inside a column (`folio_core::columns`), seen from the document: every change
//! of the structure keeps each column pointing at what it had, and nothing gets in or out of one by accident.

use std::collections::HashMap;
use std::ops::Range;

use folio_core::columns::{self, At, Point as Say, Slot};
use gpui::{App, Context, Pixels, Point, Window};

use crate::composite_view::CompositeView;
use crate::doc::{Doc, Edited};
use crate::editor::Nav;
use crate::history::{Caret, Class};
use crate::model::{DocBlock, Kind};
use crate::page::PageView;
use crate::page_ext::DropTarget;

/// A place in a column: the columns block (uid), the column, and the entry it goes before.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Into {
    pub list: u64,
    pub col: usize,
    pub at: usize,
}

pub fn is_list(b: &DocBlock) -> bool {
    matches!(&b.kind, Kind::Other(n) if &**n == columns::LIST)
}

/// Columns that point at blocks of the page.
pub fn holds(b: &DocBlock) -> bool {
    is_list(b) && b.source.contains("\"ref\"") && !columns::refs(&b.source).is_empty()
}

pub fn slots(blocks: &[DocBlock]) -> Vec<Option<Slot>> {
    if !blocks.iter().any(holds) {
        return vec![None; blocks.len()];
    }
    columns::slots(blocks.len(), |i| at_of(&blocks[i]))
}

fn at_of(b: &DocBlock) -> At<'_> {
    At { kind: if is_list(b) { columns::LIST } else { "" }, id: &b.id, text: &b.source, depth: b.depth }
}

/// The columns that point at blocks given new ids point at those.
pub fn rename(blocks: &mut [DocBlock], names: &HashMap<String, String>) {
    for b in blocks.iter_mut().filter(|b| holds(b)) {
        if let Some(t) = columns::remap(&b.source, names) {
            b.source = t;
            b.refresh();
        }
    }
}

/// The columns block a block at `ix` with `depth` would be inside of.
fn inside(blocks: &[DocBlock], ix: usize, mut depth: u32) -> Option<usize> {
    for j in (0..ix.min(blocks.len())).rev() {
        if blocks[j].depth < depth {
            if holds(&blocks[j]) {
                return Some(j);
            }
            depth = blocks[j].depth;
        }
    }
    None
}

/// Whether going to `depth` leaves the block at `ix` in the same columns (or out of any).
pub fn stays(blocks: &[DocBlock], ix: usize, depth: u32) -> bool {
    blocks.get(ix).is_some_and(|b| inside(blocks, ix, b.depth) == inside(blocks, ix, depth))
}

/// The change «`blocks[at..end]` become `new`» with the columns it leaves pointing at nothing put right: at the
/// next block that was written after the one that goes, or at nothing. They are part of the change, so undoing it
/// brings everything back.
pub fn keep_places(blocks: &[DocBlock], at: usize, end: usize, new: Vec<DocBlock>) -> (usize, usize, Vec<DocBlock>) {
    if !blocks.iter().any(holds) {
        return (at, end, new);
    }
    let n = at + new.len() + blocks.len() - end;
    let result = |i: usize| if i < at { &blocks[i] } else if i < at + new.len() { &new[i - at] } else { &blocks[i - at - new.len() + end] };
    let texts = columns::settle(blocks.len(), |i| at_of(&blocks[i]), n, |i| at_of(result(i)));
    let (Some(lo), Some(hi)) = (texts.iter().map(|t| t.0).min(), texts.iter().map(|t| t.0).max()) else { return (at, end, new) };
    let lo = lo.min(at);
    let hi = (hi + 1).max(at + new.len());
    let mut out: Vec<DocBlock> = (lo..hi).map(|i| result(i).clone()).collect();
    for (j, t) in texts {
        out[j - lo].source = t;
        out[j - lo].refresh();
    }
    let end = hi - new.len() - at + end;
    (lo, end, out)
}

impl Doc {
    /// Whether two blocks are in the same run of the same column (or both in the page itself).
    pub fn same_place(&self, a: usize, b: usize) -> bool {
        let s = slots(&self.blocks);
        s.get(a).copied().flatten() == s.get(b).copied().flatten()
    }

    /// `new` go in a column, one after another (the deeper ones, with the one before them). `text`: what the columns
    /// say now, if it changes too. One undo step.
    pub fn insert_into(&mut self, to: Into, mut new: Vec<DocBlock>, text: Option<&str>, now: u64) -> Option<Edited> {
        let l = self.index_of(to.list)?;
        let base = new.first()?.depth;
        let depth = self.blocks[l].depth + 1;
        for b in &mut new {
            b.depth = b.depth.saturating_sub(base) + depth;
        }
        let leads: Vec<String> = new.iter().filter(|b| b.depth == depth).map(|b| b.id.clone()).collect();
        let caret = Caret { uid: new[0].uid, sel: 0..0 };
        let mut all = self.blocks.clone();
        all[l].source = columns::put(text.unwrap_or(&all[l].source), to.col, to.at, &leads)?;
        all[l].refresh();
        let end = self.subtree_end(l);
        all.splice(end..end, new);
        self.become_blocks(all, caret, now)
    }

    /// The blocks of `roots`, with what is under them, go to a column. One undo step.
    pub fn move_into(&mut self, roots: &[usize], to: Into, now: u64) -> Option<Edited> {
        let l = self.index_of(to.list)?;
        let ranges = self.root_ranges(roots);
        if ranges.is_empty() || ranges.iter().any(|r| r.contains(&l)) {
            return None;
        }
        let depth = self.blocks[l].depth + 1;
        let old = slots(&self.blocks);
        let moved = |i: usize| ranges.iter().any(|r| r.contains(&i));
        let mut chunk = Vec::new();
        for r in &ranges {
            let base = self.blocks[r.start].depth;
            for b in &self.blocks[r.clone()] {
                let mut b = b.clone();
                b.depth = b.depth - base + depth;
                if b.depth as usize > crate::ops::MAX_DEPTH as usize {
                    return None;
                }
                chunk.push(b);
            }
        }
        let leads: Vec<String> = ranges.iter().map(|r| self.blocks[r.start].id.clone()).collect();
        // Those that already were in these columns leave their place, to what was written after them if anything.
        let fresh: Vec<String> = leads.iter().map(|id| format!("new:{id}")).collect();
        let text = columns::put(&self.blocks[l].source, to.col, to.at, &fresh)?;
        let text = columns::repoint(&text, |id| {
            if let Some(id) = id.strip_prefix("new:") {
                return Some(Say::To(id.to_string()));
            }
            let lead = ranges.iter().map(|r| r.start).find(|&i| self.blocks[i].id == id && old[i].is_some_and(|s| s.list == l && s.lead == i))?;
            let next = (0..self.blocks.len()).find(|&i| i != lead && !moved(i) && self.blocks[i].depth == depth && old[i].is_some_and(|s| s.list == l && s.lead == lead));
            Some(next.map_or(Say::Gone, |i| Say::To(self.blocks[i].id.clone())))
        })?;
        let caret = Caret { uid: chunk[0].uid, sel: 0..0 };
        let end = self.subtree_end(l);
        let mut all = Vec::with_capacity(self.blocks.len());
        for i in 0..=self.blocks.len() {
            if i == end {
                all.append(&mut chunk);
            }
            if i < self.blocks.len() && !moved(i) {
                let mut b = self.blocks[i].clone();
                if i == l {
                    b.source = text.clone();
                    b.refresh();
                }
                all.push(b);
            }
        }
        self.become_blocks(all, caret, now)
    }

    /// The columns at `ix` say `text`, that has whole blocks in it: they are taken out to the page. One undo step.
    pub fn scatter_columns(&mut self, ix: usize, text: String, now: u64) -> Option<Edited> {
        let mut list = self.blocks.get(ix)?.to_core();
        list.text = text;
        let mut parts = crate::model::prepare_blocks(columns::scatter(vec![list])).into_iter();
        let head = parts.next()?;
        let mut all = self.blocks.clone();
        all[ix].source = head.source;
        all[ix].refresh();
        let end = self.subtree_end(ix);
        let new: Vec<DocBlock> = parts
            .map(|mut b| {
                b.uid = self.fresh_uid();
                b
            })
            .collect();
        let caret = Caret { uid: self.blocks[ix].uid, sel: 0..0 };
        all.splice(end..end, new);
        self.become_blocks(all, caret, now)
    }

    /// The columns at `ix` say `text`, that points at less than before (a column was removed): what it no longer points
    /// at goes. One undo step.
    pub fn write_columns(&mut self, ix: usize, text: &str, now: u64) -> Option<Edited> {
        let left = columns::refs(text);
        let old = slots(&self.blocks);
        let caret = Caret { uid: self.blocks[ix].uid, sel: 0..0 };
        let mut all = Vec::with_capacity(self.blocks.len());
        for (i, b) in self.blocks.iter().enumerate() {
            // (what is in columns inside of these goes with them)
            let mut s = old[i];
            while let Some(o) = s.filter(|s| s.list != ix) {
                s = old[o.list];
            }
            if s.is_some_and(|s| !left.contains(&self.blocks[s.lead].id)) {
                continue;
            }
            let mut b = b.clone();
            if i == ix {
                b.source = text.to_string();
                b.refresh();
            }
            all.push(b);
        }
        self.become_blocks(all, caret, now)
    }

    /// The columns at `ix` with its blocks inside, whole (`folio_core::columns::gather`).
    pub fn whole_columns(&self, ix: usize) -> Option<folio_core::Block> {
        let blocks: Vec<_> = self.blocks[ix..self.subtree_end(ix)].iter().map(DocBlock::to_core).collect();
        columns::gather(blocks).into_iter().next()
    }

    /// Replace the part of the list that is different.
    fn become_blocks(&mut self, all: Vec<DocBlock>, caret: Caret, now: u64) -> Option<Edited> {
        if self.locked {
            return None;
        }
        let same = |a: &DocBlock, b: &DocBlock| a.uid == b.uid && a.depth == b.depth && a.source == b.source;
        let start = self.blocks.iter().zip(&all).take_while(|(a, b)| same(a, b)).count();
        let most = self.blocks.len().min(all.len()) - start;
        let tail = self.blocks.iter().rev().zip(all.iter().rev()).take(most).take_while(|(a, b)| same(a, b)).count();
        let gone: Range<usize> = start..self.blocks.len() - tail;
        let new = all[start..all.len() - tail].to_vec();
        if gone.is_empty() && new.is_empty() {
            return None;
        }
        self.splice(start, gone.len(), new, caret.clone(), caret.clone(), Class::Discrete, now);
        Some(Edited { caret })
    }
}

impl PageView {
    /// Where something that goes at the end of the page goes after. (Not in the columns it ends with: a paragraph is
    /// left after them.)
    pub(crate) fn end_of_page(&mut self) -> Option<usize> {
        let last = self.doc.blocks.len().checked_sub(1)?;
        if self.slot(last).is_none() {
            return Some(last);
        }
        let (old, now) = (self.visible_uids(), self.now_ms());
        let p = self.doc.new_block(Kind::Paragraph, 0, String::new());
        self.doc.insert_after(Some(last), p, now)?;
        self.sync_rows(&old);
        Some(last + 1)
    }

    fn columns_view(&self, list: u64) -> Option<gpui::Entity<CompositeView>> {
        self.ext.composites.get(&list).map(|(v, _, _)| v.clone())
    }

    /// From the block a column points at (or what is after it) to what is above or below in that column.
    pub(crate) fn navigate_column(&mut self, list: u64, id: &str, nav: Nav, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(v) = self.columns_view(list) {
            v.update(cx, |v, cx| v.navigate_from(id, nav, window, cx));
        }
    }

    /// The empty paragraph `id` a column starts a place with goes, and the caret stays in the column.
    pub(crate) fn leave_column(&mut self, list: u64, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(v), Some(ix)) = (self.columns_view(list), self.doc.blocks.iter().position(|b| b.id == id)) else { return };
        let Some(place) = v.read(cx).place_of(id) else { return };
        self.end_editing(None, cx);
        if self.structural_quiet(cx, |doc, now| doc.delete_roots(&[ix], now)).is_none() {
            return;
        }
        self.refresh_composites(window, cx);
        v.update(cx, |v, cx| v.focus_near(place, window, cx));
    }

    /// The caret goes to the blocks of the page a column points at with `id`, coming from above or below.
    pub(crate) fn enter_column(&mut self, list: u64, id: &str, nav: Nav, window: &mut Window, cx: &mut Context<Self>) {
        let up = matches!(nav, Nav::Up(_) | Nav::Left);
        let all = self.in_column(list, id);
        let ok = |i: &&usize| {
            let k = &self.doc.blocks[**i].kind;
            k.is_editable() || matches!(k, Kind::Table) || crate::task_view::is_task(k)
        };
        let target = if up { all.iter().rev().find(ok) } else { all.iter().find(ok) };
        let Some(&t) = target else { return self.navigate_column(list, id, nav, window, cx) };
        let b = &self.doc.blocks[t];
        let sel = if matches!(nav, Nav::Left) { b.source.len()..b.source.len() } else { 0..0 };
        self.start_editing(b.uid, sel, false, true, window, cx);
        if let (Nav::Up(x) | Nav::Down(x), Some((editor, _))) = (nav, self.editor.as_ref()) {
            editor.update(cx, |e, cx| e.place_cursor_at(x, up, cx));
        }
    }

    /// `/` in a column with a block that is not written in it: a block of the page there, that becomes what was asked for
    /// as if it had been asked for in the page.
    pub(crate) fn make_in_column(&mut self, to: Into, text: &str, command: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut made = None;
        self.structural(window, cx, |doc, now| {
            let p = doc.new_block(Kind::Paragraph, 0, String::new());
            made = Some(p.uid);
            doc.insert_into(to, vec![p], Some(text), now)
        });
        let Some(uid) = made else { return };
        self.refresh_composites(window, cx);
        self.ask_slash(uid, command, window, cx);
    }

    /// Where in a column a block let go at `pos` would be.
    pub(crate) fn drop_in_column(&self, pos: Point<Pixels>, cx: &App) -> Option<DropTarget> {
        let on_screen = |list: u64| {
            let row = self.doc.index_of(list).and_then(|ix| self.row_for_block(ix))?;
            self.list_state.bounds_for_item(row).filter(|b| b.contains(&pos))
        };
        // (of columns inside columns, the innermost)
        let mut best: Option<(f32, DropTarget)> = None;
        for (&uid, (v, mode, _)) in &self.ext.composites {
            if *mode != crate::composite_view::Mode::Columns || on_screen(uid).is_none() {
                continue;
            }
            let Some(at) = v.read(cx).drop_at(pos) else { continue };
            let Some(ix) = self.doc.index_of(uid) else { continue };
            if best.as_ref().is_none_or(|b| at.width < b.0) {
                let into = Into { list: uid, col: at.col, at: at.at };
                best = Some((at.width, DropTarget { to: self.doc.subtree_end(ix), depth: self.doc.blocks[ix].depth, y: at.y, x: at.x, width: at.width, into: Some(into) }));
            }
        }
        best.map(|b| b.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::Block;
    use crate::model::prepare_blocks;

    fn b(id: &str, kind: &str, text: &str, depth: u32) -> Block {
        Block { id: id.into(), kind: kind.into(), text: text.into(), depth, checked: None, extra: Default::default() }
    }

    /// a · columns [título, tabla | gráfico] · t · f (after the table) · g · z
    fn doc() -> Doc {
        let text = r#"{"v":2,"columns":[{"blocks":[{"id":"i","type":"h2","text":"T"},{"id":"j","type":"block","ref":"t"}]},{"blocks":[{"id":"k","type":"block","ref":"g"}]}]}"#;
        Doc::new(prepare_blocks(vec![b("a", "paragraph", "a", 0), b("l", columns::LIST, text, 0), b("t", "table", "", 1), b("f", "paragraph", "f", 1), b("g", "divider", "", 1), b("z", "paragraph", "z", 0)]), None)
    }

    fn at(d: &Doc, id: &str) -> usize {
        d.blocks.iter().position(|b| b.id == id).unwrap()
    }

    fn list(d: &Doc) -> Vec<String> {
        columns::refs(&d.blocks[at(d, "l")].source)
    }

    fn undone(d: &mut Doc) {
        let was: Vec<String> = doc().blocks.iter().map(|b| b.id.clone()).collect();
        d.undo().unwrap();
        assert_eq!(d.blocks.iter().map(|b| b.id.clone()).collect::<Vec<_>>(), was);
        assert_eq!(list(d), ["t", "g"]);
    }

    #[test]
    fn deleting_a_block_leaves_its_column_right() {
        let mut d = doc();
        d.delete_roots(&[at(&d, "t")], 1).unwrap();
        assert_eq!(list(&d), ["f", "g"], "what was written after it takes its place");
        undone(&mut d);
        d.delete_roots(&[at(&d, "g")], 2).unwrap();
        assert_eq!(list(&d), ["t"]);
        let v: serde_json::Value = serde_json::from_str(&d.blocks[1].source).unwrap();
        assert_eq!(v["columns"][1]["blocks"][0]["type"], "paragraph", "there is always somewhere to write");
        undone(&mut d);
        d.delete_roots(&[1], 3).unwrap();
        assert_eq!(d.blocks.len(), 2, "the columns go with what they hold");
        undone(&mut d);
    }

    #[test]
    fn blocks_go_in_and_out() {
        let mut d = doc();
        let l = d.blocks[1].uid;
        d.move_into(&[at(&d, "a")], Into { list: l, col: 1, at: 0 }, 1).unwrap();
        assert_eq!(list(&d), ["t", "a", "g"]);
        assert_eq!(d.blocks[at(&d, "a")].depth, 1);
        undone(&mut d);
        // Within: the table goes to the other column and the paragraph after it stays.
        d.move_into(&[at(&d, "t")], Into { list: l, col: 1, at: 1 }, 2).unwrap();
        assert_eq!(list(&d), ["f", "g", "t"]);
        assert!(!d.same_place(at(&d, "f"), at(&d, "t")));
        undone(&mut d);
        d.move_subtree(at(&d, "g"), 6, 0, 3).unwrap();
        assert_eq!((list(&d), d.blocks.last().unwrap().id.as_str()), (vec!["t".to_string()], "g"));
        undone(&mut d);
        assert!(d.move_into(&[1], Into { list: l, col: 0, at: 0 }, 4).is_none(), "not into itself");
        let p = d.new_block(Kind::Paragraph, 0, "nuevo".into());
        let id = p.id.clone();
        d.insert_into(Into { list: l, col: 0, at: 1 }, vec![p], None, 5).unwrap();
        assert_eq!(list(&d), [id, "t".into(), "g".into()]);
        undone(&mut d);
    }

    #[test]
    fn a_column_removed_takes_its_blocks() {
        let mut d = doc();
        let text = r#"{"v":2,"columns":[{"blocks":[{"id":"k","type":"block","ref":"g"}]},{"blocks":[]}]}"#;
        d.write_columns(1, text, 1).unwrap();
        assert_eq!(d.blocks.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["a", "l", "g", "z"]);
        undone(&mut d);
    }

    #[test]
    fn tab_does_not_change_the_column() {
        let mut d = doc();
        assert!(d.indent(at(&d, "z"), 1, 0..0, 1).is_none(), "not into the columns above");
        assert!(d.indent(at(&d, "f"), -1, 0..0, 1).is_none(), "nor out of them");
        assert!(d.indent(at(&d, "f"), 1, 0..0, 1).is_some());
    }

    #[test]
    fn copies_point_at_their_own() {
        let mut d = doc();
        let (_, r) = d.duplicate_blocks(&[1], 0..0, 1).map(|e| (e.0, 5..9)).unwrap();
        let got = columns::refs(&d.blocks[r.start].source);
        assert_eq!(got, [d.blocks[r.start + 1].id.clone(), d.blocks[r.start + 3].id.clone()]);
        assert!(got[0] != "t");
        let whole = d.whole_columns(1).unwrap();
        assert!(whole.text.contains("\"type\":\"table\"") && !whole.text.contains("\"ref\""));
    }
}
