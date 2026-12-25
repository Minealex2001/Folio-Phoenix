//! The `canvas` blocks of a page: one [`CanvasView`] per block (by uid), kept in step with the
//! document. Every change the canvas commits is written back into the block's text as ONE page
//! undo step (the writer then coalesces it to disk). Full screen grows out of the block like the
//! Kanban board and shrinks back into it.

use folio_i18n::tr;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use gpui::{AnimationExt, AppContext, Context, Entity, PathPromptOptions, Subscription, Window};

use crate::attach::{self, Incoming};
use crate::canvas_view::{CanvasEvent, CanvasView};
use crate::model::{DocBlock, Kind};
use crate::page::PageView;
use crate::page_ext::{ImgState, image_key};

pub fn is_canvas(b: &DocBlock) -> bool {
    matches!(&b.kind, Kind::Other(n) if &**n == "canvas")
}

/// The page's canvases (a field of `KindsState`).
#[derive(Default)]
pub struct CanvasState {
    pub views: HashMap<u64, (Entity<CanvasView>, Subscription)>,
    /// The canvas shown full screen (block uid, where the block was relative to the page area).
    pub full: Option<(u64, gpui::Bounds<gpui::Pixels>)>,
    pub presence: Option<folio_ui::motion::Presence>,
    /// The page area (window coordinates), captured while a canvas exists.
    pub page_bounds: std::rc::Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>>,
}

impl CanvasState {
    fn presence(&mut self) -> &mut folio_ui::motion::Presence {
        self.presence.get_or_insert_with(|| folio_ui::motion::Presence::new(false))
    }
}

/// The canvas entity of block `uid` and whether it is shown full screen (for the row).
pub fn row(page: &PageView, uid: u64) -> Option<(Entity<CanvasView>, bool)> {
    let s = &page.ext.k.cv;
    s.views.get(&uid).map(|(e, _)| (e.clone(), s.full.is_some_and(|f| f.0 == uid)))
}

impl PageView {
    /// Create, update and drop the canvas entities so they match the page.
    pub(crate) fn refresh_canvases(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let uids: Vec<u64> = self.doc.blocks.iter().filter(|b| is_canvas(b)).map(|b| b.uid).collect();
        self.ext.k.cv.views.retain(|u, _| uids.contains(u));
        if self.ext.k.cv.full.is_some_and(|f| !uids.contains(&f.0)) {
            self.ext.k.cv.full = None;
            self.ext.k.cv.presence = None;
        }
        let mut loads = Vec::new();
        for uid in uids {
            let Some(ix) = self.doc.index_of(uid) else { continue };
            let text = self.doc.blocks[ix].source.clone();
            let locked = self.hdr.locked;
            let view = match self.ext.k.cv.views.get(&uid) {
                Some((e, _)) => {
                    let e = e.clone();
                    e.update(cx, |v, cx| v.set_source(&text, cx));
                    e
                }
                None => {
                    let e = cx.new(|cx| CanvasView::new(&text, cx));
                    let sub = cx.subscribe_in(&e, window, move |this, _, ev: &CanvasEvent, window, cx| this.on_canvas_event(uid, ev, window, cx));
                    self.ext.k.cv.views.insert(uid, (e.clone(), sub));
                    e
                }
            };
            view.update(cx, |v, _| v.locked = locked);
            // The pictures of its image nodes, from the page's picture cache.
            let urls = view.read(cx).image_urls();
            let mut images = HashMap::new();
            for url in urls {
                let src = crate::image::resolve(&url, &serde_json::Map::new()).source;
                let Some(key) = image_key(&src) else { continue };
                let state = self.ext.images.borrow().get(&key).cloned();
                match state {
                    Some(ImgState::Ready { image, .. }) => {
                        images.insert(url, image);
                    }
                    Some(_) => {}
                    None => {
                        if matches!(src, crate::image::Source::Remote(_)) && !self.remote_ok(&url) {
                            continue;
                        }
                        self.ext.images.borrow_mut().insert(key.clone(), ImgState::Loading);
                        loads.push((key, src));
                    }
                }
            }
            view.update(cx, |v, cx| v.set_images(images, cx));
        }
        self.canvas_context(cx);
        if !loads.is_empty() {
            self.start_image_loads(loads, cx);
        }
    }

    /// The notebook around the canvases (its store and list of pages), for page cards and the
    /// page picker. Again whenever the list of pages changes (renames, new pages).
    pub(crate) fn canvas_context(&mut self, cx: &mut Context<Self>) {
        let (writer, dir, host) = (self.writer.clone(), self.ext.dir.clone(), self.page_id.clone());
        for (v, _) in self.ext.k.cv.views.values() {
            let (writer, dir, host) = (writer.clone(), dir.clone(), host.clone());
            v.update(cx, |v, cx| v.set_context(writer, dir, host, cx));
        }
    }

    /// The page is about to show another page: what a canvas still holds goes into this one's
    /// document first, then every canvas is dropped (uids are only unique within a page).
    pub(crate) fn flush_canvases(&mut self, cx: &mut Context<Self>) {
        let views: Vec<(u64, Entity<CanvasView>)> = self.ext.k.cv.views.iter().map(|(u, (e, _))| (*u, e.clone())).collect();
        for (uid, e) in views {
            if let Some(text) = e.update(cx, |v, cx| v.flush(cx))
                && let Some(ix) = self.doc.index_of(uid)
            {
                self.write_canvas_source(ix, &text, cx);
            }
        }
        let s = &mut self.ext.k.cv;
        s.views.clear();
        s.full = None;
        s.presence = None;
    }

    fn write_canvas_source(&mut self, ix: usize, new: &str, cx: &mut Context<Self>) -> bool {
        let now = self.now_ms();
        self.doc.history.seal();
        if !self.doc.edit_text(ix, new, 0..0, 0..0, false, now) {
            return false;
        }
        self.doc.history.seal();
        self.doc.blocks[ix].refresh();
        self.remeasure_block(ix);
        self.rows_dirty = true;
        self.content_changed(cx);
        true
    }

    fn on_canvas_event(&mut self, uid: u64, ev: &CanvasEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            CanvasEvent::Changed(text) => {
                if self.hdr.locked {
                    // a locked page keeps what is stored: the view is put back as the document has it
                    self.locked_notice(cx);
                    cx.notify();
                    return;
                }
                if let Some(ix) = self.doc.index_of(uid).filter(|&i| is_canvas(&self.doc.blocks[i])) {
                    self.write_canvas_source(ix, text, cx);
                }
            }
            CanvasEvent::Fullscreen(on) => self.set_canvas_fullscreen(uid, *on, window, cx),
            CanvasEvent::PickFile(at) => self.pick_canvas_image(uid, *at, window, cx),
            CanvasEvent::OpenPage(id) => {
                if self.ext.k.cv.full.is_some() {
                    self.set_canvas_fullscreen(uid, false, window, cx);
                }
                // A page id, or a whole `folio://open/<id>#<block>` address from a card's link.
                let (page, block) = crate::mention::target_of(id).unwrap_or_else(|| (id.clone(), None));
                self.open_link_target(page, block, false, cx);
            }
            CanvasEvent::PageCreated(id) => {
                cx.emit(crate::page::PageEvent::PageCreated);
                if self.ext.k.cv.full.is_some() {
                    self.set_canvas_fullscreen(uid, false, window, cx);
                }
                cx.emit(crate::page::PageEvent::OpenPage { page_id: id.clone() });
            }
            CanvasEvent::OpenFile { url, name } => self.open_canvas_file(url, name, cx),
            CanvasEvent::AllowRemote(url) => {
                // The user made this card: its picture loads like one they asked for (this session).
                self.ext.remote_allowed.insert(url.clone());
                self.refresh_canvases(window, cx);
            }
            CanvasEvent::PasteImage { bytes, at } => self.add_canvas_picture(uid, Incoming::Bytes { bytes: bytes.clone(), name: None }, *at, window, cx),
            CanvasEvent::UsesImages(urls) => self.record_canvas_images(uid, urls),
        }
    }

    /// Expand the canvas to the whole page area (`on`), or bring it back to its place.
    pub(crate) fn set_canvas_fullscreen(&mut self, uid: u64, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.ext.k.cv.views.get(&uid).map(|v| v.0.clone()) else { return };
        let hold = folio_ui::tokens(cx).motion_slow;
        if on {
            if self.ext.k.cv.full.is_some_and(|f| f.0 != uid) {
                return;
            }
            let page = self.ext.k.cv.page_bounds.get();
            let root = view.read(cx).root.get();
            let from = gpui::Bounds::new(root.origin - page.origin, root.size);
            self.editing = None;
            self.ext.k.cv.full = Some((uid, from));
            self.ext.k.cv.presence().set(true, hold, cx);
            view.update(cx, |v, cx| {
                v.set_full(true, cx);
                window.focus(&v.focus, cx);
            });
        } else {
            self.ext.k.cv.presence().set(false, hold, cx);
            window.focus(&self.focus_handle, cx);
        }
        cx.notify();
    }

    /// A file card's attachment, opened with the system's app (a decrypted copy, as file blocks do).
    fn open_canvas_file(&mut self, url: &str, name: &str, cx: &mut Context<Self>) {
        let src = crate::image::resolve(url, &serde_json::Map::new()).source;
        let Some(writer) = self.writer.clone() else { return };
        let dir = crate::kinds::open_dir(self.ext.cache_dir.as_deref());
        let name = name.to_string();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_spawn(async move {
                    attach::purge_temp(&dir, crate::kinds::TEMP_MAX_AGE);
                    let hash = attach::on_writer(&writer, {
                        let src = src.clone();
                        move |s| attach::resolve_hash(s, &src)
                    })
                    .map_err(|e| format!("{e:#}"))?;
                    let dest = dir.join(&hash[..16.min(hash.len())]).join(attach::safe_name(&name));
                    attach::on_writer(&writer, move |s| attach::export_to(s, &src, &dest).map(|_| dest)).map_err(|e| format!("{e:#}"))
                })
                .await;
            cx.update(|cx| match result {
                Ok(path) => crate::kinds::open_path(cx, &path),
                Err(e) => crate::diag::warn("canvas: could not open the file of a file card", &[("error", crate::diag::text(&e))]),
            });
        })
        .detach();
    }

    /// «Archivo»: choose a file (native dialog; in debug builds `FOLIO_DEBUG_PICK_FILE` names one),
    /// store it as an attachment of the page and put it on the canvas at `at`: a picture as an image
    /// node, anything else (PDF, audio, video…) as a file card.
    fn pick_canvas_image(&mut self, uid: u64, at: (f64, f64), window: &mut Window, cx: &mut Context<Self>) {
        let forced = if cfg!(debug_assertions) { std::env::var_os("FOLIO_DEBUG_PICK_FILE").map(PathBuf::from) } else { None };
        let ask = forced.is_none().then(|| crate::picker::paths(cx, PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(folio_i18n::tr!("views-canvas-pick-file").into()) }));
        cx.spawn_in(window, async move |this, cx| {
            let path = match (forced, ask) {
                (Some(p), _) => Some(p),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten().and_then(|v| v.into_iter().next()),
                _ => None,
            };
            let Some(path) = path else { return };
            this.update_in(cx, |p, window, cx| p.add_canvas_image(uid, path, at, window, cx)).ok();
        })
        .detach();
    }

    /// Image nodes pasted from another block: record that this block uses their pictures too, so
    /// they stay in the notebook while it does.
    fn record_canvas_images(&mut self, uid: u64, urls: &[String]) {
        let (Some(writer), Some(page)) = (self.writer.clone(), self.page_id.clone()) else { return };
        let Some(block) = self.doc.index_of(uid).map(|i| self.doc.blocks[i].id.clone()) else { return };
        for url in urls {
            match crate::image::resolve(url, &serde_json::Map::new()).source {
                crate::image::Source::Attachment(h) => attach::record_ref(&writer, h, page.clone(), block.clone()),
                src @ crate::image::Source::V1Path(_) => {
                    let (page, block) = (page.clone(), block.clone());
                    let _ = writer.run_job_now("attachment-ref", move |s| {
                        let h = attach::resolve_hash(s, &src)?;
                        s.add_attachment_ref(&h, &page, &block).map(|_| ())
                    });
                }
                _ => {}
            }
        }
    }

    fn add_canvas_image(&mut self, uid: u64, path: PathBuf, at: (f64, f64), window: &mut Window, cx: &mut Context<Self>) {
        if crate::image::is_image_name(path.file_name().and_then(|n| n.to_str()).unwrap_or("")) {
            self.add_canvas_picture(uid, Incoming::File(path), at, window, cx);
            return;
        }
        let (Some(writer), Some(page)) = (self.writer.clone(), self.page_id.clone()) else { return };
        let Some(block) = self.doc.index_of(uid).map(|i| self.doc.blocks[i].id.clone()) else { return };
        cx.spawn_in(window, async move |this, cx| {
            let w = writer.clone();
            let result = cx.background_spawn(async move { attach::on_writer(&w, move |s| attach::add_any_file(s, &path)).map_err(|e| format!("{e:#}")) }).await;
            this.update(cx, |p, cx| {
                let Some((v, _)) = p.ext.k.cv.views.get(&uid) else { return };
                match result {
                    Ok((stored, info)) => {
                        attach::record_ref(&writer, stored.hash.clone(), page.clone(), block.clone());
                        v.update(cx, |v, cx| v.add_file(stored.path, info.name, info.size, at, cx));
                    }
                    Err(e) => {
                        crate::diag::warn("canvas: could not add a file", &[("error", crate::diag::text(&e))]);
                        v.update(cx, |v, cx| v.flash(folio_i18n::tr_static!("views-canvas-err-add-file"), cx));
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Store a picture (a chosen file or one pasted) as an attachment and put an image node at `at`.
    fn add_canvas_picture(&mut self, uid: u64, incoming: Incoming, at: (f64, f64), window: &mut Window, cx: &mut Context<Self>) {
        let (Some(writer), Some(page)) = (self.writer.clone(), self.page_id.clone()) else { return };
        let Some(block) = self.doc.index_of(uid).map(|i| self.doc.blocks[i].id.clone()) else { return };
        let flash = move |p: &mut PageView, msg: &str, cx: &mut Context<PageView>| {
            if let Some((v, _)) = p.ext.k.cv.views.get(&uid) {
                let msg = msg.to_string();
                v.update(cx, |v, cx| v.flash(msg, cx));
            }
        };
        cx.spawn_in(window, async move |this, cx| {
            let w = writer.clone();
            let result = cx.background_spawn(async move { attach::store_incoming(&w, incoming).map_err(|e| format!("{e:#}")) }).await;
            this.update_in(cx, |p, _, cx| {
                if p.page_id.as_deref() != Some(page.as_str()) {
                    return;
                }
                match result {
                    Ok((stored, loaded)) => {
                        attach::record_ref(&writer, stored.hash.clone(), page.clone(), block.clone());
                        p.ext.images.borrow_mut().insert(stored.hash.clone(), ImgState::Ready { image: loaded.image.clone(), size: loaded.size });
                        if let Some((v, _)) = p.ext.k.cv.views.get(&uid) {
                            let image: Arc<gpui::Image> = loaded.image;
                            let url = stored.path.clone();
                            v.update(cx, |v, cx| {
                                v.images.insert(url.clone(), image);
                                v.add_image(url, loaded.size, at, cx);
                            });
                        }
                    }
                    Err(e) => {
                        crate::trace!("canvas image: {e}");
                        flash(p, folio_i18n::tr_static!("views-canvas-err-add-image"), cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// The full-screen canvas: grows out of the block's place and shrinks back into it.
    pub(crate) fn render_canvas_full(&mut self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        use gpui::{InteractiveElement, IntoElement, ParentElement, Styled, canvas, div, px};
        if self.ext.k.cv.views.is_empty() {
            return Vec::new();
        }
        let cell = self.ext.k.cv.page_bounds.clone();
        let probe = canvas(move |b, _, _| cell.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full().into_any_element();
        let mut out = vec![probe];
        let Some((uid, from)) = self.ext.k.cv.full else { return out };
        let (mounted, opening, epoch) = {
            let p = self.ext.k.cv.presence();
            (p.mounted(), p.is_open(), p.epoch())
        };
        if !mounted {
            // Gone: the block gets its canvas back.
            self.ext.k.cv.full = None;
            if let Some((v, _)) = self.ext.k.cv.views.get(&uid) {
                v.update(cx, |v, cx| v.set_full(false, cx));
            }
            cx.notify();
            return out;
        }
        let Some((view, _)) = self.ext.k.cv.views.get(&uid) else { return out };
        let t = folio_ui::tokens(cx).clone();
        let page = self.ext.k.cv.page_bounds.get();
        let (w, h) = (page.size.width, page.size.height);
        let id = folio_ui::motion::replay_id("cv-full", epoch);
        let still = t.reduce_motion;
        let panel = div()
            .absolute()
            .bg(t.bg_content)
            .overflow_hidden()
            .child(view.clone())
            .with_animation(id, folio_ui::motion::anim(&t, if opening { t.motion_slow } else { t.motion_base }, if opening { t.ease_out } else { t.ease_in }), move |e, v| {
                // 0 = where the block is, 1 = the whole page area.
                let k = if still { 1. } else if opening { v } else { 1. - v };
                let lerp = |a: f32, b: f32| px(a + (b - a) * k);
                e.left(lerp(f32::from(from.origin.x), 0.))
                    .top(lerp(f32::from(from.origin.y), 0.))
                    .w(lerp(f32::from(from.size.width), f32::from(w)))
                    .h(lerp(f32::from(from.size.height), f32::from(h)))
            });
        out.push(div().absolute().top_0().left_0().size_full().occlude().child(panel).into_any_element());
        out
    }
}
