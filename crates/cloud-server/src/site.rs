//! Folio in the browser (docs/FOLIO_WEB.md): the files of `--web-dir`, served at the server's own address so that a
//! page from a home server is already next to it, and the permission for Folio's website to call this server.
//! The files are read once, at the start. There is nothing private in them and nothing here looks at who asks.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use sha2::{Digest as _, Sha256};

/// Folio's website and the one to try it. Only they: any other page the person opens must not reach a server of their home.
/// `folio-web.pages.dev` is somebody else's: Cloudflare gave ours the ending `-6wm`.
pub(crate) const WEBSITES: [&str; 2] = ["https://app.folio.com.es", "https://nightly.folio-web-6wm.pages.dev"];

/// `connect-src` is open to other servers: whoever opened the page can say another one.
const CSP: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https:; media-src blob: https:; font-src 'self'; connect-src 'self' https: wss:; manifest-src 'self'; worker-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

struct File {
    bytes: Bytes,
    kind: &'static str,
    tag: HeaderValue,
}

/// The files by their path (`snippets/x/y.js`).
pub(crate) struct Site(HashMap<String, File>);

impl Site {
    pub(crate) fn read(dir: &Path) -> Result<Site> {
        let mut files = HashMap::new();
        let mut left = vec![dir.to_path_buf()];
        while let Some(d) = left.pop() {
            for e in std::fs::read_dir(&d).with_context(|| format!("the web page's folder {}", d.display()))? {
                let p = e?.path();
                if p.is_dir() {
                    left.push(p);
                    continue;
                }
                let name = p.strip_prefix(dir)?.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
                let bytes = Bytes::from(std::fs::read(&p)?);
                let tag = format!("\"{}\"", hex(&Sha256::digest(&bytes)[..12]));
                files.insert(name, File { kind: kind(&p), tag: tag.parse()?, bytes });
            }
        }
        anyhow::ensure!(files.contains_key("index.html"), "there is no index.html in {}", dir.display());
        Ok(Site(files))
    }

    /// `None`: no file of the page is called that.
    fn answer(&self, path: &str, headers: &HeaderMap) -> Option<Response> {
        let path = path.strip_prefix('/')?;
        let f = self.0.get(if path.is_empty() { "index.html" } else { path })?;
        let same = headers.get(header::IF_NONE_MATCH).is_some_and(|t| *t == f.tag);
        let mut r = if same { StatusCode::NOT_MODIFIED.into_response() } else { Body::from(f.bytes.clone()).into_response() };
        let h = r.headers_mut();
        h.insert(header::ETAG, f.tag.clone());
        for (k, v) in [
            (header::CONTENT_TYPE, f.kind),
            // Asked every time, so that nobody is left with last month's Folio.
            (header::CACHE_CONTROL, "no-cache"),
            (header::CONTENT_SECURITY_POLICY, CSP),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ] {
            h.insert(k, HeaderValue::from_static(v));
        }
        if !same {
            h.insert(header::CONTENT_LENGTH, f.bytes.len().into());
        }
        Some(r)
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn kind(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("webmanifest") => "application/manifest+json",
        Some("png") => "image/png",
        Some("wasm") => "application/wasm",
        // It is undone by the page, not by the browser: no `Content-Encoding`.
        Some("gz") => "application/gzip",
        _ => "application/octet-stream",
    }
}

/// Before the rest of the routes: a file of the page, if it is one.
pub(crate) async fn page(State(site): State<Arc<Site>>, req: Request, next: Next) -> Response {
    if matches!(*req.method(), Method::GET | Method::HEAD)
        && let Some(r) = site.answer(req.uri().path(), req.headers())
    {
        return r;
    }
    next.run(req).await
}

/// Lets Folio's website call this server. No cookie is ever used here: a call says who it is with its own token.
pub(crate) async fn website(req: Request, next: Next) -> Response {
    let from = req.headers().get(header::ORIGIN).filter(|o| WEBSITES.iter().any(|w| **o == *w)).cloned();
    let Some(from) = from else { return next.run(req).await };
    let asked = req.method() == Method::OPTIONS && req.headers().contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);
    let wanted = req.headers().get(header::ACCESS_CONTROL_REQUEST_HEADERS).cloned();
    let mut r = if asked { StatusCode::NO_CONTENT.into_response() } else { next.run(req).await };
    let h = r.headers_mut();
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, from);
    h.append(header::VARY, HeaderValue::from_static("origin"));
    if asked {
        h.insert(header::ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE"));
        h.insert(header::ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("7200"));
        // A server of one's own at home with a proper certificate, called from a page on the internet.
        h.insert("access-control-allow-private-network", HeaderValue::from_static("true"));
        if let Some(w) = wanted {
            h.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, w);
        }
    } else {
        h.insert(header::ACCESS_CONTROL_EXPOSE_HEADERS, HeaderValue::from_static("*"));
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_is_served_and_nothing_else() {
        let d = tempfile::tempdir().unwrap();
        assert!(Site::read(d.path()).is_err());
        std::fs::create_dir_all(d.path().join("snippets/a")).unwrap();
        std::fs::write(d.path().join("index.html"), "<p>").unwrap();
        std::fs::write(d.path().join("snippets/a/b.js"), "1").unwrap();
        let s = Site::read(d.path()).unwrap();
        let r = s.answer("/", &HeaderMap::new()).unwrap();
        assert_eq!((r.status(), &r.headers()["content-type"]), (StatusCode::OK, &HeaderValue::from_static("text/html; charset=utf-8")));
        let again = HeaderMap::from_iter([(header::IF_NONE_MATCH, r.headers()["etag"].clone())]);
        assert_eq!(s.answer("/", &again).unwrap().status(), StatusCode::NOT_MODIFIED);
        assert!(s.answer("/snippets/a/b.js", &HeaderMap::new()).is_some());
        for no in ["/snippets", "/../index.html", "/snippets/../index.html", "//index.html", "/health"] {
            assert!(s.answer(no, &HeaderMap::new()).is_none(), "{no}");
        }
    }
}
