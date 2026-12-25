//! A passkey through the server's page in the person's browser (server side: `folio-cloud`, `desktop.rs`),
//! as RFC 8252 (native apps) says: PKCE, a loopback redirect to a port of our own on `127.0.0.1`, open
//! only while we wait, and a `state` that must come back.
//!
//! The PRF output comes sealed to a key made for this one request, with the exchange of the code: it is
//! never in an address, and the server cannot read it.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::account::CredId;
use folio_cloud_proto::api::{DesktopExchange, DesktopPurpose, DesktopResult, DesktopStart, DesktopStarted, PasskeySession};
use folio_cloud_proto::crypto::{X25519Pair, b64url, ct_eq, random};
use folio_cloud_proto::prf::{self, PrfOutput};
use sha2::Digest as _;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

use super::same_server;
use crate::account::{AccountError, Place, passkey_error};
use crate::device::Device;
use crate::transport::{WsTransport, http_status};

/// How long the person has in the browser (the server's own limit is the same).
const WAIT: Duration = Duration::from_secs(300);
const MAX_REQUEST: usize = 8 * 1024;

/// How to open an address in the browser, and the language of the page (`es` or `en`).
pub struct Browser<'a> {
    pub open: &'a (dyn Fn(&str) -> Result<()> + Send + Sync),
    pub lang: &'a str,
}

pub(crate) struct PageResult {
    pub session: Option<PasskeySession>,
    pub credential: CredId,
    pub prf: Option<PrfOutput>,
}

/// Run the page for `purpose` and collect what it did. Dropping the future stops waiting.
/// `place`: for a sign-in, where `device` is replaced if it was of another account.
pub(crate) async fn run(t: &WsTransport, base: &str, purpose: DesktopPurpose, browser: &Browser<'_>, device: &mut Arc<Device>, place: Option<&Place>, label: &str) -> Result<PageResult> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.context("opening a local port for the browser's answer")?;
    let port = listener.local_addr()?.port();
    let (state, verifier) = (b64url(&random::<32>()[..]), b64url(&random::<32>()[..]));
    let key = X25519Pair::generate();
    let registers = matches!(purpose, DesktopPurpose::Register { .. });
    let start = DesktopStart {
        purpose,
        code_challenge: sha2::Sha256::digest(verifier.as_bytes()).into(),
        state: state.clone(),
        port,
        recipient: key.public(),
        lang: browser.lang.to_string(),
    };
    let s: DesktopStarted = t.cbor("POST", "/auth/desktop/start", Some(&start), registers).await.map_err(passkey_error)?;
    if !same_server(base, &s.url) {
        bail!("the server sent the browser somewhere else");
    }
    (browser.open)(&s.url).map_err(|e| {
        folio_log::warn("sync: could not open the browser", &[("error", folio_log::err(&e))]);
        AccountError::BrowserFailed
    })?;
    let origin = s.url.split("/auth/desktop").next().unwrap_or(base);
    let done = format!("{origin}/auth/desktop/done?lang={}", if browser.lang.starts_with("es") { "es" } else { "en" });
    let code = tokio::time::timeout(WAIT, wait(listener, state, done)).await.map_err(|_| AccountError::PasskeyExpired)??.ok_or(AccountError::PasskeyCancelled)?;
    let mut req = DesktopExchange { flow: s.flow, code, verifier, device: device.id(), label: label.to_string(), device_key: device.public_key() };
    let mut r = t.cbor("POST", "/auth/desktop/exchange", Some(&req), registers).await;
    if let (Some(place), true) = (place, r.as_ref().is_err_and(|e| http_status(e) == Some(409))) {
        *device = place.new_device(device)?;
        (req.device, req.device_key) = (device.id(), device.public_key());
        r = t.cbor("POST", "/auth/desktop/exchange", Some(&req), registers).await;
    }
    let r: DesktopResult = r.map_err(passkey_error)?;
    let prf = r.sealed_prf.as_deref().and_then(|b| open_prf(&key, s.flow, &r.credential, b));
    Ok(PageResult { session: r.session, credential: r.credential, prf })
}

fn open_prf(key: &X25519Pair, flow: Uuid, cred: &CredId, sealed: &[u8]) -> Option<PrfOutput> {
    match prf::open_relay(key, flow, cred, sealed) {
        Ok(p) => Some(p),
        Err(e) => {
            folio_log::warn("sync: the page's sealed PRF output does not open; going on without it", &[("error", folio_log::text(e.to_string()))]);
            None
        }
    }
}

/// The code the browser brings (`None`: cancelled there). Anything else that reaches the port is answered
/// 404 and ignored: other programs can knock on it too.
async fn wait(listener: TcpListener, state: String, done: String) -> Result<Option<String>> {
    let host = listener.local_addr()?.to_string();
    let (tx, mut rx) = mpsc::channel(1);
    loop {
        tokio::select! {
            r = rx.recv() => return Ok(r.expect("we hold a sender")),
            c = listener.accept() => {
                let (tx, host, state, done) = (tx.clone(), host.clone(), state.clone(), done.clone());
                let (c, _) = c?;
                // Browsers open spare connections that say nothing: each has its own time.
                tokio::spawn(async move {
                    if let Ok(Ok(Some(answer))) = tokio::time::timeout(Duration::from_secs(10), serve(c, &host, &state, &done)).await {
                        let _ = tx.send(answer).await;
                    }
                });
            }
        }
    }
}

async fn serve(mut c: TcpStream, host: &str, state: &str, done: &str) -> std::io::Result<Option<Option<String>>> {
    let mut buf = Vec::new();
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        if buf.len() > MAX_REQUEST || c.read_buf(&mut buf).await? == 0 {
            return Ok(None);
        }
    }
    let answer = parse(&String::from_utf8_lossy(&buf), host, state);
    let text = match &answer {
        Some(a) => format!("HTTP/1.1 303 See Other\r\nLocation: {done}{}\r\n", if a.is_none() { "&stopped=true" } else { "" }),
        None => "HTTP/1.1 404 Not Found\r\n".to_string(),
    };
    c.write_all(format!("{text}Content-Length: 0\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n").as_bytes()).await?;
    c.shutdown().await?;
    Ok(answer)
}

/// `GET /?code=…&state=…` or `GET /?error=…&state=…`, for this host and state.
fn parse(request: &str, host: &str, state: &str) -> Option<Option<String>> {
    let mut lines = request.split("\r\n");
    let query = lines.next()?.strip_prefix("GET /?")?.strip_suffix(" HTTP/1.1")?;
    if !lines.any(|l| l.split_once(':').is_some_and(|(k, v)| k.eq_ignore_ascii_case("host") && v.trim() == host)) {
        return None;
    }
    let one = |k: &str| {
        let mut it = query.split('&').filter_map(|p| p.split_once('=')).filter(|(n, _)| *n == k).map(|(_, v)| v);
        it.next().filter(|_| it.next().is_none())
    };
    if !ct_eq(one("state")?.as_bytes(), state.as_bytes()) {
        folio_log::warn("sync: an answer with another state reached the local port; ignored", &[]);
        return None;
    }
    match (one("code"), one("error")) {
        (Some(c), None) if !c.is_empty() => Some(Some(c.to_string())),
        (None, Some(_)) => Some(None),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "127.0.0.1:5000";

    fn get(q: &str, host: &str) -> String {
        format!("GET /?{q} HTTP/1.1\r\nHost: {host}\r\nAccept: */*\r\n\r\n")
    }

    #[test]
    fn takes_only_our_answer() {
        assert_eq!(parse(&get("code=abc&state=st", HOST), HOST, "st"), Some(Some("abc".into())));
        assert_eq!(parse(&get("error=access_denied&state=st", HOST), HOST, "st"), Some(None));
        for r in [
            get("code=abc&state=other", HOST),
            get("code=abc", HOST),
            get("code=abc&state=st&state=st", HOST),
            get("code=abc&error=x&state=st", HOST),
            get("code=&state=st", HOST),
            // Another name for this address (DNS rebinding).
            get("code=abc&state=st", "evil.test:5000"),
            "POST /?code=abc&state=st HTTP/1.1\r\nHost: 127.0.0.1:5000\r\n\r\n".into(),
            "GET /favicon.ico HTTP/1.1\r\nHost: 127.0.0.1:5000\r\n\r\n".into(),
            String::new(),
        ] {
            assert_eq!(parse(&r, HOST, "st"), None, "{r}");
        }
    }

    #[tokio::test]
    async fn a_silent_connection_and_a_wrong_state_do_not_stop_the_wait() {
        let l = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = l.local_addr().unwrap();
        let w = tokio::spawn(wait(l, "st".into(), "http://localhost:1/auth/desktop/done?lang=es".into()));
        let _silent = TcpStream::connect(addr).await.unwrap();
        let ask = |q: &'static str| async move {
            let mut c = TcpStream::connect(addr).await.unwrap();
            c.write_all(get(q, &addr.to_string()).as_bytes()).await.unwrap();
            let mut s = String::new();
            c.read_to_string(&mut s).await.unwrap();
            s
        };
        assert!(ask("code=bad&state=no").await.starts_with("HTTP/1.1 404"));
        assert!(ask("code=good&state=st").await.contains("Location: http://localhost:1/auth/desktop/done?lang=es\r\n"));
        assert_eq!(w.await.unwrap().unwrap().as_deref(), Some("good"));
        assert!(TcpStream::connect(addr).await.is_err(), "the port closes");
    }
}
