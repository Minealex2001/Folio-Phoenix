//! How the engine reaches the server: [`Transport`]. The WebSocket is handed to the engine as a pair
//! of channels ([`Channels`]), so the engine does not care whether frames travel over a socket
//! ([`WsTransport`]) or stay in memory ([`MemoryTransport`], for tests). A P2P transport on the local
//! network would be a third implementation (later).
//!
//! It speaks plain `ws://` and `http://` (the dev server on 127.0.0.1); TLS (`wss://`, `https://`,
//! behind Caddy) is C3d. The account routes (codes, OPAQUE, account keys) are [`WsTransport`]
//! methods used by `account.rs`; the engine needs only the [`Transport`] trait.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::{CreateNotebook, MemberKeys, PutRoster, RosterBundle, SignedDevices};
use folio_cloud_proto::wire::{self, ApiError, BatchPage, ClientMsg, Limits, Reject, ServerMsg, StoredBatch};
use futures_util::{SinkExt as _, StreamExt as _};
use tokio::sync::mpsc;

/// The two directions of one connection.
pub struct Channels {
    pub tx: mpsc::Sender<ClientMsg>,
    pub rx: mpsc::Receiver<ServerMsg>,
}

/// A refusal from the server, typed (inside the `anyhow::Error` of a transport call).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rejected(pub Reject);

impl std::fmt::Display for Rejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "server refused: {}", self.0)
    }
}

impl std::error::Error for Rejected {}

pub trait Transport: Send + Sync + 'static {
    /// Open the device's WebSocket. The engine sends `hello` itself.
    fn connect(&self) -> impl Future<Output = Result<Channels>> + Send;
    /// Register a notebook with its first signed roster and envelopes (this account as owner).
    fn create_notebook(&self, req: CreateNotebook) -> impl Future<Output = Result<()>> + Send;
    /// The signed roster, handovers and device lists (to be verified by the caller).
    fn roster(&self, notebook: Uuid) -> impl Future<Output = Result<RosterBundle>> + Send;
    /// A new roster version (owner), with a new epoch's envelopes when it starts one.
    fn put_roster(&self, notebook: Uuid, req: PutRoster) -> impl Future<Output = Result<()>> + Send;
    /// This account's envelopes and member-key slots of the notebook.
    fn member_keys(&self, notebook: Uuid) -> impl Future<Output = Result<MemberKeys>> + Send;
    /// Polling fallback: batches after `after`.
    fn batches_after(&self, notebook: Uuid, after: u64) -> impl Future<Output = Result<BatchPage>> + Send;
    fn get_snapshot(&self, notebook: Uuid, doc_key: &str) -> impl Future<Output = Result<Option<Vec<u8>>>> + Send;
    /// [`Transport::get_snapshot`] calling `got` with the bytes received since the last call.
    fn get_snapshot_with(&self, notebook: Uuid, doc_key: &str, got: Arc<dyn Fn(u64) + Send + Sync>) -> impl Future<Output = Result<Option<Vec<u8>>>> + Send {
        async move {
            let s = self.get_snapshot(notebook, doc_key).await?;
            got(s.as_ref().map_or(0, |s| s.len() as u64));
            Ok(s)
        }
    }
    fn put_snapshot(&self, notebook: Uuid, doc_key: &str, sealed: Vec<u8>) -> impl Future<Output = Result<()>> + Send;
    /// Delete the notebook (its owner).
    fn delete_notebook(&self, notebook: Uuid) -> impl Future<Output = Result<()>> + Send;
    fn get_blob(&self, notebook: Uuid, blob: &str) -> impl Future<Output = Result<Option<Vec<u8>>>> + Send;
    fn put_blob(&self, notebook: Uuid, blob: &str, sealed: Vec<u8>) -> impl Future<Output = Result<()>> + Send;
}

// ------------------------------------------------------------------ real

/// The server over WebSocket and HTTP. `base`: `http://host:port`.
#[derive(Clone)]
pub struct WsTransport {
    base: String,
    session: String,
    agent: ureq::Agent,
}

/// Biggest HTTP body read (a snapshot): what the server allows plus room.
const MAX_HTTP_BODY: u64 = 600 * 1024 * 1024;

impl WsTransport {
    pub fn new(base: &str, session: &str) -> WsTransport {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .proxy(None)
            .user_agent(concat!("Folio/", env!("CARGO_PKG_VERSION")))
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(120)))
            .build()
            .new_agent();
        WsTransport { base: base.trim_end_matches('/').to_string(), session: session.to_string(), agent }
    }

    /// Whether the server still knows this session (`false`: log in again; a dev server started
    /// with a fresh data folder forgets every session). Any authenticated call answers 401 then.
    pub async fn session_valid(&self) -> Result<bool> {
        let (status, _) = self.call("GET", "/account/keys", None, true).await?;
        Ok(status != 401)
    }

    /// A CBOR call: `body` encoded with the version byte; a 200 answer decoded as `R`
    /// (`()` for an empty answer). Other answers are errors (typed refusals when the server sends one).
    pub(crate) async fn cbor<B: serde::Serialize, R: serde::de::DeserializeOwned>(&self, method: &'static str, path: &str, body: Option<&B>, auth: bool) -> Result<R> {
        let (s, b) = self.cbor_raw(method, path, body, auth).await?;
        Self::check(s, &b)?;
        if b.is_empty() {
            // `()` decodes from CBOR null.
            return Ok(wire::decode(&[wire::PROTO_MAJOR, 0xf6])?);
        }
        Ok(wire::decode(&b)?)
    }

    /// Like [`WsTransport::cbor`], returning the status and the raw answer.
    pub(crate) async fn cbor_raw<B: serde::Serialize>(&self, method: &'static str, path: &str, body: Option<&B>, auth: bool) -> Result<(u16, Vec<u8>)> {
        let body = body.map(|b| ("application/cbor", wire::encode(b)));
        self.call(method, path, body, auth).await
    }

    pub(crate) async fn call(&self, method: &'static str, path: &str, body: Option<(&'static str, Vec<u8>)>, auth: bool) -> Result<(u16, Vec<u8>)> {
        self.call_with(method, path, body, auth, None).await
    }

    async fn call_with(&self, method: &'static str, path: &str, body: Option<(&'static str, Vec<u8>)>, auth: bool, got: Option<Arc<dyn Fn(u64) + Send + Sync>>) -> Result<(u16, Vec<u8>)> {
        let url = format!("{}{}", self.base, path);
        let agent = self.agent.clone();
        let token = auth.then(|| format!("Bearer {}", self.session));
        tokio::task::spawn_blocking(move || -> Result<(u16, Vec<u8>)> {
            let resp = match (method, body) {
                ("GET", _) => {
                    let mut r = agent.get(&url);
                    if let Some(t) = &token {
                        r = r.header("Authorization", t);
                    }
                    r.call()
                }
                ("DELETE", _) => {
                    let mut r = agent.delete(&url);
                    if let Some(t) = &token {
                        r = r.header("Authorization", t);
                    }
                    r.call()
                }
                (m, b) => {
                    let mut r = if m == "PUT" { agent.put(&url) } else { agent.post(&url) };
                    if let Some(t) = &token {
                        r = r.header("Authorization", t);
                    }
                    let (ct, bytes) = b.unwrap_or(("application/octet-stream", Vec::new()));
                    r.header("Content-Type", ct).send(bytes)
                }
            }
            .map_err(|e| Unreachable(format!("{method} {path_only}: {e}", path_only = url.rsplit_once("//").map_or(url.as_str(), |x| x.1))))?;
            let status = resp.status().as_u16();
            let body = resp.into_body().into_with_config().limit(MAX_HTTP_BODY);
            let Some(got) = got.filter(|_| status == 200) else {
                return Ok((status, body.read_to_vec()?));
            };
            let (mut r, mut bytes, mut buf) = (body.reader(), Vec::new(), vec![0u8; 64 * 1024]);
            loop {
                let n = std::io::Read::read(&mut r, &mut buf)?;
                if n == 0 {
                    return Ok((status, bytes));
                }
                bytes.extend_from_slice(&buf[..n]);
                got(n as u64);
            }
        })
        .await
        .context("HTTP task")?
    }

    /// Turn a non-200 answer into an error, typed when the server sent a refusal.
    pub(crate) fn check(status: u16, bytes: &[u8]) -> Result<()> {
        if status == 200 {
            return Ok(());
        }
        if let Ok(e) = serde_json::from_slice::<ApiError>(bytes) {
            if let Some(r) = e.reject {
                return Err(Rejected(r).into());
            }
        }
        Err(HttpError { status, message: error_text(status, bytes) }.into())
    }
}

/// A non-200 answer without a typed refusal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpError {
    pub status: u16,
    pub message: String,
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "server answered {}", self.message)
    }
}

impl std::error::Error for HttpError {}

/// The server did not answer: no connection, or it is not there (inside the `anyhow::Error` of a call).
#[derive(Clone, Debug)]
pub struct Unreachable(pub String);

impl std::fmt::Display for Unreachable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unreachable {}

/// The HTTP status of an error from a transport call, if it was an HTTP refusal.
pub fn http_status(e: &anyhow::Error) -> Option<u16> {
    e.downcast_ref::<HttpError>().map(|h| h.status)
}

/// How long to wait, if the call was refused for asking too much.
pub(crate) fn rejected_locked(e: &anyhow::Error) -> Option<u64> {
    match e.downcast_ref::<Rejected>() {
        Some(Rejected(Reject::RateLimited { retry_after_ms })) => Some(*retry_after_ms),
        _ => None,
    }
}

fn error_text(status: u16, bytes: &[u8]) -> String {
    match serde_json::from_slice::<ApiError>(bytes) {
        Ok(e) => format!("{status}: {}", e.message),
        Err(_) => format!("{status}"),
    }
}

impl Transport for WsTransport {
    async fn connect(&self) -> Result<Channels> {
        let url = format!("{}/ws", self.base.replacen("http://", "ws://", 1).replacen("https://", "wss://", 1));
        let mut cfg = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default();
        cfg.max_message_size = Some(MAX_HTTP_BODY as usize);
        let (ws, _) = tokio::time::timeout(Duration::from_secs(10), tokio_tungstenite::connect_async_with_config(url, Some(cfg), true))
            .await
            .context("connecting timed out")??;
        let (mut sink, mut stream) = ws.split();
        let (to_server, mut from_engine) = mpsc::channel::<ClientMsg>(256);
        let (to_engine, from_server) = mpsc::channel::<ServerMsg>(1024);
        tokio::spawn(async move {
            use tokio_tungstenite::tungstenite::Message;
            loop {
                tokio::select! {
                    m = from_engine.recv() => match m {
                        Some(m) => {
                            if sink.send(Message::Binary(wire::encode(&m).into())).await.is_err() {
                                break;
                            }
                        }
                        None => break,
                    },
                    f = stream.next() => match f {
                        Some(Ok(Message::Binary(b))) => match wire::decode::<ServerMsg>(&b) {
                            Ok(m) => {
                                if to_engine.send(m).await.is_err() {
                                    break;
                                }
                            }
                            Err(e) => {
                                folio_log::warn("sync: server frame refused", &[("error", folio_log::text(e.to_string()))]);
                                break;
                            }
                        },
                        Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                        Some(Ok(_)) => {}
                    },
                }
            }
            let _ = sink.close().await;
        });
        Ok(Channels { tx: to_server, rx: from_server })
    }

    async fn create_notebook(&self, req: CreateNotebook) -> Result<()> {
        self.cbor("POST", "/notebooks", Some(&req), true).await
    }

    async fn roster(&self, notebook: Uuid) -> Result<RosterBundle> {
        self.cbor::<(), _>("GET", &format!("/notebooks/{notebook}/roster"), None, true).await
    }

    async fn put_roster(&self, notebook: Uuid, req: PutRoster) -> Result<()> {
        self.cbor("PUT", &format!("/notebooks/{notebook}/roster"), Some(&req), true).await
    }

    async fn member_keys(&self, notebook: Uuid) -> Result<MemberKeys> {
        self.cbor::<(), _>("GET", &format!("/notebooks/{notebook}/keys"), None, true).await
    }

    async fn batches_after(&self, notebook: Uuid, after: u64) -> Result<BatchPage> {
        let (s, b) = self.call("GET", &format!("/notebooks/{notebook}/batches?after={after}"), None, true).await?;
        Self::check(s, &b)?;
        Ok(wire::decode(&b)?)
    }

    async fn get_snapshot(&self, notebook: Uuid, doc_key: &str) -> Result<Option<Vec<u8>>> {
        let (s, b) = self.call("GET", &format!("/notebooks/{notebook}/snapshots/{doc_key}"), None, true).await?;
        if s == 404 && serde_json::from_slice::<ApiError>(&b).is_ok_and(|e| e.reject.is_none()) {
            return Ok(None);
        }
        Self::check(s, &b)?;
        Ok(Some(b))
    }

    async fn get_snapshot_with(&self, notebook: Uuid, doc_key: &str, got: Arc<dyn Fn(u64) + Send + Sync>) -> Result<Option<Vec<u8>>> {
        let (s, b) = self.call_with("GET", &format!("/notebooks/{notebook}/snapshots/{doc_key}"), None, true, Some(got)).await?;
        if s == 404 && serde_json::from_slice::<ApiError>(&b).is_ok_and(|e| e.reject.is_none()) {
            return Ok(None);
        }
        Self::check(s, &b)?;
        Ok(Some(b))
    }

    async fn delete_notebook(&self, notebook: Uuid) -> Result<()> {
        self.cbor::<(), ()>("DELETE", &format!("/notebooks/{notebook}"), None, true).await
    }

    async fn put_snapshot(&self, notebook: Uuid, doc_key: &str, sealed: Vec<u8>) -> Result<()> {
        let (s, b) = self.call("PUT", &format!("/notebooks/{notebook}/snapshots/{doc_key}"), Some(("application/octet-stream", sealed)), true).await?;
        Self::check(s, &b)
    }

    async fn get_blob(&self, notebook: Uuid, blob: &str) -> Result<Option<Vec<u8>>> {
        let (s, b) = self.call("GET", &format!("/blobs/{notebook}/{blob}"), None, true).await?;
        if s == 404 && serde_json::from_slice::<ApiError>(&b).is_ok_and(|e| e.reject.is_none()) {
            return Ok(None);
        }
        Self::check(s, &b)?;
        Ok(Some(b))
    }

    async fn put_blob(&self, notebook: Uuid, blob: &str, sealed: Vec<u8>) -> Result<()> {
        let (s, b) = self.call("PUT", &format!("/blobs/{notebook}/{blob}"), Some(("application/octet-stream", sealed)), true).await?;
        Self::check(s, &b)
    }
}

// ------------------------------------------------------------------ in memory

/// A tiny in-memory relay for tests of the engine without a server: it assigns seqs, stores
/// batches, snapshots, blobs, rosters, device lists and envelopes, acknowledges and forwards. It
/// checks nothing (no signatures, no roles, no limits): the real checks are the server's, tested
/// against `folio-cloud` itself, and the clients' (which verify what it hands them).
#[derive(Clone, Default)]
pub struct MemoryHub {
    inner: Arc<Mutex<HubState>>,
}

#[derive(Default)]
struct HubState {
    rosters: HashMap<Uuid, (Vec<u8>, Vec<(Uuid, u32, Vec<u8>)>)>,
    device_lists: HashMap<Uuid, Vec<u8>>,
    batches: HashMap<Uuid, Vec<StoredBatch>>,
    snapshots: HashMap<(Uuid, String), Vec<u8>>,
    blobs: HashMap<(Uuid, String), Vec<u8>>,
    conns: BTreeMap<u64, mpsc::Sender<ServerMsg>>,
    subs: HashMap<Uuid, Vec<u64>>,
    next: u64,
    online: bool,
}

impl MemoryHub {
    pub fn new() -> MemoryHub {
        let h = MemoryHub::default();
        h.inner.lock().unwrap().online = true;
        h
    }

    /// An account's signed device list.
    pub fn set_device_list(&self, account: Uuid, signed: Vec<u8>) {
        self.inner.lock().unwrap().device_lists.insert(account, signed);
    }

    /// A transport of one account on this hub.
    pub fn transport(&self, account: Uuid) -> MemoryTransport {
        MemoryTransport { hub: self.clone(), account }
    }

    /// Cut every connection, and refuse new ones while `online` is false.
    pub fn set_online(&self, online: bool) {
        let mut s = self.inner.lock().unwrap();
        s.online = online;
        if !online {
            s.conns.clear();
            s.subs.clear();
        }
    }

    pub fn head(&self, notebook: Uuid) -> u64 {
        self.inner.lock().unwrap().batches.get(&notebook).and_then(|v| v.last()).map_or(0, |b| b.seq)
    }
}

#[derive(Clone)]
pub struct MemoryTransport {
    hub: MemoryHub,
    account: Uuid,
}

impl Transport for MemoryTransport {
    async fn connect(&self) -> Result<Channels> {
        let (to_server, mut from_engine) = mpsc::channel::<ClientMsg>(256);
        let (to_engine, from_server) = mpsc::channel::<ServerMsg>(4096);
        let id = {
            let mut s = self.hub.inner.lock().unwrap();
            if !s.online {
                bail!("memory hub is offline");
            }
            s.next += 1;
            let id = s.next;
            s.conns.insert(id, to_engine.clone());
            id
        };
        let hub = self.hub.clone();
        let account = self.account;
        tokio::spawn(async move {
            while let Some(m) = from_engine.recv().await {
                let out: Vec<(u64, ServerMsg)> = {
                    let mut s = hub.inner.lock().unwrap();
                    if !s.conns.contains_key(&id) {
                        break;
                    }
                    s.handle(id, account, m)
                };
                for (to, msg) in out {
                    let tx = hub.inner.lock().unwrap().conns.get(&to).cloned();
                    if let Some(tx) = tx {
                        let _ = tx.send(msg).await;
                    }
                }
            }
            hub.inner.lock().unwrap().conns.remove(&id);
        });
        Ok(Channels { tx: to_server, rx: from_server })
    }

    async fn create_notebook(&self, req: CreateNotebook) -> Result<()> {
        let env = req.envelopes.into_iter().map(|e| (e.account, e.epoch, e.sealed)).collect();
        self.hub.inner.lock().unwrap().rosters.insert(req.notebook, (req.roster, env));
        Ok(())
    }

    async fn roster(&self, notebook: Uuid) -> Result<RosterBundle> {
        let s = self.hub.inner.lock().unwrap();
        let (roster, _) = s.rosters.get(&notebook).cloned().ok_or(Rejected(Reject::UnknownNotebook))?;
        let devices = s.device_lists.iter().map(|(a, d)| SignedDevices { account: *a, signed: d.clone() }).collect();
        let head = s.batches.get(&notebook).and_then(|v| v.last()).map_or(0, |b| b.seq);
        Ok(RosterBundle { roster, handovers: Vec::new(), devices, head })
    }

    async fn put_roster(&self, notebook: Uuid, req: PutRoster) -> Result<()> {
        let mut s = self.hub.inner.lock().unwrap();
        let e = s.rosters.get_mut(&notebook).ok_or(Rejected(Reject::UnknownNotebook))?;
        e.0 = req.roster;
        e.1.extend(req.envelopes.into_iter().map(|e| (e.account, e.epoch, e.sealed)));
        Ok(())
    }

    async fn member_keys(&self, notebook: Uuid) -> Result<MemberKeys> {
        let s = self.hub.inner.lock().unwrap();
        let (_, env) = s.rosters.get(&notebook).ok_or(Rejected(Reject::UnknownNotebook))?;
        let envelopes = env.iter().filter(|e| e.0 == self.account).map(|e| folio_cloud_proto::api::EnvelopeOut { epoch: e.1, sealed: e.2.clone() }).collect();
        Ok(MemberKeys { own_password: false, envelopes, slots: Vec::new() })
    }

    async fn batches_after(&self, notebook: Uuid, after: u64) -> Result<BatchPage> {
        let s = self.hub.inner.lock().unwrap();
        let all = s.batches.get(&notebook).cloned().unwrap_or_default();
        let head = all.last().map_or(0, |b| b.seq);
        Ok(BatchPage { batches: all.into_iter().filter(|b| b.seq > after).collect(), head, compacted_upto: 0 })
    }

    async fn get_snapshot(&self, notebook: Uuid, doc_key: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.hub.inner.lock().unwrap().snapshots.get(&(notebook, doc_key.to_string())).cloned())
    }

    async fn put_snapshot(&self, notebook: Uuid, doc_key: &str, sealed: Vec<u8>) -> Result<()> {
        self.hub.inner.lock().unwrap().snapshots.insert((notebook, doc_key.to_string()), sealed);
        Ok(())
    }

    async fn delete_notebook(&self, notebook: Uuid) -> Result<()> {
        let mut s = self.hub.inner.lock().unwrap();
        s.rosters.remove(&notebook);
        s.batches.remove(&notebook);
        s.snapshots.retain(|k, _| k.0 != notebook);
        s.blobs.retain(|k, _| k.0 != notebook);
        Ok(())
    }

    async fn get_blob(&self, notebook: Uuid, blob: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.hub.inner.lock().unwrap().blobs.get(&(notebook, blob.to_string())).cloned())
    }

    async fn put_blob(&self, notebook: Uuid, blob: &str, sealed: Vec<u8>) -> Result<()> {
        self.hub.inner.lock().unwrap().blobs.insert((notebook, blob.to_string()), sealed);
        Ok(())
    }
}

impl HubState {
    fn handle(&mut self, conn: u64, account: Uuid, m: ClientMsg) -> Vec<(u64, ServerMsg)> {
        let mut out = Vec::new();
        match m {
            ClientMsg::Hello { subs, .. } => {
                out.push((conn, ServerMsg::Welcome { minor: wire::PROTO_MINOR, account, server_time_ms: folio_log::now_ms(), limits: memory_limits() }));
                self.subscribe(conn, subs, &mut out);
            }
            ClientMsg::Subscribe { subs } => self.subscribe(conn, subs, &mut out),
            ClientMsg::Push { notebook, batch } => {
                let counter = folio_cloud_proto::seal::parse(&batch).map(|p| p.header.counter).unwrap_or(0);
                let v = self.batches.entry(notebook).or_default();
                let seq = v.last().map_or(0, |b| b.seq) + 1;
                v.push(StoredBatch { seq, sealed: batch.clone() });
                out.push((conn, ServerMsg::Ack { notebook, counter, seq }));
                for c in self.subs.get(&notebook).cloned().unwrap_or_default() {
                    if c != conn {
                        out.push((c, ServerMsg::Batch { notebook, seq, batch: batch.clone() }));
                    }
                }
            }
            ClientMsg::Ping { nonce } => out.push((conn, ServerMsg::Pong { nonce })),
            ClientMsg::Unsubscribe { notebooks } => {
                for nb in notebooks {
                    if let Some(v) = self.subs.get_mut(&nb) {
                        v.retain(|c| *c != conn);
                    }
                }
            }
            ClientMsg::Pong { .. } | ClientMsg::Presence { .. } => {}
        }
        out
    }

    fn subscribe(&mut self, conn: u64, subs: Vec<wire::Sub>, out: &mut Vec<(u64, ServerMsg)>) {
        for s in subs {
            self.subs.entry(s.notebook).or_default().push(conn);
            let mut last = s.cursor;
            for b in self.batches.get(&s.notebook).into_iter().flatten().filter(|b| b.seq > s.cursor) {
                last = b.seq;
                out.push((conn, ServerMsg::Batch { notebook: s.notebook, seq: b.seq, batch: b.sealed.clone() }));
            }
            out.push((conn, ServerMsg::CaughtUp { notebook: s.notebook, seq: last }));
        }
    }
}

fn memory_limits() -> Limits {
    Limits { max_batch_bytes: 4 * 1024 * 1024, max_snapshot_bytes: 512 * 1024 * 1024, max_blob_bytes: 64 * 1024 * 1024, batches_per_sec: 1000, quota_bytes: u64::MAX }
}
