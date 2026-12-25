//! The network on a computer: ureq for HTTP, on a helper thread, and tokio-tungstenite for the WebSocket.

use std::future::ready;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use futures_util::{Sink, SinkExt as _, Stream, StreamExt as _};
use tokio_tungstenite::tungstenite::{self, Message};

use super::{Call, Flow, Frame, Got, MAX_HTTP_BODY, PROBE, Unreachable};
use crate::account::AccountError;

/// `GET /status`: is there a server, and is it the one of the address? More than 64 KiB is not a status (and what it is
/// does not matter).
pub(crate) async fn probe(base: &str) -> Result<(u16, Vec<u8>)> {
    let (status, body) = public(base, "/status", 64 * 1024, PROBE).await?;
    Ok((status, body.unwrap_or_default()))
}

/// Something the server at `base` gives to anyone. No body: it is bigger than `limit`, or it was cut off.
pub async fn public(base: &str, path: &str, limit: u64, wait: Duration) -> Result<(u16, Option<Vec<u8>>)> {
    let (base, print) = crate::pinned::split(base);
    let (base, path) = (base.trim_end_matches('/').to_string(), path.to_string());
    tokio::task::spawn_blocking(move || -> Result<(u16, Option<Vec<u8>>)> {
        let config = ureq::Agent::config_builder()
            .tls_config(system_tls())
            .http_status_as_error(false)
            .proxy(None)
            .user_agent(concat!("Folio/", env!("CARGO_PKG_VERSION")))
            .timeout_global(Some(wait))
            .build();
        let agent = crate::pinned::agent(config, print.as_deref(), provider());
        let r = agent.get(&format!("{base}{path}")).call().map_err(|e| match crate::pinned::unproven(&e) {
            true => anyhow::Error::from(AccountError::Unproven),
            false => Unreachable(format!("GET {path}: {e}")).into(),
        })?;
        let status = r.status().as_u16();
        Ok((status, r.into_body().into_with_config().limit(limit).read_to_vec().ok()))
    })
    .await
    .context("HTTP task")?
}

/// `GET /status` of whoever is at `host:port`: the fingerprint of its key, the HTTP status and the body. `None`: there
/// is somebody, and it does not speak TLS.
#[allow(clippy::type_complexity)]
pub(crate) async fn peek(at: &str) -> Result<Option<(String, u16, Vec<u8>)>> {
    let at = at.to_string();
    tokio::task::spawn_blocking(move || {
        let seen = Arc::new(Mutex::new(None));
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .proxy(None)
            .user_agent(concat!("Folio/", env!("CARGO_PKG_VERSION")))
            .timeout_connect(Some(std::time::Duration::from_secs(4)))
            .timeout_global(Some(PROBE))
            .build();
        let r = crate::pinned::agent_for_anyone(config, provider(), seen.clone())?.get(&format!("https://{at}/status")).call();
        let print = seen.lock().unwrap_or_else(|e| e.into_inner()).take();
        match (r, print) {
            (Ok(r), Some(p)) => {
                let status = r.status().as_u16();
                Ok(Some((p, status, r.into_body().into_with_config().limit(64 * 1024).read_to_vec().unwrap_or_default())))
            }
            (Ok(_), None) => Ok(None),
            (Err(e), _) => {
                folio_log::info("sync: no server there", &[("error", folio_log::err(&anyhow::anyhow!("{e}")))]);
                // It took the call and then did not speak TLS.
                let open = std::net::ToSocketAddrs::to_socket_addrs(&at).ok().and_then(|mut a| a.next()).is_some_and(|a| std::net::TcpStream::connect_timeout(&a, std::time::Duration::from_secs(2)).is_ok());
                if open { Ok(None) } else { Err(crate::find::FindError::Nobody.into()) }
            }
        }
    })
    .await
    .context("HTTP task")?
}

#[derive(Clone)]
pub(super) struct Net {
    /// Without the fingerprint.
    base: String,
    print: Option<String>,
    /// Shared by every clone. Each new WebSocket starts it afresh.
    agent: Arc<Mutex<ureq::Agent>>,
    stall: Duration,
}

/// Tells the blocking half of a call that nobody waits for it any more.
struct Abandon(Arc<AtomicBool>);

impl Drop for Abandon {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// A request body that ends with an error once the call is abandoned.
struct Upload {
    bytes: std::io::Cursor<Vec<u8>>,
    abandoned: Arc<AtomicBool>,
}

impl std::io::Read for Upload {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.abandoned.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("the call was given up"));
        }
        self.bytes.read(buf)
    }
}

pub(crate) fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    static P: OnceLock<Arc<rustls::crypto::CryptoProvider>> = OnceLock::new();
    P.get_or_init(|| Arc::new(rustls::crypto::aws_lc_rs::default_provider())).clone()
}

#[cfg(target_os = "android")]
fn system_tls() -> ureq::tls::TlsConfig {
    // Never used: `pinned::agent` brings its own.
    ureq::tls::TlsConfig::builder().unversioned_rustls_crypto_provider(provider()).build()
}

/// TLS for HTTP, with the certificates this system trusts. Every agent needs it: without a provider, ureq panics at `https`.
#[cfg(not(target_os = "android"))]
fn system_tls() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).unversioned_rustls_crypto_provider(provider()).build()
}

#[cfg(target_os = "android")]
fn tls() -> Result<Arc<rustls::ClientConfig>> {
    crate::vouch::tls(provider())
}

/// TLS for the WebSocket (made once: on Linux it reads every certificate of the system).
#[cfg(not(target_os = "android"))]
fn tls() -> Result<Arc<rustls::ClientConfig>> {
    use rustls_platform_verifier::BuilderVerifierExt as _;
    static C: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    if let Some(c) = C.get() {
        return Ok(c.clone());
    }
    let c = rustls::ClientConfig::builder_with_provider(provider()).with_safe_default_protocol_versions()?.with_platform_verifier()?.with_no_client_auth();
    Ok(C.get_or_init(|| Arc::new(c)).clone())
}

/// One call, on the thread it runs on.
struct Exchange {
    agent: ureq::Agent,
    method: &'static str,
    url: String,
    body: Option<(&'static str, Vec<u8>)>,
    token: Option<String>,
    got: Option<Got>,
    flow: Option<Flow>,
    slow_answer: Duration,
    lang: &'static str,
    abandoned: Arc<AtomicBool>,
}

impl Exchange {
    fn run(self) -> Result<(u16, Vec<u8>)> {
        let Exchange { agent, method, url, body, token, got, flow, slow_answer, lang, abandoned } = self;
        let path_only = url.rsplit_once("//").map_or(url.as_str(), |x| x.1).to_string();
        let unreachable = |e: ureq::Error| Unreachable(format!("{method} {path_only}: {e}"));
        let resp = match (method, body) {
            ("GET", _) => {
                let mut r = agent.get(&url).header("Accept-Language", lang);
                if let Some(t) = &token {
                    r = r.header("Authorization", t);
                }
                r.call()
            }
            ("DELETE", _) => {
                let mut r = agent.delete(&url).header("Accept-Language", lang);
                if let Some(t) = &token {
                    r = r.header("Authorization", t);
                }
                r.call()
            }
            (m, b) => {
                let mut r = if m == "PUT" { agent.put(&url) } else { agent.post(&url) }.header("Accept-Language", lang);
                if let Some(t) = &token {
                    r = r.header("Authorization", t);
                }
                let (ct, bytes) = b.unwrap_or(("application/octet-stream", Vec::new()));
                let len = bytes.len();
                if len > 1024 * 1024 {
                    r = r.config().timeout_per_read(Some(slow_answer)).build();
                }
                let up = Upload { bytes: std::io::Cursor::new(bytes), abandoned: abandoned.clone() };
                r.header("Content-Type", ct).header("Content-Length", len.to_string()).send(ureq::SendBody::from_owned_reader(up))
            }
        }
        .map_err(unreachable)?;
        let status = resp.status().as_u16();
        let got = got.filter(|_| status == 200);
        let flow = flow.filter(|_| status == 200);
        let mut r = resp.into_body().into_with_config().limit(MAX_HTTP_BODY).reader();
        let (mut bytes, mut buf) = (Vec::new(), vec![0u8; 64 * 1024]);
        loop {
            if abandoned.load(Ordering::Relaxed) {
                bail!("the call was given up");
            }
            let n = match std::io::Read::read(&mut r, &mut buf) {
                Ok(n) => n,
                Err(e) => match ureq::Error::from(e) {
                    e @ ureq::Error::BodyExceedsLimit(_) => return Err(e.into()),
                    // Cut or stalled half way: the line, not the server.
                    e => return Err(unreachable(e).into()),
                },
            };
            if n == 0 {
                return Ok((status, bytes));
            }
            match &flow {
                    // Nobody wants the rest.
                    Some(f) if f.send(buf[..n].to_vec()).is_err() => bail!("the call was given up"),
                    Some(_) => {}
                    None => bytes.extend_from_slice(&buf[..n]),
                }
            if let Some(got) = &got {
                got(n as u64);
            }
        }
    }
}

impl Net {
    pub(super) fn new(base: &str, stall: Duration) -> Net {
        let (base, print) = crate::pinned::split(base);
        let agent = Arc::new(Mutex::new(Self::new_agent(base, print.as_deref(), stall)));
        Net { base: base.to_string(), print, agent, stall }
    }

    fn new_agent(base: &str, print: Option<&str>, stall: Duration) -> ureq::Agent {
        let config = ureq::Agent::config_builder()
            .tls_config(system_tls())
            // Nothing sends it elsewhere, and never without TLS once with it.
            .https_only(base.starts_with("https://"))
            .max_redirects(0)
            .http_status_as_error(false)
            .proxy(None)
            .user_agent(concat!("Folio/", env!("CARGO_PKG_VERSION")))
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(120)))
            .timeout_per_read(Some(stall))
            .timeout_per_write(Some(stall))
            .build();
        crate::pinned::agent(config, print, provider())
    }

    pub(super) async fn call(&self, c: Call<'_>) -> Result<(u16, Vec<u8>)> {
        let abandoned = Arc::new(AtomicBool::new(false));
        let _guard = Abandon(abandoned.clone());
        let agent = self.agent.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let e = self.exchange(agent, c, abandoned, None);
        tokio::task::spawn_blocking(move || e.run()).await.context("HTTP task")?
    }

    /// On a thread and with a connection of its own: closing it is what stops whoever is writing the answer.
    pub(super) fn flow(&self, c: Call<'_>, to: Flow) -> (tokio::sync::oneshot::Receiver<Result<(u16, Vec<u8>)>>, Box<dyn Send>) {
        struct Stop(ureq::Agent, #[allow(dead_code)] Abandon);
        impl Drop for Stop {
            fn drop(&mut self) {
                self.0.clone().shutdown();
            }
        }
        let abandoned = Arc::new(AtomicBool::new(false));
        let agent = Self::new_agent(&self.base, self.print.as_deref(), self.stall);
        let e = self.exchange(agent.clone(), c, abandoned.clone(), Some(to));
        let (tx, end) = tokio::sync::oneshot::channel();
        let begun = std::thread::Builder::new().name("folio-ask".into()).spawn(move || {
            let _ = tx.send(e.run());
        });
        if let Err(e) = begun {
            folio_log::error("sync: no thread to ask on", &[("error", folio_log::text(e.to_string()))]);
        }
        (end, Box::new(Stop(agent, Abandon(abandoned))))
    }

    fn exchange(&self, agent: ureq::Agent, c: Call<'_>, abandoned: Arc<AtomicBool>, flow: Option<Flow>) -> Exchange {
        let Call { method, path, body, token, got } = c;
        Exchange { agent, method, url: format!("{}{}", self.base, path), body, token, got, flow, slow_answer: self.stall * 2, lang: folio_i18n::lang().code(), abandoned }
    }

    /// A new WebSocket: where its messages go, and what arrives.
    pub(super) async fn socket(&self) -> Result<(impl Sink<Vec<u8>> + Unpin + use<>, impl Stream<Item = Frame> + Unpin + use<>)> {
        // The connections kept for HTTP may be as dead as the one being replaced (after a sleep, or
        // another network): using one would wait for the stall limit before finding out.
        *self.agent.lock().unwrap_or_else(|e| e.into_inner()) = Self::new_agent(&self.base, self.print.as_deref(), self.stall);
        let url = format!("{}/ws", self.base.replacen("http://", "ws://", 1).replacen("https://", "wss://", 1));
        let connector = match &self.print {
            _ if !self.base.starts_with("https://") => tokio_tungstenite::Connector::Plain,
            None => tokio_tungstenite::Connector::Rustls(tls()?),
            Some(p) => tokio_tungstenite::Connector::Rustls(crate::pinned::tls(p, provider())?),
        };
        let mut cfg = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default();
        cfg.max_message_size = Some(MAX_HTTP_BODY as usize);
        let (ws, _) = tokio_tungstenite::connect_async_tls_with_config(url, Some(cfg), true, Some(connector)).await?;
        let (sink, stream) = ws.split();
        let sink = sink.with(|b: Vec<u8>| ready(Ok::<_, tungstenite::Error>(Message::Binary(b.into()))));
        let stream = stream.map(|f| match f {
            Ok(Message::Binary(b)) => Frame::Data(b.into()),
            Ok(Message::Close(_)) | Err(_) => Frame::End,
            Ok(_) => Frame::Alive,
        });
        Ok((sink, stream))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server that hangs up is one that does not answer. Without TLS set up for the agent, this panicked.
    #[tokio::test]
    async fn asking_over_https_needs_nothing_from_the_app() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap();
        std::thread::spawn(move || l.incoming().for_each(drop));
        let e = probe(&format!("https://{at}")).await.unwrap_err();
        assert!(e.is::<Unreachable>(), "{e:#}");
    }
}
