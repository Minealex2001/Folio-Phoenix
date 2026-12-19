//! The `drive` blocks of a page: one `DriveView` per block, kept in step with the document, the
//! changes it asks for written back as ONE undo step, and the full-screen mode (the view grows
//! out of the block's place, like the Kanban board).

use std::collections::HashMap;

use gpui::{AppContext, Context, Entity, Subscription, Window};

use crate::drive_view::{DriveEvent, DriveHost, DriveView};
use crate::model::{DocBlock, Kind};
use crate::page::PageView;

/// State of the drive blocks of one page (a field of `KindsState`).
pub struct DriveState {
    pub views: HashMap<u64, (Entity<DriveView>, Subscription)>,
    /// The view shown full screen (block uid, where the block was relative to the page area).
    pub full: Option<(u64, gpui::Bounds<gpui::Pixels>)>,
    pub full_presence: folio_ui::motion::Presence,
    /// The page area (window coordinates), captured while a drive exists.
    pub page_bounds: std::rc::Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>>,
}

impl DriveState {
    pub fn new() -> Self {
        Self { views: HashMap::new(), full: None, full_presence: folio_ui::motion::Presence::new(false), page_bounds: Default::default() }
    }
}

pub fn is_drive(b: &DocBlock) -> bool {
    matches!(&b.kind, Kind::Other(n) if &**n == "drive")
}

impl PageView {
    fn drive_host(&self, block_id: &str) -> DriveHost {
        DriveHost {
            writer: self.writer.clone(),
            page_id: self.page_id.clone(),
            block_id: block_id.to_string(),
            cache_dir: self.ext.cache_dir.clone(),
            page_title: self.title.to_string(),
        }
    }

    /// Create, update and drop the drive entities so they match the page.
    pub(crate) fn refresh_drives(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let blocks: Vec<(u64, String, String)> = self.doc.blocks.iter().filter(|b| is_drive(b)).map(|b| (b.uid, b.id.clone(), b.source.clone())).collect();
        self.ext.k.drive.views.retain(|u, _| blocks.iter().any(|b| b.0 == *u));
        for (uid, id, text) in blocks {
            let host = self.drive_host(&id);
            match self.ext.k.drive.views.get(&uid).map(|(e, _)| e.clone()) {
                Some(e) => e.update(cx, |v, cx| {
                    v.set_host(host);
                    v.set_source(&text, cx);
                }),
                None => {
                    let e = cx.new(|cx| DriveView::new(host, &text, window, cx));
                    let sub = cx.subscribe_in(&e, window, move |this, _, ev: &DriveEvent, window, cx| this.on_drive_event(uid, ev, window, cx));
                    self.ext.k.drive.views.insert(uid, (e, sub));
                }
            }
        }
    }

    fn on_drive_event(&mut self, uid: u64, ev: &DriveEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            DriveEvent::Changed(text) => {
                let Some(ix) = self.doc.index_of(uid) else { return };
                let now = self.now_ms();
                self.doc.history.seal();
                if self.doc.edit_text(ix, text, 0..0, 0..0, false, now) {
                    self.doc.history.seal();
                    self.doc.blocks[ix].refresh();
                    self.remeasure_block(ix);
                    self.rows_dirty = true;
                    self.content_changed(cx);
                }
            }
            DriveEvent::Fullscreen(on) => self.set_drive_fullscreen(uid, *on, window, cx),
        }
    }

    /// Expand the drive to the whole page area (`on`), or bring it back to its place.
    pub(crate) fn set_drive_fullscreen(&mut self, uid: u64, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.ext.k.drive.views.get(&uid).map(|b| b.0.clone()) else { return };
        let hold = folio_ui::tokens(cx).motion_slow;
        if on {
            let page = self.ext.k.drive.page_bounds.get();
            let root = view.read(cx).root_bounds();
            let from = gpui::Bounds::new(root.origin - page.origin, root.size);
            self.ext.k.drive.full = Some((uid, from));
            self.ext.k.drive.full_presence.set(true, hold, cx);
            view.update(cx, |v, cx| {
                v.set_full(true, cx);
                window.focus(&v.focus, cx);
            });
        } else {
            self.ext.k.drive.full_presence.set(false, hold, cx);
            window.focus(&self.focus_handle, cx);
        }
    }

    /// The full-screen drive: grows out of the block's place and shrinks back into it.
    pub(crate) fn render_drive_full(&mut self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        use gpui::{AnimationExt, IntoElement, ParentElement, Styled, canvas, div, px};
        if self.ext.k.drive.views.is_empty() {
            return Vec::new();
        }
        let cell = self.ext.k.drive.page_bounds.clone();
        let probe = canvas(move |b, _, _| cell.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full().into_any_element();
        let mut out = vec![probe];
        let Some((uid, from)) = self.ext.k.drive.full else { return out };
        if !self.ext.k.drive.full_presence.mounted() {
            // Gone: the block gets its view back.
            self.ext.k.drive.full = None;
            if let Some((v, _)) = self.ext.k.drive.views.get(&uid) {
                v.update(cx, |v, cx| v.set_full(false, cx));
            }
            cx.notify();
            return out;
        }
        let Some((view, _)) = self.ext.k.drive.views.get(&uid) else { return out };
        let t = folio_ui::tokens(cx).clone();
        let page = self.ext.k.drive.page_bounds.get();
        let (w, h) = (page.size.width, page.size.height);
        let opening = self.ext.k.drive.full_presence.is_open();
        let id = folio_ui::motion::replay_id("dv-full", self.ext.k.drive.full_presence.epoch());
        let still = t.reduce_motion;
        let panel = div()
            .absolute()
            .bg(t.bg_content)
            .overflow_hidden()
            .child(view.clone())
            .with_animation(id, folio_ui::motion::anim(&t, if opening { t.motion_slow } else { t.motion_base }, if opening { t.ease_out } else { t.ease_in }), move |e, v| {
                let k = if still { 1. } else if opening { v } else { 1. - v };
                let lerp = |a: f32, b: f32| px(a + (b - a) * k);
                e.left(lerp(f32::from(from.origin.x), 0.))
                    .top(lerp(f32::from(from.origin.y), 0.))
                    .w(lerp(f32::from(from.size.width), f32::from(w)))
                    .h(lerp(f32::from(from.size.height), f32::from(h)))
            });
        out.push(div().absolute().top_0().left_0().size_full().child(panel).into_any_element());
        out
    }
}
