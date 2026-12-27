//! What a web address looks like: its title, its picture, who made it, its icon. For the embeds and the bookmarks.
//!
//! Blocking. Whoever asks decides when the network may be touched.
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

use std::collections::HashMap;
use std::io::Read;

use anyhow::{Result, anyhow, bail};
use web_time::Duration;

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
    let host = host_of(url)?.to_ascii_lowercase();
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
    let Some(host) = host_of(url).map(str::to_ascii_lowercase) else { return Service::Web };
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
    let thumbnail_url = s("thumbnail_url").filter(|u| is_http_url(u));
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
    is_http_url(&abs).then_some(abs)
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
    if !is_http_url(url) {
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

/// The bytes of the picture at `url`. Blocking.
pub fn picture(url: &str) -> Result<Vec<u8>> {
    get(url, "image/*", PICTURE_MAX)
}

/// An address typed by the user: `http(s)` as is, a bare `host.tld/path` gets `https://`.
pub fn typed_address(s: &str) -> Option<String> {
    let s = s.trim();
    if is_http_url(s) {
        return Some(s.to_string());
    }
    let bare = !s.is_empty() && !s.contains("://") && !s.chars().any(char::is_whitespace) && s.split('/').next().is_some_and(|h| h.contains('.') && !h.starts_with('.') && !h.ends_with('.'));
    bare.then(|| format!("https://{s}"))
}

pub fn host_for_log(url: &str) -> String {
    host_of(url.trim()).unwrap_or("").to_string()
}

/// What a bookmark keeps of its web, asked once.
pub struct Kept {
    pub preview: Preview,
    /// The bytes of its picture and of its icon.
    pub image: Option<Vec<u8>>,
    pub icon: Option<Vec<u8>>,
}

/// Blocking: run it off the UI thread.
/// `good`: whether the bytes are a picture that can be shown.
pub fn keep(url: &str, good: impl Fn(&[u8]) -> bool) -> Result<Kept> {
    let url = url.trim();
    let (preview, icon) = ask(url)?;
    let bytes = |u: Option<String>, max| u.and_then(|u| get(&u, "image/*", max).ok()).filter(|b| good(b));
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
pub fn ask(url: &str) -> Result<(Preview, Option<String>)> {
    let t0 = web_time::Instant::now();
    let mut icon = None;
    let svc = service(url);
    let from_oembed = oembed_endpoint(url, &svc).and_then(|ep| {
        get(&ep, "application/json", JSON_MAX)
            .and_then(|b| parse_oembed(&String::from_utf8_lossy(&b), &svc))
            .map_err(|e| folio_log::warn("embed: oEmbed request failed", &[("host", folio_log::text(host_for_log(&ep))), ("error", folio_log::err(&e))]))
            .ok()
    });
    let mut preview = match (from_oembed, &svc) {
        (Some(p), _) => p,
        (None, Service::YouTube(_)) => Preview { provider: Some("YouTube".into()), kind: Media::Video, ..Preview::default() },
        (None, _) => {
            let body = get(url, "text/html,application/xhtml+xml", HTML_MAX).inspect_err(|e| {
                folio_log::warn("embed: could not load a preview", &[("host", folio_log::text(host_for_log(url))), ("error", folio_log::err(e)), ("ms", folio_log::since(t0))]);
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

pub fn is_http_url(url: &str) -> bool {
    let u = url.trim();
    let l = u.get(..8).unwrap_or(u).to_ascii_lowercase();
    (l.starts_with("http://") || l.starts_with("https://")) && !u.chars().any(char::is_whitespace)
}

/// Host name of an http(s) URL, without port or credentials.
pub fn host_of(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?;
    let host = if authority.starts_with('[') {
        authority.split(']').next().map(|h| &authority[..h.len() + 1])?
    } else {
        authority.split(':').next()?
    };
    Some(host)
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
}
