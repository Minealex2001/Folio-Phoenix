//! Files seen inside the page (`pdf_view.rs`, `movie_view.rs`): one view per block that has one (`inPage`), kept in step with the
//! document, and the layer that shows one over the whole page area.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use folio_i18n::{tr, tr_static};
use folio_pdf::{Mark, MarkKind};
use gpui::{AnimationExt, AnyElement, AppContext, Bounds, Context, Entity, IntoElement, ParentElement, Pixels, Styled, Subscription, Window, canvas, div, prelude::*, px};
use serde_json::{Map, Value};

use crate::attach;
use crate::image::Source;
use crate::model::{DocBlock, Kind};
use crate::page::PageView;
use crate::movie_view::{File, MovieView};
use crate::pdf_view::PdfView;

/// In the block: it is seen in the page, not as a card. Not said, a video or a recording is and a PDF is not.
const KEY: &str = "inPage";
/// Larger than this is opened with another application.
const MAX_BYTES: u64 = 400 * 1024 * 1024;

/// What these views say.
pub enum SeenEvent {
    /// To the whole page area, or back.
    Full(bool),
    Menu(gpui::Point<Pixels>),
    /// A PDF's marks, to be written in the page.
    Bring(Arc<Vec<Mark>>),
    /// With another application.
    Open,
    /// It is not as tall as it was.
    Resized,
}

#[derive(Clone)]
enum Seen {
    Pdf(Entity<PdfView>),
    Movie(Entity<MovieView>),
}

impl Seen {
    fn any(&self) -> gpui::AnyView {
        match self {
            Seen::Pdf(v) => v.clone().into(),
            Seen::Movie(v) => v.clone().into(),
        }
    }

    fn place(&self, cx: &gpui::App) -> Bounds<Pixels> {
        match self {
            Seen::Pdf(v) => v.read(cx).root.get(),
            Seen::Movie(v) => v.read(cx).root.get(),
        }
    }

    fn set_full(&self, on: bool, cx: &mut gpui::App) {
        match self {
            Seen::Pdf(v) => v.update(cx, |v, cx| v.set_full(on, cx)),
            Seen::Movie(v) => v.update(cx, |v, cx| v.set_full(on, cx)),
        }
    }

    fn focus(&self, cx: &gpui::App) -> gpui::FocusHandle {
        match self {
            Seen::Pdf(v) => v.read(cx).focus.clone(),
            Seen::Movie(v) => v.read(cx).focus.clone(),
        }
    }
}

#[derive(Default)]
pub struct MediaState {
    views: HashMap<u64, (Seen, String, Subscription)>,
    /// Just dropped: «Ver en la página» or «Como archivo».
    pub asking: HashSet<u64>,
    full: Option<(u64, Bounds<Pixels>)>,
    presence: Option<folio_ui::motion::Presence>,
    page_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
}

fn address(b: &DocBlock) -> &str {
    b.extra.get("url").and_then(Value::as_str).unwrap_or("").trim()
}

/// A stored PDF.
pub fn is_pdf(b: &DocBlock) -> bool {
    let named = |n: &str| crate::file_block::extension(&crate::file_block::name_of(n)) == "pdf";
    matches!(&b.kind, Kind::Other(n) if &**n == "file") && !address(b).is_empty() && !attach::is_http_url(address(b)) && (named(address(b)) || named(&b.source))
}

/// A stored video or recording, or one of the web that is a file.
fn is_movie(b: &DocBlock) -> bool {
    matches!(&b.kind, Kind::Other(n) if matches!(&**n, "video" | "audio")) && !address(b).is_empty()
        && (!attach::is_http_url(address(b)) || crate::file_block::kind_for_name(&crate::file_block::name_of(address(b))) != "file")
}

/// It can be seen in the page or as a card.
pub fn can(b: &DocBlock) -> bool {
    is_pdf(b) || is_movie(b)
}

pub fn in_page(b: &DocBlock) -> bool {
    can(b) && b.extra.get(KEY).and_then(Value::as_bool).unwrap_or(is_movie(b))
}

/// How tall it is, more or less, until it is drawn.
pub fn height(b: &DocBlock) -> f32 {
    match &b.kind {
        Kind::Other(n) if &**n == "audio" => crate::movie_view::AUDIO_H,
        Kind::Other(n) if &**n == "video" => crate::movie_view::VIDEO_H,
        _ => crate::pdf_view::BLOCK_H,
    }
}

/// The view of block `uid` and whether it is over the whole page.
pub fn row(page: &PageView, uid: u64) -> Option<(gpui::AnyView, bool)> {
    let s = &page.ext.k.media;
    s.views.get(&uid).map(|(e, ..)| (e.any(), s.full.is_some_and(|f| f.0 == uid)))
}

fn one(kind: &str, text: String) -> folio_core::Block {
    folio_core::Block { id: crate::ids::uuid_v4(), kind: kind.into(), text, depth: 0, checked: None, extra: Map::new() }
}

/// Text as it is, whatever signs it has.
fn as_is(text: &str) -> String {
    folio_core::spans_to_inline(&[folio_core::Span { text: text.trim().into(), marks: Default::default(), link: None }])
}

/// What a PDF's marks are in the page: what was marked, as a quote; what was written about it, under it.
pub fn blocks_of(marks: &[Mark]) -> Vec<folio_core::Block> {
    let mut out = Vec::new();
    for m in marks {
        let at = tr!("media-pdf-at-page", page = m.page + 1);
        let (quote, note) = (as_is(&m.quote), as_is(&m.note));
        if m.kind != MarkKind::Note && !quote.is_empty() {
            out.push(one("quote", format!("{quote} ({at})")));
            if !note.is_empty() {
                out.push(one("paragraph", note));
            }
        } else if !note.is_empty() {
            out.push(one("paragraph", format!("{note} ({at})")));
        }
    }
    out
}

impl PageView {
    pub(crate) fn refresh_media(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let want: Vec<(u64, String)> = self.doc.blocks.iter().filter(|b| in_page(b)).map(|b| (b.uid, address(b).to_string())).collect();
        let s = &mut self.ext.k.media;
        s.views.retain(|u, (_, url, _)| want.iter().any(|w| w.0 == *u && w.1 == *url));
        if s.full.is_some_and(|f| !s.views.contains_key(&f.0)) {
            s.full = None;
            s.presence = None;
        }
        for (uid, url) in want {
            if self.ext.k.media.views.contains_key(&uid) {
                continue;
            }
            // While it is on its way from another device the row says so; it is asked again when it arrives.
            if attach::awaited(&url) {
                continue;
            }
            let Some(b) = self.doc.index_of(uid).map(|i| &self.doc.blocks[i]) else { continue };
            let name = Some(crate::file_block::display_name(b)).filter(|n| !n.is_empty()).unwrap_or_else(|| crate::file_block::name_of(&url));
            let kind = b.kind.clone();
            let (seen, sub) = if is_pdf(b) {
                let view = cx.new(|cx| PdfView::new(name, cx));
                self.read_file(&url, view.downgrade(), cx);
                let sub = cx.subscribe_in(&view, window, move |p, _, ev: &SeenEvent, window, cx| p.on_seen_event(uid, ev, window, cx));
                (Seen::Pdf(view), sub)
            } else {
                let view = cx.new(|cx| MovieView::new(name.clone(), matches!(&kind, Kind::Other(n) if &**n == "video"), cx));
                if attach::is_http_url(&url) {
                    view.update(cx, |v, _| v.set_far(url.clone()));
                } else {
                    self.copy_file(&url, name, view.downgrade(), cx);
                }
                let sub = cx.subscribe_in(&view, window, move |p, _, ev: &SeenEvent, window, cx| p.on_seen_event(uid, ev, window, cx));
                (Seen::Movie(view), sub)
            };
            self.ext.k.media.views.insert(uid, (seen, url, sub));
        }
    }

    /// A player wants a file of its own, as it is (the notebook may have it encrypted and in pieces); in a browser, the
    /// bytes.
    fn copy_file(&self, url: &str, name: String, view: gpui::WeakEntity<MovieView>, cx: &mut Context<Self>) {
        let (src, writer) = (crate::image::classify(url), self.writer.clone());
        let dir = crate::kinds::open_dir(self.ext.cache_dir.as_deref()).with_file_name("play");
        cx.spawn(async move |_, cx| {
            let file = cx
                .background_spawn(async move {
                    let writer = writer.ok_or_else(|| anyhow::anyhow!("no notebook"))?;
                    if cfg!(target_arch = "wasm32") {
                        return attach::on_writer(&writer, move |s| {
                            let hash = attach::resolve_hash(s, &src)?;
                            s.read_attachment(&hash)
                        })
                        .map(File::Bytes);
                    }
                    // Of its own: two pages may play the same one.
                    let to = dir.join(format!("{}.{}", crate::ids::uuid_v4(), crate::file_block::extension(&name)));
                    match src {
                        Source::File(p) => {
                            folio_store::fs::create_dir_all(&dir)?;
                            folio_store::fs::copy(&p, &to)?;
                            Ok(File::Copy(to))
                        }
                        src => attach::on_writer(&writer, move |s| attach::export_to(s, &src, &to).map(|_| to)).map(File::Copy),
                    }
                })
                .await;
            let left = match &file {
                Ok(File::Copy(p)) => Some(p.clone()),
                _ => None,
            };
            let file = file.map_err(|e: anyhow::Error| {
                crate::diag::warn("media: could not read the file", &[("error", crate::diag::text(format!("{e:#}")))]);
                tr_static!("media-pdf-missing")
            });
            // The page has gone on without it: nobody else would delete the copy.
            if let (Err(_), Some(p)) = (view.update(cx, |v, cx| v.set_file(file, cx)), left) {
                folio_store::fs::remove_file(&p).ok();
            }
        })
        .detach();
    }

    fn read_file(&self, url: &str, view: gpui::WeakEntity<PdfView>, cx: &mut Context<Self>) {
        let (src, writer) = (crate::image::classify(url), self.writer.clone());
        cx.spawn(async move |_, cx| {
            let bytes = cx
                .background_spawn(async move {
                    match (src, writer) {
                        (Source::File(p), _) => folio_store::fs::read(&p).map_err(anyhow::Error::from),
                        (src, Some(w)) => attach::on_writer(&w, move |s| {
                            let hash = attach::resolve_hash(s, &src)?;
                            anyhow::ensure!(s.attachment_info(&hash)?.is_some_and(|i| i.size <= MAX_BYTES), "missing or too large");
                            s.read_attachment(&hash)
                        }),
                        _ => Err(anyhow::anyhow!("no notebook")),
                    }
                })
                .await
                .map_err(|e| {
                    crate::diag::warn("pdf: could not read the file", &[("error", crate::diag::text(format!("{e:#}")))]);
                    tr_static!("media-pdf-missing")
                });
            view.update(cx, |v, cx| v.set_bytes(bytes, cx)).ok();
        })
        .detach();
    }

    fn on_seen_event(&mut self, uid: u64, ev: &SeenEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            SeenEvent::Full(on) => self.set_media_full(uid, *on, window, cx),
            SeenEvent::Menu(at) => self.open_block_menu(uid, crate::page_ext::MenuKind::Card, *at, cx),
            SeenEvent::Bring(marks) => {
                let items = blocks_of(marks);
                self.write_under(uid, items, window, cx);
            }
            SeenEvent::Open => self.open_file_block(uid, cx),
            SeenEvent::Resized => self.remeasure_uid(uid),
        }
    }

    /// New blocks under block `uid`, selected so that they are seen.
    fn write_under(&mut self, uid: u64, items: Vec<folio_core::Block>, window: &mut Window, cx: &mut Context<Self>) {
        if self.hdr.locked {
            return self.locked_notice(cx);
        }
        if self.ext.k.media.full.is_some() {
            self.set_media_full(uid, false, window, cx);
        }
        let Some(ix) = self.doc.index_of(uid).filter(|_| !items.is_empty()) else { return };
        let depth = self.doc.blocks[ix].depth;
        let at = self.doc.subtree_end(ix);
        self.structural(window, cx, |doc, now| doc.insert_copies(at, 0, &items, depth, now).map(|r| r.0));
        if let Some(id) = self.doc.blocks.get(at).map(|b| b.id.clone()) {
            self.scroll_to_block_id(&id);
        }
    }

    /// «Traer todo el texto».
    pub(crate) fn bring_pdf_text(&mut self, uid: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Seen::Pdf(view)) = self.ext.k.media.views.get(&uid).map(|p| p.0.clone()) else { return };
        let text = view.update(cx, |v, cx| v.whole_text(cx));
        cx.spawn_in(window, async move |this, cx| {
            let lines = text.await;
            this.update_in(cx, |p, window, cx| {
                if lines.is_empty() {
                    cx.emit(crate::page::PageEvent::Notice { message: tr!("media-pdf-no-text"), error: false, open: None });
                }
                let items = lines.iter().map(|l| one("paragraph", as_is(l))).collect();
                p.write_under(uid, items, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// «Ver en la página» or «Como archivo».
    pub(crate) fn set_in_page(&mut self, uid: u64, on: bool, cx: &mut Context<Self>) {
        self.ext.k.media.asking.remove(&uid);
        let Some(ix) = self.doc.index_of(uid) else { return };
        let now = self.now_ms();
        if on != in_page(&self.doc.blocks[ix]) {
            let stored = (on != is_movie(&self.doc.blocks[ix])).then_some(Value::Bool(on));
            self.doc.history.seal();
            if !self.doc.set_extra(ix, KEY, stored, now) {
                return self.locked_notice(cx);
            }
            self.doc.history.seal();
            self.content_changed(cx);
        }
        self.rows_dirty = true;
        self.remeasure_block(ix);
        cx.notify();
    }

    /// PDFs just put in the page: how they are seen is asked in their own row.
    pub(crate) fn ask_how_seen(&mut self, cx: &mut Context<Self>, ids: &[String]) {
        let new: Vec<u64> = self.doc.blocks.iter().filter(|b| ids.contains(&b.id) && is_pdf(b)).map(|b| b.uid).collect();
        for uid in new {
            self.ext.k.media.asking.insert(uid);
            self.remeasure_uid(uid);
        }
        cx.notify();
    }

    fn set_media_full(&mut self, uid: u64, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let hold = folio_ui::tokens(cx).motion_slow;
        let s = &mut self.ext.k.media;
        let Some(view) = s.views.get(&uid).map(|v| v.0.clone()) else { return };
        let presence = s.presence.get_or_insert_with(|| folio_ui::motion::Presence::new(false));
        if on {
            if s.full.is_some_and(|f| f.0 != uid) {
                return;
            }
            let root = view.place(cx);
            s.full = Some((uid, Bounds::new(root.origin - s.page_bounds.get().origin, root.size)));
            presence.set(true, hold, cx);
            self.editing = None;
            view.set_full(true, cx);
            window.focus(&view.focus(cx), cx);
        } else {
            presence.set(false, hold, cx);
            window.focus(&self.focus_handle, cx);
        }
        cx.notify();
    }

    /// The one shown over the page: it grows out of its place and shrinks back into it.
    pub(crate) fn render_media_full(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let s = &mut self.ext.k.media;
        if s.views.is_empty() {
            return Vec::new();
        }
        let cell = s.page_bounds.clone();
        let mut out = vec![canvas(move |b, _, _| cell.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full().into_any_element()];
        let (Some((uid, from)), Some(p)) = (s.full, &s.presence) else { return out };
        let (mounted, opening, epoch) = (p.mounted(), p.is_open(), p.epoch());
        let Some(view) = s.views.get(&uid).map(|v| v.0.clone()) else { return out };
        if !mounted {
            s.full = None;
            view.set_full(false, cx);
            cx.notify();
            return out;
        }
        let t = folio_ui::tokens(cx).clone();
        let size = s.page_bounds.get().size;
        let still = t.reduce_motion;
        let panel = div().absolute().bg(t.bg_content).overflow_hidden().child(view.any()).with_animation(
            folio_ui::motion::replay_id("media-full", epoch),
            folio_ui::motion::anim(&t, if opening { t.motion_slow } else { t.motion_base }, if opening { t.ease_out } else { t.ease_in }),
            move |e, v| {
                let k = if still { 1. } else if opening { v } else { 1. - v };
                let to = |a: Pixels, b: Pixels| a + (b - a) * k;
                e.left(to(from.origin.x, px(0.))).top(to(from.origin.y, px(0.))).w(to(from.size.width, size.width)).h(to(from.size.height, size.height))
            },
        );
        out.push(div().absolute().top_0().left_0().size_full().occlude().child(panel).into_any_element());
        out
    }

    /// The page is about to show another one.
    pub(crate) fn drop_media(&mut self) {
        self.ext.k.media = Default::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(url: &str, extra: &str) -> DocBlock {
        crate::model::prepare_blocks(vec![serde_json::from_str(&format!(r#"{{"id":"a","type":"file","text":"","url":"{url}"{extra}}}"#)).unwrap()]).remove(0)
    }

    #[test]
    fn only_a_pdf_of_the_notebook_and_when_asked() {
        assert!(is_pdf(&file("attachments/Manual.PDF", "")) && !in_page(&file("attachments/m.pdf", "")));
        assert!(in_page(&file("attachments/m.pdf", r#","inPage":true"#)));
        assert!(!in_page(&file("attachments/m.zip", r#","inPage":true"#)) && !is_pdf(&file("https://x.example/m.pdf", "")));
        let mut v = file("attachments/v.mp4", "");
        v.kind = Kind::Other("video".into());
        assert!(in_page(&v));
        // One of the web, only when the address is the file itself.
        for (url, seen) in [("https://x.example/v.mp4?a=1", true), ("https://x.example/watch", false)] {
            let mut far = file(url, "");
            far.kind = Kind::Other("video".into());
            assert_eq!(can(&far), seen);
        }
        v.extra.insert(KEY.into(), Value::Bool(false));
        assert!(!in_page(&v) && can(&v));
    }

    #[test]
    fn marks_become_quotes_and_notes() {
        let m = |kind, quote: &str, note: &str| Mark { page: 2, kind, quote: quote.into(), note: note.into(), color: None, boxes: vec![] };
        let b = blocks_of(&[m(MarkKind::Highlight, "Con *asteriscos*", "¡Ojo!"), m(MarkKind::Note, "", "Suelta"), m(MarkKind::Underline, "", "")]);
        let got: Vec<_> = b.iter().map(|b| (b.kind.as_str(), crate::tasks::plain_text(&b.text))).collect();
        assert_eq!(got, [("quote", "Con *asteriscos* (pág. 3)".to_string()), ("paragraph", "¡Ojo!".into()), ("paragraph", "Suelta (pág. 3)".into())]);
    }
}
