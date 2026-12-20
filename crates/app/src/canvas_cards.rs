//! The cards a canvas shares with the rest of Folio (Obsidian's canvas cards, JSON Canvas):
//! - «Página»: a page of the notebook shown live. Its title comes from the notebook's directory
//!   (renames follow at once); its content is read from the store and read again every couple of
//!   seconds while the canvas is on screen, so edits made elsewhere show up.
//! - «Enlace web»: an address with its preview (title, description, picture) fetched once, when the
//!   card is made (or on «Actualizar vista previa»), with `folio-web` (no cookies, no local
//!   addresses) and kept in the node, so the canvas never goes to the network by itself.
//! - «Archivo»: an attachment (PDF, audio, video…); pictures still become image nodes.
//!
//! The page picker and the address field are popovers of the editor (drawn in `canvas_ui.rs`).

use folio_i18n::tr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use folio_core::canvas::{self as cv, Node, NodeType, md};
use gpui::{AppContext, Context, Entity, Subscription, Window};

use crate::canvas_view::{CanvasEvent, CanvasView, Popup};
use crate::editor::{EditorEvent, TextEditor};
use crate::mention::{Directory, Hit};
use crate::writer::WriterHandle;

// ponytail: one list per thread (canvases live in the main window), cleared when the app renders a
// frame and filled by each editable canvas as it paints; a per-window list if canvases ever go elsewhere.
thread_local! {
    static DROP_ZONES: std::cell::RefCell<Vec<(gpui::WeakEntity<CanvasView>, gpui::Bounds<gpui::Pixels>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A new frame: the canvases on screen register again as they paint.
pub(crate) fn clear_drop_zones() {
    DROP_ZONES.with(|z| z.borrow_mut().clear());
}

/// The editable canvas painted under window point `at` (the last painted is the one on top), for a
/// page dragged from the sidebar.
pub(crate) fn drop_zone_at(at: gpui::Point<gpui::Pixels>) -> Option<Entity<CanvasView>> {
    DROP_ZONES.with(|z| z.borrow().iter().rev().find(|(_, b)| b.contains(&at)).and_then(|(v, _)| v.upgrade()))
}

/// How often page cards look for changes while the canvas is on screen.
const POLL: Duration = Duration::from_secs(2);

/// What a page card shows.
#[derive(Clone, Debug, PartialEq)]
pub enum PageCard {
    Loading,
    Ready(Vec<md::Line>),
    /// Not in the notebook any more (trashed, deleted, or never imported).
    Gone,
}

/// The page picker or the address field.
pub(crate) struct Ask {
    pub editor: Entity<TextEditor>,
    pub hits: Vec<Hit>,
    /// Where the card goes.
    pub at: (f64, f64),
    _sub: Subscription,
}

/// Sizes of new cards (canvas units, the mockup's).
pub const PAGE_SIZE: (f64, f64) = (300., 320.);
pub const LINK_SIZE: (f64, f64) = (280., 230.);
pub const FILE_SIZE: (f64, f64) = (240., 150.);

/// Readable size of a file.
pub fn size_label(bytes: u64) -> String {
    match bytes {
        b if b < 1024 => tr!("common-size-bytes", n = b),
        b if b < 1024 * 1024 => tr!("common-size-kb", n = format!("{:.0}", b as f64 / 1024.)),
        b => tr!("common-size-mb", n = folio_i18n::decimal(b as f64 / 1024. / 1024., 1)),
    }
}

/// "PDF", "MP3"… of a file name.
pub fn ext_label(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_uppercase()).filter(|e| e.len() <= 5).unwrap_or_else(|| folio_i18n::tr!("views-canvas-ext-default").into())
}

/// Host part of an address, without `www.`.
pub fn domain(url: &str) -> String {
    let h = crate::paste::host_of(url.trim()).unwrap_or(url.trim());
    h.strip_prefix("www.").unwrap_or(h).to_string()
}

/// An address typed by hand: `ejemplo.org` gets `https://`.
pub fn normalise_url(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() || s.contains(char::is_whitespace) {
        return None;
    }
    if s.contains("://") && !s.starts_with("http://") && !s.starts_with("https://") {
        return None;
    }
    let u = if s.starts_with("http://") || s.starts_with("https://") { s.to_string() } else { format!("https://{s}") };
    (u.contains('.') && crate::attach::is_http_url(&u)).then_some(u)
}

/// The preview of a web address (blocking: run it off the UI thread). oEmbed for the services
/// `embed_preview` knows, Open Graph otherwise; both through `folio-web`.
fn fetch_preview(url: &str) -> Option<crate::embed_preview::Preview> {
    use crate::embed_preview as ep;
    let get = |u: &str, accept: &str| folio_web::fetch::get(u, accept, &|| false).ok();
    let svc = ep::service(url);
    if let Some(p) = ep::oembed_endpoint(url, &svc).and_then(|e| get(&e, "application/json")).and_then(|f| ep::parse_oembed(&String::from_utf8_lossy(&f.body), &svc).ok()) {
        return Some(p);
    }
    let f = get(url, "text/html,application/xhtml+xml")?;
    Some(ep::parse_html(&String::from_utf8_lossy(&f.body), f.url.as_str()))
}

impl CanvasView {
    /// The notebook around the canvas (from the page): the store to read pages from and the list of
    /// pages (titles, icons).
    pub fn set_context(&mut self, writer: Option<WriterHandle>, dir: Option<Arc<Directory>>, host_page: Option<String>, cx: &mut Context<Self>) {
        self.host_page = host_page;
        let changed_dir = match (&self.dir, &dir) {
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            (None, None) => false,
            _ => true,
        };
        let new_writer = self.writer.is_none() && writer.is_some();
        self.writer = writer;
        if changed_dir {
            self.dir = dir;
            if self.asking.is_some() {
                self.refresh_ask(cx);
            }
            cx.notify();
        }
        if !self.polling && self.writer.is_some() {
            self.polling = true;
            // A page edited anywhere (its page, an embed, another card): its cards read it at once.
            let bus = crate::page_embed::bus(cx);
            cx.subscribe(&bus, |v, _, ev: &crate::page_embed::Touched, cx| {
                if v.page_ids().contains(&ev.page_id) {
                    v.poll_pages(true, cx);
                }
            })
            .detach();
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(POLL).await;
                    if this.update(cx, |v, cx| v.poll_pages(false, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        if changed_dir || new_writer {
            self.poll_pages(true, cx);
        }
    }

    /// Page cards' pages.
    fn page_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.doc.data.nodes.iter().filter(|n| n.ty == NodeType::Page).filter_map(|n| n.page_id().map(str::to_string)).collect();
        ids.sort();
        ids.dedup();
        ids
    }

    /// Read the page cards' pages again (`now`: whatever the canvas is doing; otherwise only while
    /// it was painted in the last seconds, so a canvas scrolled away costs nothing).
    pub(crate) fn poll_pages(&mut self, now: bool, cx: &mut Context<Self>) {
        let ids = self.page_ids();
        let Some(w) = self.writer.clone() else { return };
        if ids.is_empty() || (!now && self.painted_at.elapsed() > POLL * 2) {
            return;
        }
        if self.page_load_busy {
            // A read is running and may have started before this change: read again when it ends.
            self.page_reload |= now;
            return;
        }
        let known: Vec<String> = ids.iter().filter(|id| self.dir.as_ref().is_none_or(|d| d.get(id).is_some())).cloned().collect();
        for id in ids.iter().filter(|id| !known.contains(id)) {
            self.pages.insert(id.clone(), PageCard::Gone);
        }
        if known.is_empty() {
            return;
        }
        for id in &known {
            self.pages.entry(id.clone()).or_insert(PageCard::Loading);
        }
        self.page_load_busy = true;
        let job = move |s: &mut folio_store::Store| -> anyhow::Result<Vec<_>> {
            let mut out = Vec::new();
            for id in known {
                let blocks = s.load_blocks(&id)?;
                out.push((id, md::from_blocks(&blocks)));
            }
            Ok(out)
        };
        // Asked for now (a card just edited, added or shown): after the queued edits, or the read would
        // overtake the edit it is meant to show. The background poll does not force those edits out.
        let rx = if now { w.run_job("canvas-page-cards", job) } else { w.run_job_now("canvas-page-cards", job) };
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv().unwrap_or_else(|e| Err(e.to_string())) }).await;
            this.update(cx, |v, cx| {
                v.page_load_busy = false;
                if std::mem::take(&mut v.page_reload) {
                    v.poll_pages(true, cx);
                }
                match r {
                    Ok(list) => {
                        let mut changed = false;
                        for (id, lines) in list {
                            let card = PageCard::Ready(lines);
                            if v.pages.get(&id) != Some(&card) {
                                v.pages.insert(id, card);
                                changed = true;
                            }
                        }
                        if changed {
                            v.refresh_search(cx);
                            cx.notify();
                        }
                    }
                    Err(e) => crate::diag::warn("canvas: could not read the pages of page cards", &[("error", crate::diag::text(&e))]),
                }
            })
            .ok();
        })
        .detach();
    }

    /// Title and icon of a page card, live from the directory (the stored `text` is a cache).
    pub(crate) fn page_title(&self, n: &Node) -> (String, Option<String>) {
        match n.page_id().and_then(|id| self.dir.as_ref()?.get(id)) {
            Some(e) => (e.display_title().to_string(), e.emoji.clone()),
            None if n.text.trim().is_empty() => (folio_i18n::tr!("common-untitled").into(), None),
            None => (n.text.trim().to_string(), None),
        }
    }

    /// Page cards whose content contains `q` (search covers what they show).
    pub(crate) fn page_hits(&self, q: &str) -> Vec<String> {
        let q = cv::fold(q.trim());
        if q.is_empty() {
            return Vec::new();
        }
        self.doc
            .data
            .nodes
            .iter()
            .filter(|n| n.ty == NodeType::Page && n.visible)
            .filter(|n| {
                cv::fold(&self.page_title(n).0).contains(&q)
                    || matches!(n.page_id().and_then(|id| self.pages.get(id)), Some(PageCard::Ready(l)) if l.iter().any(|l| cv::fold(&md::plain(&l.text)).contains(&q)))
            })
            .map(|n| n.id.clone())
            .collect()
    }

    // ------------------------------------------------------------------ links in cards

    /// The link drawn at window point `at`.
    pub(crate) fn link_at(&self, at: gpui::Point<gpui::Pixels>) -> Option<String> {
        self.link_hits.iter().find(|(b, _)| b.contains(&at)).map(|(_, u)| u.clone())
    }

    pub(crate) fn link_under_pointer(&self) -> Option<String> {
        let (x, y) = self.pointer?;
        let o = self.bounds.get().origin;
        self.link_at(o + gpui::point(gpui::px(x as f32), gpui::px(y as f32)))
    }

    /// Open what a link points at: a page (by id, or a `[[title]]` among the notebook's pages; a
    /// title no page has offers to make it), or a web address in the browser.
    pub(crate) fn follow_link(&mut self, url: &str, at: (f64, f64), cx: &mut Context<Self>) {
        if let Some((id, block)) = crate::mention::target_of(url) {
            // A link to a block goes as its whole address: the page opens there.
            cx.emit(CanvasEvent::OpenPage(if block.is_some() { url.trim().to_string() } else { id }));
        } else if let Some(t) = md::wiki_target(url) {
            let t = t.rsplit('/').next().unwrap_or(&t).trim();
            let t = t.strip_suffix(".md").unwrap_or(t).to_string();
            if t.is_empty() {
                return;
            }
            let found = self.dir.as_ref().and_then(|d| d.search(&t, 20).into_iter().find(|h| h.title.trim().to_lowercase() == t.to_lowercase()));
            match found {
                Some(h) => cx.emit(CanvasEvent::OpenPage(h.id)),
                None => {
                    self.missing_link = Some((t, at));
                    cx.notify();
                }
            }
        } else if crate::attach::is_http_url(url) {
            cx.open_url(url);
        }
    }

    /// «Crear página» for a `[[link]]` to no page: made at the top (or in the first section), then opened.
    pub(crate) fn create_linked_page(&mut self, cx: &mut Context<Self>) {
        let (Some((title, _)), Some(w)) = (self.missing_link.take(), self.writer.clone()) else { return };
        let rx = w.create_page(None, &title);
        cx.spawn(async move |this, cx| {
            let reply = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update(cx, |v, cx| match reply {
                Ok(Ok(meta)) => cx.emit(CanvasEvent::PageCreated(meta.id)),
                _ => v.flash(folio_i18n::tr_static!("views-canvas-err-create-page"), cx),
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    // ------------------------------------------------------------------ adding cards

    fn place(&mut self, mut n: Node, at: (f64, f64), size: (f64, f64), cx: &mut Context<Self>) -> String {
        n.width = size.0;
        n.height = size.1;
        n.x = at.0 - size.0 / 2.;
        n.y = at.1 - size.1 / 2.;
        let id = self.doc.add_node(n);
        self.born.insert(id.clone(), Instant::now());
        self.tool = crate::canvas_view::Tool::Select;
        self.tool_epoch += 1;
        self.select(vec![id.clone()], cx);
        self.changed(cx);
        id
    }

    // ------------------------------------------------------------------ pages dropped from the sidebar

    /// Paint-time: this canvas takes pages dropped from the sidebar, and its drop highlight (an accent
    /// frame and tint that fade in and out). Returns whether the highlight is still moving.
    pub(crate) fn paint_drop_zone(&mut self, pal: &crate::canvas_paint::Pal, reduce_motion: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.read_only() {
            self.drop_glow = None;
            return false;
        }
        let b = self.visible.get();
        DROP_ZONES.with(|z| z.borrow_mut().push((cx.entity().downgrade(), b)));
        let Some((on, since)) = self.drop_glow else { return false };
        let k = if reduce_motion { 1. } else { (since.elapsed().as_secs_f32() * 1000. / crate::canvas_paint::APPEAR_MS).min(1.) };
        if !on && k >= 1. {
            self.drop_glow = None;
            return false;
        }
        let a = if on { k } else { 1. - k };
        window.paint_quad(gpui::quad(b, gpui::px(0.), pal.accent.opacity(0.08 * a), gpui::px(2.), pal.accent.opacity(a), gpui::BorderStyle::Solid));
        k < 1.
    }

    /// A page dragged from the sidebar came over the canvas or left it.
    pub(crate) fn set_drop_hover(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.drop_glow.is_some_and(|(o, _)| o) == on {
            return;
        }
        self.drop_glow = Some((on, Instant::now()));
        cx.notify();
    }

    /// A page dropped from the sidebar at window point `at`: a page card there (one undo step).
    pub(crate) fn drop_page(&mut self, page_id: &str, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        self.set_drop_hover(false, cx);
        if self.read_only() {
            return;
        }
        let o = self.bounds.get().origin;
        let s = (f32::from(at.x - o.x) as f64, f32::from(at.y - o.y) as f64);
        let p = self.view_camera().to_canvas(s);
        self.add_page_card(page_id, p, cx);
    }

    /// A page card for `page_id` at `at` (one undo step).
    pub(crate) fn add_page_card(&mut self, page_id: &str, at: (f64, f64), cx: &mut Context<Self>) {
        if self.read_only() {
            return;
        }
        let mut n = Node::new(cv::new_id(), NodeType::Page);
        n.set_ex("pageId", Some(page_id.to_string()));
        n.text = self.dir.as_ref().and_then(|d| d.get(page_id)).map(|e| e.display_title().to_string()).unwrap_or_default();
        self.place(n, at, PAGE_SIZE, cx);
        self.poll_pages(true, cx);
    }

    /// A link card for `url` at `at`; its preview is fetched now.
    pub(crate) fn add_link_card(&mut self, url: String, at: (f64, f64), cx: &mut Context<Self>) {
        if self.read_only() {
            return;
        }
        let mut n = Node::new(cv::new_id(), NodeType::Link);
        n.text = url.clone();
        n.set_ex("url", Some(url));
        let id = self.place(n, at, LINK_SIZE, cx);
        self.fetch_link(&id, cx);
    }

    /// Fetch (again) the preview of a link card. The answer is written into the node without an
    /// undo step of its own: it is a cache of the web page, not an edit.
    pub(crate) fn fetch_link(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(url) = self.doc.data.node(id).and_then(|n| n.url().map(str::to_string)) else { return };
        self.link_loading.insert(id.to_string());
        cx.notify();
        let id = id.to_string();
        cx.spawn(async move |this, cx| {
            let u = url.clone();
            let p = cx.background_spawn(async move { fetch_preview(&u) }).await;
            this.update(cx, |v, cx| {
                v.link_loading.remove(&id);
                let Some(p) = p else {
                    v.flash(folio_i18n::tr_static!("views-canvas-err-preview"), cx);
                    cx.notify();
                    return;
                };
                if let Some(t) = p.thumbnail_url.clone() {
                    cx.emit(CanvasEvent::AllowRemote(t));
                }
                if let Some(n) = v.doc.data.node_mut(&id) {
                    n.set_ex("linkTitle", p.title.clone());
                    n.set_ex("linkDescription", p.detail.clone());
                    n.set_ex("linkImage", p.thumbnail_url.clone());
                    if let Some(t) = &p.title {
                        n.text = t.clone();
                    }
                    v.doc.touch();
                    v.changed(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// A stored attachment that is not a picture: a file card at `at`.
    pub fn add_file(&mut self, path: String, name: String, size: u64, at: (f64, f64), cx: &mut Context<Self>) {
        if self.read_only() {
            return;
        }
        let mut n = Node::new(cv::new_id(), NodeType::File);
        n.text = name.clone();
        n.set_ex("file", Some(path));
        n.set_ex("fileName", Some(name));
        n.extra.insert("fileSize".into(), size.into());
        self.place(n, at, FILE_SIZE, cx);
    }

    /// Double click (or «Abrir») on a card that opens something: the page, the address, the file.
    /// `false` when the node is not one of those.
    pub(crate) fn open_card(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(n) = self.doc.data.node(id).cloned() else { return false };
        match n.ty {
            NodeType::Page => {
                match n.page_id() {
                    Some(p) if self.dir.as_ref().is_none_or(|d| d.get(p).is_some()) => cx.emit(CanvasEvent::OpenPage(p.to_string())),
                    _ => self.flash(folio_i18n::tr_static!("views-canvas-err-page-missing"), cx),
                }
                true
            }
            NodeType::Link => {
                if let Some(u) = n.url() {
                    crate::kinds::open_url(cx, u);
                }
                true
            }
            NodeType::File => {
                if let Some(f) = n.ex("file") {
                    cx.emit(CanvasEvent::OpenFile { url: f.to_string(), name: n.ex("fileName").unwrap_or("archivo").to_string() });
                }
                true
            }
            _ => false,
        }
    }

    // ------------------------------------------------------------------ the two popovers

    /// Open the page picker (`Popup::PagePick`) or the address field (`Popup::LinkUrl`) for a card
    /// at the centre of the view.
    pub(crate) fn ask(&mut self, popup: Popup, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only() {
            return;
        }
        self.commit_edit(cx);
        let at = self.view_center();
        let editor = cx.new(|cx| TextEditor::new(window, cx));
        editor.update(cx, |e, cx| {
            e.set_smart_paste(false);
            e.load(String::new(), 0..0, window, cx);
            e.focus(window, cx);
        });
        let sub = cx.subscribe_in(&editor, window, |this, _, ev: &EditorEvent, window, cx| match ev {
            EditorEvent::Enter => this.answer(None, window, cx),
            EditorEvent::Escape => {
                this.close_ask(window, cx);
            }
            EditorEvent::Edited { .. } => this.refresh_ask(cx),
            _ => {}
        });
        self.asking = Some(Ask { editor, hits: Vec::new(), at, _sub: sub });
        self.popup = Some(popup);
        self.popup_epoch += 1;
        self.refresh_ask(cx);
    }

    pub(crate) fn close_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.asking = None;
        if matches!(self.popup, Some(Popup::PagePick | Popup::LinkUrl)) {
            self.popup = None;
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn refresh_ask(&mut self, cx: &mut Context<Self>) {
        let pick = self.popup == Some(Popup::PagePick);
        let Some(a) = &self.asking else { return };
        let q = a.editor.read(cx).text().to_string();
        let hits = if pick { self.dir.as_ref().map(|d| d.search(&q, 8)).unwrap_or_default() } else { Vec::new() };
        if let Some(a) = &mut self.asking {
            a.hits = hits;
        }
        cx.notify();
    }

    /// Enter in the field, or a click on a page of the list (`page`).
    pub(crate) fn answer(&mut self, page: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(a) = &self.asking else { return };
        let at = a.at;
        match self.popup {
            Some(Popup::PagePick) => {
                let Some(id) = page.or_else(|| a.hits.first().map(|h| h.id.clone())) else { return };
                self.close_ask(window, cx);
                self.add_page_card(&id, at, cx);
            }
            Some(Popup::LinkUrl) => {
                let text = a.editor.read(cx).text().to_string();
                match normalise_url(&text) {
                    Some(u) => {
                        self.close_ask(window, cx);
                        self.add_link_card(u, at, cx);
                    }
                    None => self.flash(folio_i18n::tr_static!("views-canvas-err-url"), cx),
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_and_addresses() {
        assert_eq!(size_label(900), "900 B");
        assert_eq!(size_label(12 * 1024), "12 KB");
        assert_eq!(size_label(3 * 1024 * 1024 + 300_000), "3,3 MB");
        assert_eq!(ext_label("Guía de estilo.pdf"), "PDF");
        assert_eq!(ext_label("sin"), folio_i18n::tr!("views-canvas-ext-default"));
        assert_eq!(normalise_url(" jsoncanvas.org ").as_deref(), Some("https://jsoncanvas.org"));
        assert_eq!(normalise_url("http://a.b/c").as_deref(), Some("http://a.b/c"));
        assert_eq!(normalise_url("hola mundo"), None);
        assert_eq!(normalise_url("ftp://x.y"), None);
        assert_eq!(domain("https://www.jsoncanvas.org/spec"), "jsoncanvas.org");
    }
}
