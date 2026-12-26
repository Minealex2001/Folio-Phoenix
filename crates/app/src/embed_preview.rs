//! Preview of `embed` / `spotify` blocks: what a web address looks like (title, picture, who).
//!
//! GPUI has no web view, so the old app's iframe becomes a rich card that opens the address in the
//! browser. This file is the part without drawing: reading the address, asking the site, keeping the
//! answer for the session. Nothing is written into the block. The network is only touched from a
//! background task (`PageView::start_embed_loads`) and only when the user allowed it: the setting
//! "Cargar imágenes remotas" (`remote_images`) or the card's own button for that block.
//!
//! Sources (read 2026-12-16):
//! - oEmbed spec: <https://oembed.com/> (a GET on the provider's endpoint with `url` and `format=json`
//!   answers `title`, `author_name`, `provider_name`, `thumbnail_url`, `type`).
//! - YouTube: `https://www.youtube.com/oembed?url=<video url>&format=json`; the thumbnail also lives at
//!   `https://i.ytimg.com/vi/<id>/hqdefault.jpg` (YouTube IFrame / oEmbed docs).
//! - Vimeo: `https://vimeo.com/api/oembed.json?url=<video url>` (developer.vimeo.com, "oEmbed").
//! - Spotify: `https://open.spotify.com/oembed?url=<track, album, episode... url>`
//!   (developer.spotify.com, "Embeds > Using the oEmbed API").
//! - Any other page: Open Graph tags (<https://ogp.me/>): `og:title`, `og:description`, `og:image`,
//!   `og:site_name`, falling back to `<title>`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use web_time::Duration;

use gpui::AppContext as _;
use anyhow::{Result, anyhow, bail};

use crate::attach;
use crate::model::{DocBlock, Kind};
use crate::page::PageView;

/// Download at most this much of a page (the tags we read sit in `<head>`).
const HTML_MAX: usize = 512 * 1024;
const JSON_MAX: usize = 256 * 1024;
const PICTURE_MAX: usize = 6 * 1024 * 1024;
const ICON_MAX: usize = 512 * 1024;
const TIMEOUT: Duration = Duration::from_secs(12);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);

// ------------------------------------------------------------------ what a preview is

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Media {
    Video,
    Audio,
    #[default]
    Web,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Preview {
    pub title: Option<String>,
    /// "YouTube", "Spotify", the site name.
    pub provider: Option<String>,
    /// Author / channel (oEmbed) or description (Open Graph).
    pub detail: Option<String>,
    pub thumbnail_url: Option<String>,
    pub kind: Media,
}

/// The preview and its thumbnail, as the background task brings them.
pub struct Fetched {
    pub preview: Preview,
    /// `None` when the address has no picture or it could not be loaded.
    pub image: Option<Arc<gpui::Image>>,
}

// ------------------------------------------------------------------ addresses

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Service {
    YouTube(String),
    Vimeo,
    Spotify,
    Web,
}

fn path_and_query(url: &str) -> (&str, &str) {
    let rest = url.split_once("://").map_or(url, |x| x.1);
    let after = rest.find(['/', '?', '#']).map_or("", |i| &rest[i..]);
    let after = after.split('#').next().unwrap_or("");
    after.split_once('?').unwrap_or((after, ""))
}

fn is_video_id(s: &str) -> bool {
    s.len() == 11 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The video id of a YouTube address: `watch?v=`, `youtu.be/`, `shorts/`, `embed/`, `live/`, `v/`.
pub fn youtube_id(url: &str) -> Option<String> {
    let host = crate::paste::host_of(url)?.to_ascii_lowercase();
    let (path, query) = path_and_query(url);
    let seg = |p: &str| p.split('/').find(|s| !s.is_empty()).map(str::to_string);
    let id = if host == "youtu.be" {
        seg(path)
    } else if host.ends_with("youtube.com") || host.ends_with("youtube-nocookie.com") {
        let path = path.trim_start_matches('/');
        match path.split_once('/') {
            Some(("shorts" | "embed" | "live" | "v", rest)) => seg(rest),
            _ => query.split('&').find_map(|kv| kv.strip_prefix("v=")).map(str::to_string),
        }
    } else {
        None
    }?;
    is_video_id(&id).then_some(id)
}

pub fn service(url: &str) -> Service {
    let Some(host) = crate::paste::host_of(url).map(str::to_ascii_lowercase) else { return Service::Web };
    if let Some(id) = youtube_id(url) {
        Service::YouTube(id)
    } else if host.ends_with("vimeo.com") {
        Service::Vimeo
    } else if host == "open.spotify.com" || host.ends_with(".spotify.com") {
        Service::Spotify
    } else {
        Service::Web
    }
}

fn pct_encode(s: &str) -> String {
    let mut o = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

/// Debug builds only: `FOLIO_TEST_OEMBED=http://127.0.0.1:<port>` sends the three oEmbed calls to a
/// local server (`/youtube`, `/vimeo`, `/spotify`), so the cards can be tested without internet.
fn test_base() -> Option<String> {
    #[cfg(debug_assertions)]
    {
        std::env::var("FOLIO_TEST_OEMBED").ok().map(|s| s.trim_end_matches('/').to_string())
    }
    #[cfg(not(debug_assertions))]
    {
        None
    }
}

/// The oEmbed request for `url`, when its service has one.
pub fn oembed_endpoint(url: &str, svc: &Service) -> Option<String> {
    let base = test_base();
    let (name, real, shown) = match svc {
        Service::YouTube(id) => ("youtube", "https://www.youtube.com/oembed", format!("https://www.youtube.com/watch?v={id}")),
        Service::Vimeo => ("vimeo", "https://vimeo.com/api/oembed.json", url.to_string()),
        Service::Spotify => ("spotify", "https://open.spotify.com/oembed", url.to_string()),
        Service::Web => return None,
    };
    let at = match &base {
        Some(b) => format!("{b}/{name}"),
        None => real.to_string(),
    };
    Some(format!("{at}?format=json&url={}", pct_encode(&shown)))
}

// ------------------------------------------------------------------ parsing

fn clean(s: &str, max: usize) -> Option<String> {
    let t = decode_entities(s).split_whitespace().collect::<Vec<_>>().join(" ");
    (!t.is_empty()).then(|| t.chars().take(max).collect())
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find(';').filter(|&e| e <= 10);
        let ch = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            n => n
                .strip_prefix("#x")
                .or_else(|| n.strip_prefix("#X"))
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| n.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        });
        match (ch, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The answer of an oEmbed endpoint.
pub fn parse_oembed(json: &str, svc: &Service) -> Result<Preview> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| anyhow!("not JSON: {e}"))?;
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).and_then(|x| clean(x, 300));
    let (kind, name) = match svc {
        Service::YouTube(_) => (Media::Video, "YouTube"),
        Service::Vimeo => (Media::Video, "Vimeo"),
        Service::Spotify => (Media::Audio, "Spotify"),
        Service::Web => (Media::Web, ""),
    };
    let thumbnail_url = s("thumbnail_url").filter(|u| attach::is_http_url(u));
    let p = Preview {
        title: s("title"),
        provider: s("provider_name").or_else(|| (!name.is_empty()).then(|| name.to_string())),
        detail: s("author_name"),
        thumbnail_url,
        kind,
    };
    if p.title.is_none() && p.thumbnail_url.is_none() {
        bail!("the oEmbed answer has no title or picture");
    }
    Ok(p)
}

/// `name="value"` pairs of one tag's text (names lower-cased).
fn attrs(tag: &str) -> Vec<(String, String)> {
    let b = tag.as_bytes();
    let mut i = tag.find(|c: char| c.is_whitespace()).unwrap_or(tag.len());
    let mut out = Vec::new();
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let s = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'/' {
            i += 1;
        }
        let name = tag[s..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            let val = if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                let from = i + 1;
                let to = b[from..].iter().position(|&c| c == q).map_or(b.len(), |p| from + p);
                i = (to + 1).min(b.len());
                &tag[from..to]
            } else {
                let from = i;
                while i < b.len() && !b[i].is_ascii_whitespace() {
                    i += 1;
                }
                &tag[from..i]
            };
            if !name.is_empty() {
                out.push((name, val.to_string()));
            }
        } else if i == s {
            i += 1;
        }
    }
    out
}

/// `href` resolved against the page it was found in (http and https only).
pub fn resolve(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    let scheme = base.split_once("://")?.0;
    let rest = &base[scheme.len() + 3..];
    let origin_len = scheme.len() + 3 + rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let origin = &base[..origin_len];
    let abs = if href.starts_with("https://") || href.starts_with("http://") {
        href.to_string()
    } else if let Some(r) = href.strip_prefix("//") {
        format!("{scheme}://{r}")
    } else if href.starts_with('/') {
        format!("{origin}{href}")
    } else if href.is_empty() || href.contains(':') {
        return None;
    } else {
        let path = base[origin_len..].split(['?', '#']).next().unwrap_or("");
        let dir = path.rfind('/').map_or("/", |i| &path[..=i]);
        format!("{origin}{dir}{href}")
    };
    attach::is_http_url(&abs).then_some(abs)
}

/// Open Graph tags (or `<title>`) of an HTML page found at `base`.
pub fn parse_html(html: &str, base: &str) -> Preview {
    let lower = html.to_ascii_lowercase();
    let mut meta: HashMap<String, String> = HashMap::new();
    let mut from = 0;
    while let Some(i) = lower[from..].find("<meta") {
        let start = from + i + 5;
        let Some(len) = html[start..].find('>') else { break };
        from = start + len;
        let a = attrs(&html[start - 1..from]);
        let get = |k: &str| a.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        if let (Some(key), Some(content)) = (get("property").or_else(|| get("name")), get("content")) {
            meta.entry(key.trim().to_ascii_lowercase()).or_insert_with(|| content.to_string());
        }
    }
    let m = |keys: &[&str], max| keys.iter().find_map(|k| meta.get(*k).and_then(|v| clean(v, max)));
    let title = m(&["og:title", "twitter:title"], 200).or_else(|| {
        let i = lower.find("<title")?;
        let s = i + html[i..].find('>')? + 1;
        let e = s + lower[s..].find("</title")?;
        clean(&html[s..e], 200)
    });
    let og_type = meta.get("og:type").map(|t| t.to_ascii_lowercase()).unwrap_or_default();
    Preview {
        title,
        provider: m(&["og:site_name"], 80),
        detail: m(&["og:description", "description", "twitter:description"], 300),
        thumbnail_url: ["og:image", "og:image:url", "og:image:secure_url", "twitter:image"]
            .iter()
            .find_map(|k| meta.get(*k))
            .and_then(|u| resolve(base, &decode_entities(u))),
        kind: if og_type.starts_with("video") {
            Media::Video
        } else if og_type.starts_with("music") {
            Media::Audio
        } else {
            Media::Web
        },
    }
}

// ------------------------------------------------------------------ network

fn get(url: &str, accept: &str, max: usize) -> Result<Vec<u8>> {
    if !attach::is_http_url(url) {
        bail!("only http and https addresses can be loaded");
    }
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder().timeout_global(Some(TIMEOUT)).timeout_connect(Some(CONNECT_TIMEOUT)).max_redirects(4).user_agent("Folio").build(),
    );
    let resp = agent.get(url).header("Accept", accept).call().map_err(|e| anyhow!("request failed: {e}"))?;
    let mut buf = Vec::new();
    resp.into_body().into_reader().take(max as u64).read_to_end(&mut buf).map_err(|e| anyhow!("read failed: {e}"))?;
    Ok(buf)
}

fn host_for_log(url: &str) -> String {
    crate::paste::host_of(url.trim()).unwrap_or("").to_string()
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

/// What a bookmark keeps of its web, asked once.
pub struct Kept {
    pub preview: Preview,
    /// The bytes of its picture and of its icon.
    pub image: Option<Vec<u8>>,
    pub icon: Option<Vec<u8>>,
}

/// Blocking: run it off the UI thread.
pub fn keep(url: &str) -> Result<Kept> {
    let url = url.trim();
    let (preview, icon) = ask(url)?;
    let bytes = |u: Option<String>, max| u.and_then(|u| get(&u, "image/*", max).ok()).filter(|b| attach::loaded_from_bytes(b.clone()).is_ok());
    let image = bytes(preview.thumbnail_url.clone(), PICTURE_MAX);
    let icon = bytes(icon.or_else(|| resolve(url, "/favicon.ico")), ICON_MAX);
    Ok(Kept { preview, image, icon })
}

/// The address of the icon a page says it has, the largest one.
fn icon_of(html: &str, base: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut best: Option<(u32, String)> = None;
    let mut from = 0;
    while let Some(i) = lower[from..].find("<link") {
        let start = from + i + 5;
        let Some(len) = html[start..].find('>') else { break };
        from = start + len;
        let a = attrs(&html[start - 1..from]);
        let get = |k: &str| a.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        let rel = get("rel").unwrap_or_default().to_ascii_lowercase();
        if !rel.split_whitespace().any(|r| r == "icon" || r == "apple-touch-icon") {
            continue;
        }
        let Some(href) = get("href").and_then(|v| resolve(base, &decode_entities(v))) else { continue };
        let said = get("sizes").and_then(|s| s.split(['x', 'X']).next()?.trim().parse().ok());
        let size = said.unwrap_or(if rel.contains("apple") { 180 } else { 16 });
        if best.as_ref().is_none_or(|b| size > b.0) {
            best = Some((size, href));
        }
    }
    best.map(|b| b.1)
}

/// The preview of `url` and the address of its icon.
fn ask(url: &str) -> Result<(Preview, Option<String>)> {
    let t0 = web_time::Instant::now();
    let mut icon = None;
    let svc = service(url);
    let from_oembed = oembed_endpoint(url, &svc).and_then(|ep| {
        get(&ep, "application/json", JSON_MAX)
            .and_then(|b| parse_oembed(&String::from_utf8_lossy(&b), &svc))
            .map_err(|e| crate::diag::warn("embed: oEmbed request failed", &[("host", crate::diag::text(host_for_log(&ep))), ("error", crate::diag::err(&e))]))
            .ok()
    });
    let mut preview = match (from_oembed, &svc) {
        (Some(p), _) => p,
        (None, Service::YouTube(_)) => Preview { provider: Some("YouTube".into()), kind: Media::Video, ..Preview::default() },
        (None, _) => {
            let body = get(url, "text/html,application/xhtml+xml", HTML_MAX).inspect_err(|e| {
                crate::diag::warn("embed: could not load a preview", &[("host", crate::diag::text(host_for_log(url))), ("error", crate::diag::err(e)), ("ms", crate::diag::since(t0))]);
            })?;
            let html = String::from_utf8_lossy(&body);
            icon = icon_of(&html, url);
            let mut p = parse_html(&html, url);
            match svc {
                Service::Vimeo => p.kind = Media::Video,
                Service::Spotify => p.kind = Media::Audio,
                _ => {}
            }
            p
        }
    };
    if let Service::YouTube(id) = &svc
        && preview.thumbnail_url.is_none()
    {
        preview.thumbnail_url = Some(format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"));
    }
    Ok((preview, icon))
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

    #[test]
    fn the_largest_icon_of_a_page() {
        let html = r#"<head><link rel="stylesheet" href="a.css"><link rel="shortcut icon" href="/f.ico"><LINK REL='icon' sizes='96x96' href='img/f.png?a=1&amp;b=2'><link rel=icon sizes=32x32 href=/g.png></head>"#;
        assert_eq!(icon_of(html, "https://a.example/b/c").as_deref(), Some("https://a.example/b/img/f.png?a=1&b=2"));
        assert_eq!(icon_of("<link rel=preload href=x>", "https://a.example"), None);
    }
    use std::io::Write;
    use std::net::TcpListener;

    #[test]
    fn youtube_ids_from_every_form() {
        let id = Some("dQw4w9WgXcQ".to_string());
        for u in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://youtube.com/watch?feature=share&v=dQw4w9WgXcQ&t=3",
            "https://m.youtube.com/watch?v=dQw4w9WgXcQ#x",
            "https://youtu.be/dQw4w9WgXcQ?si=abc",
            "https://www.youtube.com/shorts/dQw4w9WgXcQ",
            "https://www.youtube.com/embed/dQw4w9WgXcQ?start=2",
            "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ",
            "https://www.youtube.com/live/dQw4w9WgXcQ?feature=share",
        ] {
            assert_eq!(youtube_id(u), id, "{u}");
        }
        for u in ["https://www.youtube.com/", "https://www.youtube.com/watch?v=short", "https://example.com/watch?v=dQw4w9WgXcQ", "https://www.youtube.com/@canal"] {
            assert_eq!(youtube_id(u), None, "{u}");
        }
        assert_eq!(service("https://youtu.be/dQw4w9WgXcQ"), Service::YouTube("dQw4w9WgXcQ".into()));
        assert_eq!(service("https://vimeo.com/76979871"), Service::Vimeo);
        assert_eq!(service("https://open.spotify.com/track/1"), Service::Spotify);
        assert_eq!(service("https://example.com/embed/dQw4w9WgXcQ"), Service::Web);
    }

    #[test]
    fn oembed_requests_carry_the_encoded_address() {
        let ep = oembed_endpoint("https://youtu.be/dQw4w9WgXcQ", &service("https://youtu.be/dQw4w9WgXcQ")).unwrap();
        if test_base().is_none() {
            assert_eq!(ep, "https://www.youtube.com/oembed?format=json&url=https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3DdQw4w9WgXcQ");
        }
        assert!(oembed_endpoint("https://example.com", &Service::Web).is_none());
    }

    #[test]
    fn oembed_answers() {
        let j = r#"{"title":"Una &amp; otra","author_name":"Canal","provider_name":"YouTube","thumbnail_url":"https://i.ytimg.com/vi/x/hqdefault.jpg","type":"video"}"#;
        let p = parse_oembed(j, &Service::YouTube("dQw4w9WgXcQ".into())).unwrap();
        assert_eq!((p.title.as_deref(), p.detail.as_deref(), p.kind), (Some("Una & otra"), Some("Canal"), Media::Video));
        let p = parse_oembed(r#"{"title":"Tema","thumbnail_url":"javascript:x"}"#, &Service::Spotify).unwrap();
        assert_eq!((p.provider.as_deref(), p.thumbnail_url, p.kind), (Some("Spotify"), None, Media::Audio));
        assert!(parse_oembed("{}", &Service::Vimeo).is_err());
        assert!(parse_oembed("<html>", &Service::Vimeo).is_err());
    }

    #[test]
    fn open_graph_tags_in_any_order_and_quote() {
        let html = r#"<html><head><title> Titulo
            viejo </title>
            <meta content='Mi "título"' property="og:title">
            <META name="description" content="Desc normal">
            <meta property=og:description content="Resumen &#233;l &amp; ella">
            <meta property="og:image" content="/img/a.png?x=1&amp;y=2">
            <meta property="og:site_name" content="Sitio">
            <meta property="og:type" content="video.other"/>
            </head><body><meta property="og:title" content="no"></body>"#;
        let p = parse_html(html, "https://ex.com/a/b.html?q=1");
        assert_eq!(p.title.as_deref(), Some("Mi \"título\""));
        assert_eq!(p.detail.as_deref(), Some("Resumen él & ella"));
        assert_eq!(p.thumbnail_url.as_deref(), Some("https://ex.com/img/a.png?x=1&y=2"));
        assert_eq!((p.provider.as_deref(), p.kind), (Some("Sitio"), Media::Video));
        // Only <title>.
        let p = parse_html("<title>Solo título</title>", "https://ex.com");
        assert_eq!((p.title.as_deref(), p.thumbnail_url), (Some("Solo título"), None));
        // Nothing.
        assert_eq!(parse_html("<p>hola</p>", "https://ex.com"), Preview::default());
    }

    #[test]
    fn relative_pictures_resolve_and_only_http_survives() {
        assert_eq!(resolve("https://a.com/x/y.html", "z.png").as_deref(), Some("https://a.com/x/z.png"));
        assert_eq!(resolve("https://a.com/x/y.html", "//cdn.b.com/i.jpg").as_deref(), Some("https://cdn.b.com/i.jpg"));
        assert_eq!(resolve("http://a.com", "/i.jpg").as_deref(), Some("http://a.com/i.jpg"));
        assert_eq!(resolve("https://a.com/", "data:image/png;base64,xx"), None);
        assert_eq!(resolve("https://a.com/", "javascript:1"), None);
    }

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
