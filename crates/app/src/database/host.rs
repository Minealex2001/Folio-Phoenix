//! The page side of the `database` block: one [`DatabaseView`] per block, kept in step with the
//! document; every change the view asks for is written into the block's text as ONE undo step
//! (the page's own Ctrl+Z takes it back), and the full-screen mode grows out of the block.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{AppContext, Bounds, Context, Entity, Pixels, Subscription, Window};

use super::view::{DatabaseView, DbEvent};
use crate::page::PageView;

/// State of the database blocks of a page (one field of `PageExt`).
pub struct DbState {
    pub views: HashMap<u64, (Entity<DatabaseView>, Subscription)>,
    pub dirty: bool,
    /// The database shown full screen (block uid, where the block was relative to the page area).
    pub full: Option<(u64, Bounds<Pixels>)>,
    pub full_presence: folio_ui::motion::Presence,
    pub page_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// The chart whose options are in the right column.
    pub options: Option<u64>,
    pub options_presence: folio_ui::motion::Presence,
}

impl DbState {
    pub fn new() -> Self {
        Self { views: HashMap::new(), dirty: true, full: None, full_presence: folio_ui::motion::Presence::new(false), page_bounds: Default::default(), options: None, options_presence: folio_ui::motion::Presence::new(false) }
    }
}

impl Default for DbState {
    fn default() -> Self {
        Self::new()
    }
}

impl PageView {
    /// Create, update and drop the database views so they match the page.
    pub(crate) fn refresh_databases(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ext.db.dirty = false;
        let uids: Vec<u64> = self.doc.blocks.iter().filter(|b| super::is_database(b)).map(|b| b.uid).collect();
        self.ext.db.views.retain(|u, _| uids.contains(u));
        for uid in uids {
            let Some(ix) = self.doc.index_of(uid) else { continue };
            let text = self.doc.blocks[ix].source.clone();
            let place = folio_core::database::place_in(&self.doc.blocks[ix].extra).map(str::to_string);
            let title = self.doc.blocks[ix].extra.get(folio_core::database::TITLE).and_then(|t| t.as_str()).unwrap_or_default().to_string();
            let host = super::DbHost {
                writer: self.writer.clone(),
                page_id: self.page_id.clone(),
                block_id: self.doc.blocks[ix].id.clone(),
                group: self.doc.blocks[ix].extra.get(folio_store::SYNC_GROUP).and_then(|g| g.as_str()).map(str::to_string),
                cache_dir: self.ext.cache_dir.clone(),
                remote_auto: self.ext.remote_auto,
            };
            match self.ext.db.views.get(&uid).map(|(e, _)| e.clone()) {
                Some(e) => e.update(cx, |v, cx| {
                    v.set_host(host, cx);
                    v.set_source(&text, place, cx);
                    v.set_title(&title, cx);
                }),
                None => {
                    let e = cx.new(|cx| {
                        let mut v = DatabaseView::new(&text, place, window, cx);
                        v.set_host(host, cx);
                        v.set_title(&title, cx);
                        v.follow_store(cx);
                        v
                    });
                    let sub = cx.subscribe_in(&e, window, move |this, _, ev: &DbEvent, window, cx| this.on_db_event(uid, ev, window, cx));
                    self.ext.db.views.insert(uid, (e, sub));
                }
            }
        }
    }

    fn on_db_event(&mut self, uid: u64, ev: &DbEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            DbEvent::Write(text) => {
                if self.hdr.locked {
                    // a locked page keeps what is stored: the view is put back as the document has it
                    self.locked_notice(cx);
                    cx.notify();
                    return;
                }
                let Some(ix) = self.doc.index_of(uid) else { return };
                if self.doc.blocks[ix].source == *text {
                    return;
                }
                let now = self.now_ms();
                self.doc.history.seal();
                if !self.doc.edit_text(ix, text, 0..0, 0..0, false, now) {
                    return;
                }
                self.doc.history.seal();
                self.doc.blocks[ix].refresh();
                self.remeasure_block(ix);
                self.rows_dirty = true;
                self.content_changed(cx);
            }
            DbEvent::Title(title) => {
                if self.hdr.locked {
                    self.locked_notice(cx);
                    return;
                }
                let Some(ix) = self.doc.index_of(uid) else { return };
                let now = self.now_ms();
                self.doc.history.seal();
                if !self.doc.set_extra(ix, folio_core::database::TITLE, Some(title.trim()).filter(|t| !t.is_empty()).map(|t| t.into()), now) {
                    return;
                }
                self.doc.history.seal();
                self.ext.db.dirty = true;
                self.rows_dirty = true;
                self.content_changed(cx);
            }
            DbEvent::Name(group) => {
                let Some(ix) = self.doc.index_of(uid).filter(|_| !self.hdr.locked) else { return };
                let now = self.now_ms();
                if self.doc.set_extra(ix, folio_store::SYNC_GROUP, Some(group.clone().into()), now) {
                    self.ext.db.dirty = true;
                    self.content_changed(cx);
                }
            }
            DbEvent::Fullscreen(on) => self.set_db_fullscreen(uid, *on, window, cx),
            DbEvent::Options(on) => {
                // (only one at a time)
                if *on && let Some((v, _)) = self.ext.db.options.filter(|o| *o != uid).and_then(|o| self.ext.db.views.get(&o)) {
                    v.clone().update(cx, |v, cx| v.toggle_chart_panel(false, cx));
                }
                if *on || self.ext.db.options == Some(uid) {
                    if *on {
                        self.ext.db.options = Some(uid);
                    }
                    let hold = folio_ui::tokens(cx).motion_base;
                    self.ext.db.options_presence.set(*on, hold, cx);
                }
                cx.notify();
            }
            // (only the views inside of a panel say it, to their panel)
            DbEvent::Row(_) => {}
            DbEvent::OpenPage { page_id, block, new_tab } => self.open_link_target(page_id.clone(), block.clone(), *new_tab, cx),
        }
    }

    pub(crate) fn set_db_fullscreen(&mut self, uid: u64, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.ext.db.views.get(&uid).map(|b| b.0.clone()) else { return };
        let hold = folio_ui::tokens(cx).motion_slow;
        if on {
            let page = self.ext.db.page_bounds.get();
            let root = view.read(cx).root_bounds();
            let from = Bounds::new(root.origin - page.origin, root.size);
            self.ext.db.full = Some((uid, from));
            self.ext.db.full_presence.set(true, hold, cx);
            view.update(cx, |v, cx| {
                v.set_full(true, cx);
                v.focus(window, cx);
            });
        } else {
            self.ext.db.full_presence.set(false, hold, cx);
            window.focus(&self.focus_handle, cx);
        }
    }

    /// The options of a chart, in a column at the right of the page (at the bottom, on a phone).
    pub(crate) fn render_db_options(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        use folio_ui::motion::{Edge, present};
        use gpui::{IntoElement, ParentElement, Styled, InteractiveElement, div, px};
        let uid = self.ext.db.options?;
        if !self.ext.db.options_presence.mounted() {
            self.ext.db.options = None;
            return None;
        }
        let view = self.ext.db.views.get(&uid)?.0.clone();
        let t = folio_ui::tokens(cx).clone();
        let inside = view.update(cx, |v, cx| v.render_chart_panel(window, cx));
        let card = div().id("db-options").size_full().bg(t.surface_raised).border_1().border_color(t.border).rounded(t.radius_lg).shadow(t.shadow_raised()).overflow_hidden().child(inside);
        let edge = if t.phone.is_some() { Edge::Bottom } else { Edge::Right };
        let moving = present(&self.ext.db.options_presence, card, "db-options", &t, edge, px(24.), cx)?;
        let place = div().absolute().child(moving);
        Some(match t.phone {
            Some(_) => place.left(t.space_2).right(t.space_2).bottom(t.space_2).h(gpui::relative(0.62)),
            None => place.top(t.space_2).right(t.space_2).bottom(t.space_2).w(options_width(&t)),
        }.into_any_element())
    }

    /// What the options take from the right of the page, so that the chart is seen while it is set up. Nothing where
    /// they would leave too little: there they go over it.
    pub(crate) fn db_options_room(&self, cx: &gpui::App) -> gpui::Pixels {
        use gpui::px;
        let t = folio_ui::tokens(cx);
        let wide = options_width(t) + t.space_2;
        let page = self.ext.db.page_bounds.get().size.width;
        if self.ext.db.options.is_some() && self.ext.db.options_presence.is_open() && t.phone.is_none() && page - wide > px(560.) { wide } else { px(0.) }
    }

    /// The full-screen database: grows out of the block's place and shrinks back into it.
    pub(crate) fn render_db_full(&mut self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        use gpui::{AnimationExt, InteractiveElement, IntoElement, ParentElement, Styled, canvas, div, px};
        if self.ext.db.views.is_empty() {
            return Vec::new();
        }
        let cell = self.ext.db.page_bounds.clone();
        let probe = canvas(move |b, _, _| cell.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full().into_any_element();
        let mut out = vec![probe];
        let Some((uid, from)) = self.ext.db.full else { return out };
        if !self.ext.db.full_presence.mounted() {
            self.ext.db.full = None;
            if let Some((v, _)) = self.ext.db.views.get(&uid) {
                v.update(cx, |v, cx| v.set_full(false, cx));
            }
            cx.notify();
            return out;
        }
        let Some((view, _)) = self.ext.db.views.get(&uid) else { return out };
        let t = folio_ui::tokens(cx).clone();
        let page = self.ext.db.page_bounds.get();
        let (w, h) = (page.size.width, page.size.height);
        let opening = self.ext.db.full_presence.is_open();
        let id = folio_ui::motion::replay_id("db-full", self.ext.db.full_presence.epoch());
        let still = t.reduce_motion;
        let room = self.db_options_room(cx);
        let panel = div()
            .absolute()
            .bg(t.bg_content)
            .overflow_hidden()
            .occlude()
            .child(view.clone())
            .with_animation(id, folio_ui::motion::anim(&t, if opening { t.motion_slow } else { t.motion_base }, if opening { t.ease_out } else { t.ease_in }), move |e, v| {
                let k = if still { 1. } else if opening { v } else { 1. - v };
                let lerp = |a: f32, b: f32| px(a + (b - a) * k);
                e.left(lerp(f32::from(from.origin.x), 0.))
                    .top(lerp(f32::from(from.origin.y), 0.))
                    .w(lerp(f32::from(from.size.width), f32::from(w - room)))
                    .h(lerp(f32::from(from.size.height), f32::from(h)))
            });
        out.push(div().absolute().top_0().left_0().size_full().child(panel).into_any_element());
        out
    }
}

fn options_width(t: &folio_ui::Tokens) -> gpui::Pixels {
    t.side_panel_width.max(gpui::px(340.))
}
