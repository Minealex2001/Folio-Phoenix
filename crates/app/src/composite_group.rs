//! Turning page blocks into columns and back (the old app's «Agrupar › Como 2 / 3 columnas» on a
//! block selection and «Desagrupar columnas» in the menu of a columns block).
//!
//! The planning is pure ([`group_plan`], [`ungroup_blocks`]); [`PageView`] applies it as one undo
//! step and leaves the result selected.

use folio_i18n::tr;
use folio_core::Block;
use folio_interop::composite::{self, Column, Columns};
use folio_ui::IconName;
use folio_ui::overlays::{MenuItem, MenuSeparator};
use folio_ui::prelude::Menu;
use gpui::{Context, Window};

use crate::model::Kind;
use crate::page::PageView;
use crate::selection::Selection;

/// Split `blocks` (the selected ones, in page order) into `n` columns as the old app does:
/// consecutive runs of `ceil(len / n)` blocks, an empty paragraph in a column left without any.
/// `None` when they cannot go into columns (fewer than `n`, or a kind a column does not hold).
pub fn group_plan(blocks: &[Block], n: usize, fresh: &mut dyn FnMut() -> String) -> Option<Columns> {
    if !(composite::MIN_COLUMNS..=composite::MAX_COLUMNS).contains(&n) || blocks.len() < n {
        return None;
    }
    if !blocks.iter().all(|b| composite::column_kind_ok(&b.kind)) {
        return None;
    }
    let per = blocks.len().div_ceil(n);
    let mut columns = Vec::new();
    for i in 0..n {
        let mut part: Vec<Block> = blocks.iter().skip(i * per).take(per).cloned().collect();
        for b in &mut part {
            b.depth = 0;
            b.extra.remove("syncGroupId");
        }
        if part.is_empty() {
            columns.push(Column::empty(fresh));
        } else {
            columns.push(Column { blocks: part, extra: Default::default() });
        }
    }
    let mut c = Columns { columns, extra: Default::default() };
    composite::dedupe_ids(c.columns.iter_mut().map(|c| &mut c.blocks), fresh);
    Some(c)
}

/// The blocks of a columns block, column after column (the old app's `ungroupColumnsBlock`);
/// empty columns' lone empty paragraph is left out. `None` for text that is not columns.
pub fn ungroup_blocks(source: &str) -> Option<Vec<Block>> {
    let c = Columns::parse(source, &mut String::new)?;
    let blocks: Vec<Block> = c
        .columns
        .into_iter()
        .flat_map(|col| {
            let lone_empty = col.blocks.len() == 1 && col.blocks[0].text.trim().is_empty() && composite::canonical(&col.blocks[0].kind) == "paragraph";
            if lone_empty { Vec::new() } else { col.blocks }
        })
        .collect();
    if blocks.is_empty() { Some(vec![composite::inner_block(String::new(), "paragraph", "")]) } else { Some(blocks) }
}

impl PageView {
    /// The selected blocks as one contiguous range of the page, or `None`.
    fn contiguous_selection(&self) -> Option<std::ops::Range<usize>> {
        let s = self.sel.sel.as_ref()?;
        if !s.is_valid(self.doc.blocks.len()) || !s.is_contiguous(&self.doc.blocks[..]) {
            return None;
        }
        let ranges = s.ranges(&self.doc.blocks[..]);
        Some(ranges.first()?.start..ranges.last()?.end)
    }

    /// Whether the selection can become `n` columns (for the menu).
    fn can_group(&self, n: usize) -> bool {
        let Some(r) = self.contiguous_selection() else { return false };
        let blocks: Vec<Block> = self.doc.blocks[r].iter().map(|b| b.to_core()).collect();
        group_plan(&blocks, n, &mut String::new).is_some()
    }

    /// The selected blocks become a columns block in their place (one undo step), selected.
    pub(crate) fn group_into_columns(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.contiguous_selection() else { return };
        let blocks: Vec<Block> = self.doc.blocks[r.clone()].iter().map(|b| b.to_core()).collect();
        let Some(cols) = group_plan(&blocks, n, &mut || composite::new_inner_id("col")) else { return };
        let depth = self.doc.blocks[r.start].depth;
        let block = Block { id: String::new(), kind: composite::COLUMNS.into(), text: cols.encode(), depth, checked: None, extra: Default::default() };
        if self.editing.is_some() {
            self.end_editing(None, cx);
        }
        let old = self.visible_uids();
        let now = self.now_ms();
        self.doc.history.seal();
        let Some((_, range)) = self.doc.insert_copies(r.start, r.len(), &[block], depth, now) else { return };
        self.doc.history.seal();
        self.sync_rows(&old);
        self.content_changed(cx);
        self.refresh_composites(window, cx);
        self.apply_selection(Selection::single(range.start), true, window, cx);
    }

    /// Columns block `uid` becomes its blocks, column after column (one undo step), selected.
    pub(crate) fn ungroup_columns(&mut self, uid: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.index_of(uid) else { return };
        if !matches!(&self.doc.blocks[ix].kind, Kind::Other(n) if &**n == composite::COLUMNS) {
            return;
        }
        let Some(blocks) = ungroup_blocks(&self.doc.blocks[ix].source) else { return };
        let depth = self.doc.blocks[ix].depth;
        if self.editing.is_some() {
            self.end_editing(None, cx);
        }
        let old = self.visible_uids();
        let now = self.now_ms();
        self.doc.history.seal();
        let Some((_, range)) = self.doc.insert_copies(ix, 1, &blocks, depth, now) else { return };
        self.doc.history.seal();
        self.sync_rows(&old);
        self.content_changed(cx);
        self.refresh_composites(window, cx);
        let sel = Selection::between(&self.doc.blocks[..], range.start, range.end - 1);
        self.apply_selection(sel, true, window, cx);
    }

    /// Entries of the block menu (`page_ext.rs`, `MenuKind::Block`): «Agrupar en 2 / 3 columnas»
    /// on a selection of two or more blocks, «Desagrupar columnas» on a columns block.
    pub(crate) fn composite_menu_entries(&self, mut menu: Menu, uid: u64, group: bool, cx: &mut Context<Self>) -> Menu {
        let is_columns = self.doc.index_of(uid).is_some_and(|ix| matches!(&self.doc.blocks[ix].kind, Kind::Other(n) if &**n == composite::COLUMNS));
        if group && self.sel_block_count() >= 2 && self.contiguous_selection().is_some() {
            menu = menu.entry(MenuSeparator);
            for n in [2usize, 3] {
                let ok = self.can_group(n);
                menu = menu.entry(
                    MenuItem::new(tr!("editor-blocks-group-columns", n = n as i64)).icon(IconName::PanelLeft).disabled(!ok).on_click(cx.listener(move |this, _, window, cx| {
                        this.close_block_menu(cx);
                        this.group_into_columns(n, window, cx);
                    })),
                );
            }
        } else if !group && is_columns {
            menu = menu.entry(MenuSeparator).entry(MenuItem::new(tr!("editor-blocks-ungroup-columns")).icon(IconName::List).on_click(cx.listener(move |this, _, window, cx| {
                this.close_block_menu(cx);
                this.ungroup_columns(uid, window, cx);
            })));
        }
        menu
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(kind: &str, text: &str) -> Block {
        Block { id: format!("id-{text}"), kind: kind.into(), text: text.into(), depth: 1, checked: None, extra: Default::default() }
    }

    fn ids() -> impl FnMut() -> String {
        let mut n = 0;
        move || {
            n += 1;
            format!("new{n}")
        }
    }

    #[test]
    fn selection_splits_into_runs_like_the_old_app() {
        let sel = [b("h2", "a"), b("paragraph", "b"), b("bullet", "c"), b("todo", "d"), b("quote", "e")];
        let c = group_plan(&sel, 2, &mut ids()).unwrap();
        let texts: Vec<Vec<&str>> = c.columns.iter().map(|c| c.blocks.iter().map(|b| b.text.as_str()).collect()).collect();
        assert_eq!(texts, [vec!["a", "b", "c"], vec!["d", "e"]]);
        assert!(c.columns.iter().flat_map(|c| &c.blocks).all(|b| b.depth == 0));
        // four blocks in three columns: 2 + 2 + an empty column
        let c = group_plan(&sel[..4], 3, &mut ids()).unwrap();
        assert_eq!(c.columns.iter().map(|c| c.blocks.len()).collect::<Vec<_>>(), [2, 2, 1]);
        assert_eq!(c.columns[2].blocks[0].text, "");
        assert!(group_plan(&sel[..2], 3, &mut ids()).is_none(), "fewer blocks than columns");
        assert!(group_plan(&[b("paragraph", "x"), b("image", "y")], 2, &mut ids()).is_none(), "a picture does not go in a column");
    }

    #[test]
    fn ungrouping_gives_the_blocks_back_in_order() {
        let sel = [b("h2", "a"), b("paragraph", "b"), b("bullet", "c")];
        let c = group_plan(&sel, 3, &mut ids()).unwrap();
        let back = ungroup_blocks(&c.encode()).unwrap();
        assert_eq!(back.iter().map(|b| (b.kind.as_str(), b.text.as_str())).collect::<Vec<_>>(), [("h2", "a"), ("paragraph", "b"), ("bullet", "c")]);
        let empty = composite::Columns::empty(&mut ids()).encode();
        assert_eq!(ungroup_blocks(&empty).unwrap().len(), 1, "an empty columns block leaves one paragraph");
        assert!(ungroup_blocks("no").is_none());
    }
}
