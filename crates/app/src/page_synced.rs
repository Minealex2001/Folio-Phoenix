//! Synced blocks (mockup `crates/ui/mockup/terminar/`): the same content on several pages. The store writes what is
//! written in one of them in the rest (`folio_store::synced`); here they are made, copied, told apart and unlinked.

use std::cell::Cell;
use std::collections::HashMap;

use folio_i18n::tr;
use folio_store::SYNC_GROUP;
use folio_ui::prelude::*;
use folio_ui::{Tokens, tap};
use gpui::prelude::*;
use gpui::{Context, Div, SharedString, WeakEntity, div, px};

use crate::model::{DocBlock, Kind};
use crate::page::{PageEvent, PageView};

/// The group a block is in.
pub fn group(b: &DocBlock) -> Option<&str> {
    b.extra.get(SYNC_GROUP).and_then(|v| v.as_str()).filter(|s| !s.is_empty())
}

/// Whether its content can be the same in two places: not what is one of a kind (a task, a meeting) nor what holds
/// other blocks or a document of its own.
pub fn can(b: &DocBlock) -> bool {
    match &b.kind {
        Kind::Other(n) => matches!(&**n, "equation" | "mermaid" | "bookmark" | "file" | "audio" | "video" | "embed"),
        _ => true,
    }
}

/// How many pages have each group, as far as it is known (`None`: being asked).
#[derive(Default)]
pub struct Counts(HashMap<String, Option<usize>>, Cell<bool>);

impl Counts {
    /// A synced block was drawn whose pages are not counted.
    pub fn wanted(&self) -> bool {
        self.1.get()
    }
}

impl PageView {
    /// `/sincronizado` and «Sincronizar bloque»: the block is one of a group from now on, and copied to be pasted elsewhere.
    pub(crate) fn sync_block(&mut self, uid: u64, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.index_of(uid).filter(|&ix| can(&self.doc.blocks[ix])) else { return };
        if group(&self.doc.blocks[ix]).is_none() {
            let g = serde_json::Value::from(folio_store::new_sync_group());
            if self.structural_quiet(cx, |doc, now| doc.set_extra(ix, SYNC_GROUP, Some(g), now).then_some(())).is_none() {
                return;
            }
        }
        self.copy_synced(uid, cx);
    }

    /// The block goes to the clipboard: pasted in Folio, it is another of the group.
    pub(crate) fn copy_synced(&mut self, uid: u64, cx: &mut Context<Self>) {
        let (Some(ix), Some(page)) = (self.doc.index_of(uid), self.page_id().map(str::to_string)) else { return };
        let b = &self.doc.blocks[ix];
        let mut text = crate::selection::to_markdown(&[b]);
        if text.trim().is_empty() {
            text = crate::deep_link::outside(&page, Some(&b.id));
        }
        crate::selection::copy_synced_block(b.to_core(), text, cx);
        cx.emit(PageEvent::Notice { message: tr!("editor-synced-copied"), error: false, open: None });
    }

    /// «Desvincular»: it keeps what it says, and the others no longer follow it.
    pub(crate) fn unsync_block(&mut self, uid: u64, cx: &mut Context<Self>) {
        let Some(ix) = self.doc.index_of(uid) else { return };
        if self.structural_quiet(cx, |doc, now| doc.set_extra(ix, SYNC_GROUP, None, now).then_some(())).is_some() {
            self.synced_changed();
        }
    }

    /// Ask again how many pages each group is in.
    pub(crate) fn synced_changed(&mut self) {
        self.ext.synced = Default::default();
    }

    /// Ask for the groups of this page that are not counted yet.
    pub(crate) fn synced_count(&mut self, cx: &mut Context<Self>) {
        self.ext.synced.1.set(false);
        let Some(w) = self.writer.clone() else { return };
        let new: Vec<String> = self.doc.blocks.iter().filter_map(group).filter(|g| !self.ext.synced.0.contains_key(*g)).map(str::to_string).collect();
        if new.is_empty() {
            return;
        }
        self.ext.synced.0.extend(new.iter().map(|g| (g.clone(), None)));
        // (through the writer: after what was written here)
        let rx = w.run_job("synced blocks: count", move |s| new.into_iter().map(|g| Ok((s.synced_pages(&g)?, g))).collect::<anyhow::Result<Vec<_>>>());
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(web_time::Duration::from_secs(20)) }).await;
            this.update(cx, |p, cx| {
                if let Ok(Ok(found)) = r {
                    p.ext.synced.0.extend(found.into_iter().map(|(n, g)| (g, Some(n))));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The line at the left of a synced block and, over it while it is pointed at or written in, what it is.
    pub(crate) fn synced_marks(&self, row: Div, b: &DocBlock, hover: &SharedString, weak: &WeakEntity<Self>, pad: gpui::Pixels, t: &Tokens) -> Div {
        let Some(g) = group(b) else { return row };
        let uid = b.uid;
        let editing = self.editing == Some(uid);
        let button = |id: &'static str, label: String, f: fn(&mut Self, u64, &mut Context<Self>)| {
            let (w, c) = (weak.clone(), t.surface_hover);
            tap((id, uid as usize)).px(t.space_1_5).py(px(1.)).rounded(t.radius_sm).cursor_pointer().hover(move |s| s.bg(c)).child(label).on_click(move |_, _, cx| {
                w.update(cx, |p, cx| f(p, uid, cx)).ok();
            })
        };
        if !self.ext.synced.0.contains_key(g) {
            self.ext.synced.1.set(true);
        }
        let pages = self.ext.synced.0.get(g).copied().flatten().filter(|n| *n > 1);
        let bar = div()
            .absolute()
            .right(pad)
            // (not over the words being written, nor over the views of a table)
            .top(if editing || matches!(&b.kind, crate::model::Kind::Other(k) if &**k == "database") { px(-24.) } else { px(0.) })
            .flex()
            .items_center()
            .gap(t.space_0_5)
            .px(t.space_1)
            .py(px(1.))
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.border)
            .bg(t.surface_raised)
            .text_size(t.text_xs)
            .text_color(t.text_secondary)
            .whitespace_nowrap()
            .when(!editing, |d| d.invisible().group_hover(hover.clone(), |s| s.visible()))
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(pages.map(|n| div().px(t.space_1).text_color(t.accent_text).child(tr!("editor-synced-pages", count = n))))
            .child(button("synced-copy", tr!("common-copy"), Self::copy_synced))
            .when(!self.hdr.locked, |d| d.child(button("synced-unlink", tr!("editor-synced-unlink"), Self::unsync_block)));
        row.child(div().absolute().left(pad - px(12.)).top(px(2.)).bottom(px(2.)).w(px(2.)).rounded(px(1.)).bg(t.accent)).child(bar)
    }

    pub(crate) fn synced_menu(&self, mut menu: folio_ui::overlays::Menu, uid: u64, cx: &mut Context<Self>) -> folio_ui::overlays::Menu {
        use folio_ui::overlays::MenuItem;
        let Some(ix) = self.doc.index_of(uid) else { return menu };
        let mut add = |label: String, icon: IconName, f: fn(&mut Self, u64, &mut Context<Self>)| -> AnyMenu {
            MenuItem::new(label).icon(icon).on_click(cx.listener(move |this, _, _, cx| {
                this.close_block_menu(cx);
                f(this, uid, cx);
            }))
        };
        if group(&self.doc.blocks[ix]).is_some() {
            menu = menu.entry(add(tr!("editor-synced-copy"), IconName::Layers, Self::copy_synced)).entry(add(tr!("editor-synced-unlink"), IconName::X, Self::unsync_block));
        } else if can(&self.doc.blocks[ix]) {
            menu = menu.entry(add(tr!("editor-synced-make"), IconName::Layers, Self::sync_block));
        }
        menu
    }
}

type AnyMenu = folio_ui::overlays::MenuItem;
