//! Downloading: GET with redirects followed by hand (each hop checked again), a size cap, a timeout, no cookies.

use crate::guard::{LocalHost, SafeResolver, check_url_with};
use crate::{MAX_BYTES, MAX_REDIRECTS, TIMEOUT, USER_AGENT, WebError};
use web_time::{Duration, Instant};
use ureq::Agent;
use ureq::unversioned::transport::DefaultConnector;
use url::Url;

pub struct Fetched {
    /// Final URL, after redirects.
    pub url: Url,
    pub mime: String,
    pub charset: Option<String>,
    pub body: Vec<u8>,
}

fn map_err(e: ureq::Error) -> WebError {
    match e {
        ureq::Error::Timeout(_) => WebError::Network(folio_i18n::tr!("net-web-net-timeout")),
        ureq::Error::HostNotFound => WebError::Network(folio_i18n::tr!("net-web-net-no-host")),
        ureq::Error::BodyExceedsLimit(_) => WebError::TooBig,
        ureq::Error::Other(b) => match b.downcast_ref::<LocalHost>() {
            Some(l) => WebError::Local { host: l.0.clone() },
            None => WebError::Network(folio_i18n::tr!("net-web-net-failed")),
        },
        ureq::Error::Io(ref io) if io.kind() == std::io::ErrorKind::TimedOut => WebError::Network(folio_i18n::tr!("net-web-net-timeout")),
        ureq::Error::Io(ref io) => match io.get_ref().and_then(|i| i.downcast_ref::<LocalHost>()) {
            Some(l) => WebError::Local { host: l.0.clone() },
            None => WebError::Network(folio_i18n::tr!("net-web-net-failed")),
        },
        _ => WebError::Network(folio_i18n::tr!("net-web-net-failed")),
    }
}

/// `(mime, charset)` from a `Content-Type` value.
fn content_type(v: &str) -> (String, Option<String>) {
    let mut parts = v.split(';');
    let mime = parts.next().unwrap_or("").trim().to_ascii_lowercase();
    let charset = parts
        .filter_map(|p| p.trim().strip_prefix("charset=").or_else(|| p.trim().strip_prefix("Charset=")))
        .map(|c| c.trim_matches('"').trim().to_string())
        .next();
    (mime, charset)
}

pub fn get(raw: &str, accept: &str, cancel: &dyn Fn() -> bool) -> Result<Fetched, WebError> {
    get_with(raw, accept, cancel, false)
}

pub(crate) fn get_with(raw: &str, accept: &str, cancel: &dyn Fn() -> bool, allow_loopback: bool) -> Result<Fetched, WebError> {
    get_within(raw, accept, cancel, &Limits { bytes: MAX_BYTES, time: TIMEOUT, allow_loopback, keep_https: false })
}

/// The bytes of a picture some page shows (its address may come from anywhere: the same rules as for any page,
/// and an `https` one never ends in `http`). `allow_loopback`: tests that play the web with a local server.
pub fn picture(raw: &str, bytes: u64, time: Duration, allow_loopback: bool) -> Result<Vec<u8>, WebError> {
    get_within(raw, "image/*", &|| false, &Limits { bytes, time, allow_loopback, keep_https: true }).map(|f| f.body)
}

struct Limits {
    bytes: u64,
    time: Duration,
    allow_loopback: bool,
    keep_https: bool,
}

fn get_within(raw: &str, accept: &str, cancel: &dyn Fn() -> bool, limits: &Limits) -> Result<Fetched, WebError> {
    let allow_loopback = limits.allow_loopback;
    let started = Instant::now();
    let mut url = check_url_with(raw, allow_loopback)?;
    let first_host = url.host_str().unwrap_or("").to_string();
    let mut redirects = 0usize;
    let result = (|| loop {
        if cancel() {
            return Err(WebError::Cancelled);
        }
        let left = limits.time.checked_sub(started.elapsed()).filter(|d| *d > Duration::ZERO);
        let Some(left) = left else {
            return Err(WebError::Network(folio_i18n::tr!("net-web-net-timeout")));
        };
        // ponytail: one agent per hop (no connection reuse); redirects are few and each hop is re-checked anyway.
        let config = Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(left))
            .user_agent(USER_AGENT)
            .build();
        let agent = Agent::with_parts(config, DefaultConnector::default(), SafeResolver { allow_loopback });
        let mut resp = agent.get(url.as_str()).header("Accept", accept).call().map_err(map_err)?;
        let status = resp.status().as_u16();
        if (300..400).contains(&status) && status != 304 {
            let loc = resp.headers().get("location").and_then(|v| v.to_str().ok()).map(str::to_string);
            let Some(loc) = loc else { return Err(WebError::Status(status)) };
            redirects += 1;
            if redirects > MAX_REDIRECTS {
                return Err(WebError::Redirects);
            }
            let next = url.join(&loc).map_err(|_| WebError::BadUrl)?;
            if limits.keep_https && url.scheme() == "https" && next.scheme() != "https" {
                return Err(WebError::BadUrl);
            }
            url = check_url_with(next.as_str(), allow_loopback)?;
            continue;
        }
        if status >= 400 || status == 304 {
            return Err(WebError::Status(status));
        }
        if cancel() {
            return Err(WebError::Cancelled);
        }
        let ct = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let (mime, charset) = content_type(&ct);
        let body = resp.body_mut().with_config().limit(limits.bytes).read_to_vec().map_err(map_err)?;
        return Ok((status, Fetched { url, mime, charset, body }));
    })();
    let ms = folio_log::ms(started.elapsed());
    match &result {
        Ok((status, f)) => folio_log::info(
            "web: fetched",
            &[
                ("host", folio_log::text(f.url.host_str().unwrap_or(""))),
                ("status", (*status).into()),
                ("bytes", (f.body.len() as u64).into()),
                ("redirects", (redirects as u64).into()),
                ("ms", ms),
            ],
        ),
        Err(e) => folio_log::warn(
            "web: fetch failed",
            &[("host", folio_log::text(&first_host)), ("redirects", (redirects as u64).into()), ("reason", folio_log::err(e)), ("ms", ms)],
        ),
    }
    result.map(|(_, f)| f)
}

/// Decodes with the header charset, then `<meta charset>` (looked for in the first 2 KB), default UTF-8.
pub(crate) fn decode(f: &Fetched) -> String {
    let label = f.charset.clone().or_else(|| sniff_meta_charset(&f.body));
    let enc = label.and_then(|l| encoding_rs::Encoding::for_label(l.as_bytes())).unwrap_or(encoding_rs::UTF_8);
    enc.decode(&f.body).0.into_owned()
}

fn sniff_meta_charset(body: &[u8]) -> Option<String> {
    let head = String::from_utf8_lossy(&body[..body.len().min(2048)]).to_ascii_lowercase();
    let i = head.find("charset")? + "charset".len();
    let rest = head[i..].trim_start().strip_prefix('=')?.trim_start().trim_start_matches(['"', '\'']);
    let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ':' || c == '.')).unwrap_or(rest.len());
    (end > 0).then(|| rest[..end].to_string())
}

pub fn page(raw: &str, cancel: &dyn Fn() -> bool) -> Result<crate::article::Article, WebError> {
    page_with(raw, cancel, false)
}

pub(crate) fn page_with(raw: &str, cancel: &dyn Fn() -> bool, allow_loopback: bool) -> Result<crate::article::Article, WebError> {
    let f = get_with(raw, "text/html,application/xhtml+xml;q=0.9,*/*;q=0.1", cancel, allow_loopback)?;
    if !matches!(f.mime.as_str(), "text/html" | "application/xhtml+xml") {
        return Err(WebError::NotHtml { mime: f.mime });
    }
    let html = decode(&f);
    Ok(crate::article::extract(&html, &f.url))
}

pub fn image(raw: &str, cancel: &dyn Fn() -> bool) -> Result<(Vec<u8>, String), WebError> {
    image_with(raw, cancel, false)
}

pub(crate) fn image_with(raw: &str, cancel: &dyn Fn() -> bool, allow_loopback: bool) -> Result<(Vec<u8>, String), WebError> {
    let f = get_with(raw, "image/png,image/jpeg,image/gif,image/webp,image/svg+xml,image/avif", cancel, allow_loopback)?;
    if !matches!(f.mime.as_str(), "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/svg+xml" | "image/avif") {
        return Err(WebError::NotHtml { mime: f.mime });
    }
    Ok((f.body, f.mime))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Serves `route(path) -> (status line + headers, body)` on 127.0.0.1 until the test ends.
    fn serve(route: fn(&str) -> (String, Vec<u8>)) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { break };
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (head, body) = route(&path);
                let _ = s.write_all(format!("HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
                let _ = s.write_all(&body);
            }
        });
        base
    }

    fn no() -> bool {
        false
    }

    fn route(p: &str) -> (String, Vec<u8>) {
        let html = |h: &str| ("200 OK\r\nContent-Type: text/html; charset=utf-8".to_string(), h.as_bytes().to_vec());
        match p {
            "/loop" => ("302 Found\r\nLocation: /loop".into(), vec![]),
            "/rel" => ("301 Moved\r\nLocation: /final".into(), vec![]),
            "/final" => html("<html><head><title>T</title></head><body><p>hola</p></body></html>"),
            "/evil" => ("302 Found\r\nLocation: http://10.0.0.1/secret".into(), vec![]),
            "/evil2" => ("302 Found\r\nLocation: file:///etc/passwd".into(), vec![]),
            "/big" => ("200 OK\r\nContent-Type: text/html".into(), vec![b'a'; (MAX_BYTES + 10) as usize]),
            "/pdf" => ("200 OK\r\nContent-Type: application/pdf".into(), b"%PDF".to_vec()),
            "/latin" => ("200 OK\r\nContent-Type: text/html".into(), b"<html><head><meta charset=\"iso-8859-1\"><title>Ca\xf1\xf3n</title></head><body><p>ni\xf1o</p></body></html>".to_vec()),
            "/img" => ("200 OK\r\nContent-Type: image/png".into(), vec![1, 2, 3]),
            "/403" => ("403 Forbidden".into(), vec![]),
            "/429" => ("429 Too Many Requests".into(), vec![]),
            _ => ("404 Not Found".into(), vec![]),
        }
    }

    #[test]
    fn real_get_blocks_loopback() {
        assert!(matches!(get("http://127.0.0.1:1/", "*/*", &no), Err(WebError::Local { .. })));
    }

    #[test]
    fn redirects_and_guards() {
        let b = serve(route);
        let g = |p: &str| get_with(&format!("{b}{p}"), "*/*", &no, true);
        assert_eq!(g("/rel").unwrap().url.path(), "/final");
        assert_eq!(g("/loop").err(), Some(WebError::Redirects));
        assert!(matches!(g("/evil"), Err(WebError::Local { .. })));
        assert_eq!(g("/evil2").err(), Some(WebError::BadUrl));
        assert_eq!(g("/403").err(), Some(WebError::Status(403)));
        assert_eq!(g("/429").err(), Some(WebError::Status(429)));
        assert_eq!(g("/nope").err(), Some(WebError::Status(404)));
        assert_eq!(get_with(&format!("{b}/rel"), "*/*", &|| true, true).err(), Some(WebError::Cancelled));
    }

    #[test]
    fn size_cap_mime_and_charset() {
        let b = serve(route);
        assert_eq!(get_with(&format!("{b}/big"), "*/*", &no, true).err(), Some(WebError::TooBig));
        assert!(matches!(page_with(&format!("{b}/pdf"), &no, true), Err(WebError::NotHtml { .. })));
        let a = page_with(&format!("{b}/latin"), &no, true).unwrap();
        assert_eq!(a.title, "Cañón");
        assert!(a.markdown.contains("niño"), "{}", a.markdown);
        assert_eq!(image_with(&format!("{b}/img"), &no, true).unwrap().1, "image/png");
        assert!(matches!(image_with(&format!("{b}/final"), &no, true), Err(WebError::NotHtml { .. })));
    }

    #[test]
    fn content_type_parse() {
        assert_eq!(content_type("Text/HTML; Charset=\"ISO-8859-1\""), ("text/html".into(), Some("ISO-8859-1".into())));
        assert_eq!(content_type("image/png"), ("image/png".into(), None));
    }
}
