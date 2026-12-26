//! Preview of `embed` / `spotify` blocks: what a web address looks like (title, picture, who).
//!
//! GPUI has no web view, so the old app's iframe becomes a rich card that opens the address in the
//! browser. This file is the part without drawing: reading the address, asking the site, keeping the
//! answer for the session. Nothing is written into the block. The network is only touched from a
//! background task (`PageView::start_embed_loads`) and only when the user allowed it: the setting
//! "Cargar imágenes remotas" (`remote_images`) or the card's own button for that block.
//! What the web answers is read in `folio_web::preview`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use gpui::AppContext as _;

pub use folio_web::preview::{Kept, Media, Preview, oembed_endpoint, parse_html, parse_oembed, service};
use folio_web::preview::{ask, host_for_log};

use crate::attach;
use crate::model::{DocBlock, Kind};
use crate::page::PageView;

/// The preview and its thumbnail, as the background task brings them.
pub struct Fetched {
    pub preview: Preview,
    /// `None` when the address has no picture or it could not be loaded.
    pub image: Option<Arc<gpui::Image>>,
}

/// Ask the site about `url` and bring its thumbnail (through the picture cache). Blocking: run it
/// off the UI thread.
pub fn load(url: &str, cache_dir: Option<&Path>) -> Result<Fetched> {
    let t0 = web_time::Instant::now();
    let url = url.trim();
    let preview = ask(url)?.0;
    let image = preview.thumbnail_url.as_deref().and_then(|t| attach::fetch_remote(t, cache_dir).ok()).map(|l| l.image);
    crate::diag::debug(
        "embed: preview loaded",
        &[("host", crate::diag::text(host_for_log(url))), ("title", preview.title.is_some().into()), ("thumbnail", image.is_some().into()), ("ms", crate::diag::since(t0))],
    );
    Ok(Fetched { preview, image })
}

/// What a bookmark keeps of its web. Blocking: run it off the UI thread.
pub fn keep(url: &str) -> Result<Kept> {
    folio_web::preview::keep(url, |b| attach::loaded_from_bytes(b.to_vec()).is_ok())
}

// ------------------------------------------------------------------ session state

pub struct Ready {
    pub preview: Preview,
    pub image: Option<Arc<gpui::Image>>,
}

#[derive(Clone)]
pub enum State {
    Loading,
    Ready(Arc<Ready>),
    Failed,
}

#[derive(Default)]
struct Store {
    states: HashMap<String, State>,
    pending: Vec<String>,
}

thread_local! {
    // Only the UI thread touches it: the background task returns its result and `finish` stores it.
    static STORE: RefCell<Store> = RefCell::new(Store::default());
}

pub fn state(url: &str) -> Option<State> {
    STORE.with(|s| s.borrow().states.get(url).cloned())
}

/// Mark `url` as loading (once) and queue it; the page starts the download after the frame.
pub fn request(url: &str) {
    STORE.with(|s| {
        let mut s = s.borrow_mut();
        if !s.states.contains_key(url) {
            s.states.insert(url.to_string(), State::Loading);
            s.pending.push(url.to_string());
        }
    });
}

pub fn has_pending() -> bool {
    STORE.with(|s| !s.borrow().pending.is_empty())
}

fn take_pending() -> Vec<String> {
    STORE.with(|s| std::mem::take(&mut s.borrow_mut().pending))
}

fn finish(url: &str, r: Result<Fetched, String>) {
    let st = match r {
        Ok(f) => State::Ready(Arc::new(Ready { preview: f.preview, image: f.image })),
        Err(_) => State::Failed,
    };
    STORE.with(|s| s.borrow_mut().states.insert(url.to_string(), st));
}

// ------------------------------------------------------------------ heights

/// Height of the card (without margins) for each look; the list measures with these.
pub const THUMB_W: f32 = 440.;
/// 16:9 at `THUMB_W`; the card's text strip adds `STRIP_H` and the border 2.
pub const THUMB_H: f32 = 248.;
pub const STRIP_H: f32 = 60.;
pub const PREVIEW_H: f32 = THUMB_H + STRIP_H + 2.;
/// A card with text only: no thumbnail, or the one that asks for permission.
pub const TEXT_H: f32 = 76.;
pub const COMPACT_H: f32 = 56.;

/// What the web of `url` calls itself.
pub fn title(url: &str) -> Option<String> {
    ask(url).ok()?.0.title.filter(|t| !t.trim().is_empty())
}

/// What the card of `url` is, from what is known now (the list model uses this too).
pub fn height(url: &str) -> f32 {
    if !attach::is_http_url(url) {
        return COMPACT_H;
    }
    match state(url) {
        Some(State::Loading) => PREVIEW_H,
        Some(State::Ready(r)) if r.preview.thumbnail_url.is_some() => PREVIEW_H,
        Some(State::Ready(_)) => TEXT_H,
        Some(State::Failed) => COMPACT_H,
        None => TEXT_H,
    }
}

pub fn block_url(b: &DocBlock) -> String {
    b.extra.get("url").and_then(|v| v.as_str()).unwrap_or("").trim().to_string()
}

fn is_embed(b: &DocBlock) -> bool {
    matches!(&b.kind, Kind::Other(n) if matches!(&**n, "embed" | "spotify"))
}

impl PageView {
    /// Start the downloads queued by the cards drawn in the last frame.
    pub(crate) fn start_embed_loads(&mut self, cx: &mut gpui::Context<Self>) {
        for url in take_pending() {
            let cache = self.ext.cache_dir.clone();
            self.embed_changed(&url);
            cx.spawn(async move |this, cx| {
                let u = url.clone();
                let result = cx.background_spawn(async move { load(&u, cache.as_deref()).map_err(|e| format!("{e:#}")) }).await;
                this.update(cx, |p, cx| {
                    finish(&url, result);
                    p.embed_changed(&url);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    /// "Cargar vista previa": this address only, this session.
    pub(crate) fn allow_embed(&mut self, url: String, cx: &mut gpui::Context<Self>) {
        self.ext.remote_allowed.insert(url.clone());
        request(&url);
        self.start_embed_loads(cx);
    }

    /// "Reintentar" after a failure.
    pub(crate) fn retry_embed(&mut self, url: String, cx: &mut gpui::Context<Self>) {
        STORE.with(|s| s.borrow_mut().states.remove(&url));
        self.allow_embed(url, cx);
    }

    /// The cards of `url` changed height.
    fn embed_changed(&mut self, url: &str) {
        self.rows_dirty = true;
        let ixs: Vec<usize> = self.visible.iter().copied().filter(|&i| is_embed(&self.doc.blocks[i]) && block_url(&self.doc.blocks[i]) == url).collect();
        for i in ixs {
            self.remeasure_block(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn heights_follow_the_state() {
        assert_eq!(height(""), COMPACT_H);
        assert_eq!(height("file:///x"), COMPACT_H);
        let u = "https://unknown.example/heights";
        assert_eq!(height(u), TEXT_H);
        request(u);
        assert_eq!(height(u), PREVIEW_H);
        assert!(has_pending());
        assert_eq!(take_pending(), [u]);
        finish(u, Err("x".into()));
        assert_eq!(height(u), COMPACT_H);
        finish(u, Ok(Fetched { preview: Preview { title: Some("t".into()), ..Preview::default() }, image: None }));
        assert_eq!(height(u), TEXT_H);
        finish(u, Ok(Fetched { preview: Preview { thumbnail_url: Some("https://x/i.png".into()), ..Preview::default() }, image: None }));
        assert_eq!(height(u), PREVIEW_H);
    }

    fn serve(routes: Vec<(&'static str, &'static str, Vec<u8>)>) -> (String, std::thread::JoinHandle<()>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let h = std::thread::spawn(move || {
            for _ in 0..routes.len() {
                let Ok((mut s, _)) = l.accept() else { return };
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (ct, body) = routes.iter().find(|r| path.starts_with(r.0)).map(|r| (r.1, r.2.clone())).unwrap_or(("text/plain", Vec::new()));
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(&body);
            }
        });
        (base, h)
    }

    #[test]
    fn a_page_is_read_from_the_network_with_its_picture() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(32u32.to_be_bytes());
        png.extend(18u32.to_be_bytes());
        png.extend([8, 2, 0, 0, 0]);
        let html = br#"<head><meta property="og:title" content="Pagina de prueba"><meta property="og:image" content="/i.png"></head>"#.to_vec();
        let (base, h) = serve(vec![("/page", "text/html", html), ("/i.png", "image/png", png)]);
        let dir = tempfile::tempdir().unwrap();
        let f = load(&format!("{base}/page"), Some(dir.path())).unwrap();
        assert_eq!(f.preview.title.as_deref(), Some("Pagina de prueba"));
        assert!(f.image.is_some());
        h.join().unwrap();
        // A refused connection is an error, not a hang.
        assert!(load("http://127.0.0.1:9/x", None).is_err());
        assert!(load("file:///c:/x", None).is_err());
    }
}
