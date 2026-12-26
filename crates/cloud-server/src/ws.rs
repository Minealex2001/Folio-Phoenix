//! One WebSocket per device (docs/PLAN_FOLIO_CLOUD.md 7.5), subscribed to several notebooks.
//!
//! The first frame must be `hello` (session, device, subscriptions). For each subscription the
//! server sends the batches after the device's cursor, then `caught_up`, then live batches. One task
//! owns the socket, so everything sent to a device is in order; for each notebook it remembers the
//! last seq sent and fills any gap from the database (a forward that overtook the backlog, a queue
//! overflow), so a device never misses a batch.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket};
use futures_util::stream::SplitSink;
use futures_util::{SinkExt as _, StreamExt as _};
use folio_cloud_proto::presence::MAX_SEALED;
use folio_cloud_proto::wire::{self, ClientMsg, ErrorCode, Reject, ServerMsg, Sub, WHOLE_NOTEBOOK, WireError};
use folio_cloud_proto::{Kind, Uuid};
use tokio::sync::{Notify, mpsc};

use crate::App;
use crate::db::{Authed, PushOutcome};
use crate::hub::{ConnTx, Fwd, QUEUE};

const HELLO_TIMEOUT: Duration = Duration::from_secs(15);
const PING_EVERY: Duration = Duration::from_secs(30);
const BACKLOG_PAGE: usize = 500;

type Sink = SplitSink<WebSocket, Message>;

async fn send(sink: &mut Sink, msg: &ServerMsg) -> anyhow::Result<()> {
    sink.send(Message::Binary(wire::encode(msg).into())).await?;
    Ok(())
}

fn unauthorized() -> ServerMsg {
    ServerMsg::Error { code: ErrorCode::Unauthorized, message: "unknown session or device".into() }
}

fn suspended() -> ServerMsg {
    ServerMsg::Error { code: ErrorCode::Suspended, message: "the account is suspended".into() }
}

struct Conn {
    app: Arc<App>,
    who: Authed,
    id: u64,
    tx: ConnTx,
    /// Notebook → last seq sent on this connection.
    subs: HashMap<Uuid, u64>,
    /// What the client says it speaks.
    minor: u16,
    /// Notebooks this connection said where it is in, and how much it says: messages since a moment.
    present: HashSet<Uuid>,
    said: (Instant, u32),
}

/// Presence messages of a connection in a second; the rest are dropped.
const PRESENCE_PER_SEC: u32 = 30;

pub async fn run(app: Arc<App>, socket: WebSocket) {
    app.connections.fetch_add(1, Ordering::Relaxed);
    let (mut sink, mut stream) = socket.split();
    let mut conn: Option<Conn> = None;
    let (tx, mut rx) = mpsc::channel::<Fwd>(QUEUE);
    let overflow = Arc::new(Notify::new());
    let res: anyhow::Result<()> = async {
        // Hello.
        let first = match tokio::time::timeout(HELLO_TIMEOUT, stream.next()).await {
            Ok(Some(Ok(Message::Binary(b)))) => b,
            _ => return Ok(()),
        };
        let (minor, device, session, subs) = match wire::decode::<ClientMsg>(&first) {
            Ok(ClientMsg::Hello { minor, device, session, subs }) => (minor, device, session, subs),
            Ok(_) => {
                send(&mut sink, &ServerMsg::Error { code: ErrorCode::BadMessage, message: "the first frame must be hello".into() }).await?;
                return Ok(());
            }
            Err(WireError::UnsupportedMajor { got, supported }) => {
                send(&mut sink, &ServerMsg::Error { code: ErrorCode::UnsupportedVersion { supported_major: supported }, message: format!("protocol {got} is not supported") }).await?;
                return Ok(());
            }
            Err(e) => {
                send(&mut sink, &ServerMsg::Error { code: ErrorCode::BadMessage, message: e.to_string() }).await?;
                return Ok(());
            }
        };
        let s2 = session.clone();
        let who = match app.db(move |db| db.session(&s2)).await? {
            Some(w) if w.device == device && (w.suspended || w.leaving.is_some()) => {
                send(&mut sink, &suspended()).await?;
                return Ok(());
            }
            Some(w) if w.device == device && w.proven => w,
            _ => {
                send(&mut sink, &unauthorized()).await?;
                return Ok(());
            }
        };
        let c = conn.insert(Conn { app: app.clone(), who: who.clone(), id: app.hub.conn_id(), tx: ConnTx { tx: tx.clone(), overflow: overflow.clone() }, subs: HashMap::new(), minor, present: HashSet::new(), said: (Instant::now(), 0) });
        app.hub.join_device(who.device, c.id, c.tx.clone());
        let (d2, acc) = (app.cfg.quota_bytes, who.account);
        // Checked again now that a removal would reach this connection.
        let (still, quota) = app.db(move |db| Ok((db.session(&session)?.is_some_and(|w| w.proven && !w.suspended && w.leaving.is_none()), db.quota_of(acc, d2)?))).await?;
        if !still {
            send(&mut sink, &unauthorized()).await?;
            return Ok(());
        }
        send(
            &mut sink,
            &ServerMsg::Welcome { minor: wire::PROTO_MINOR, account: who.account, server_time_ms: crate::db::now_ms(), limits: app.cfg.limits(quota) },
        )
        .await?;
        folio_log::debug("cloud: device connected", &[("device", folio_log::text(who.device.to_string())), ("subs", subs.len().into())]);
        // Registered first, then the requests already open: one may come twice, none is missed.
        app.hub.join_account(c.who.account, c.id, c.tx.clone());
        if minor >= wire::MINOR_ACCOUNT {
            for r in app.links.requests(c.who.account) {
                c.forward(&mut sink, Fwd::Account(Arc::new(ServerMsg::LinkRequested(r)))).await?;
            }
        }
        c.subscribe(&mut sink, subs).await?;
        let mut ping = tokio::time::interval(PING_EVERY);
        ping.tick().await;
        loop {
            tokio::select! {
                m = stream.next() => match m {
                    Some(Ok(Message::Binary(b))) => {
                        if !c.handle(&mut sink, &b).await? {
                            return Ok(());
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => return Ok(()),
                    Some(Ok(_)) => {}
                    Some(Err(e)) => {
                        folio_log::debug("cloud: socket error", &[("error", folio_log::err(&e))]);
                        return Ok(());
                    }
                },
                f = rx.recv() => match f {
                    Some(Fwd::Suspended) => return send(&mut sink, &suspended()).await,
                    Some(Fwd::DeviceRevoked) => return send(&mut sink, &unauthorized()).await,
                    Some(f) => c.forward(&mut sink, f).await?,
                    None => return Ok(()),
                },
                _ = overflow.notified() => return Ok(()),
                _ = ping.tick() => send(&mut sink, &ServerMsg::Ping { nonce: crate::db::now_ms() as u64 }).await?,
            }
        }
    }
    .await;
    if let Err(e) = res {
        folio_log::debug("cloud: connection ended with an error", &[("error", folio_log::err(&e))]);
    }
    if let Some(mut c) = conn {
        for nb in std::mem::take(&mut c.present) {
            c.present.insert(nb);
            c.away(nb);
        }
        app.hub.leave_account(c.who.account, c.id);
        app.hub.leave_device(c.who.device, c.id);
        app.hub.leave(c.id, c.subs.keys().copied().collect::<Vec<_>>());
    }
    let _ = sink.close().await;
    app.connections.fetch_sub(1, Ordering::Relaxed);
}

impl Conn {
    async fn subscribe(&mut self, sink: &mut Sink, subs: Vec<Sub>) -> anyhow::Result<()> {
        for s in subs {
            let (nb, account) = (s.notebook, self.who.account);
            let state = self
                .app
                .db(move |db| {
                    if let Err(r) = crate::check_member(db, nb, account) {
                        return Ok(Err(r));
                    }
                    let st = db.notebook(nb)?.unwrap_or_default();
                    let snap = db.snapshot(nb, WHOLE_NOTEBOOK)?.map_or(0, |x| x.0);
                    Ok(Ok((st, snap)))
                })
                .await?;
            let (st, snap) = match state {
                Ok(v) => v,
                Err(reason) => {
                    send(sink, &ServerMsg::SubscribeRefused { notebook: nb, reason }).await?;
                    continue;
                }
            };
            if s.cursor < st.compacted_upto {
                send(sink, &ServerMsg::CursorTooOld { notebook: nb, snapshot_upto: snap }).await?;
                continue;
            }
            // Register first, then send the backlog: anything stored meanwhile comes as a forward,
            // and the per-notebook mark drops what the backlog already sent.
            self.app.hub.subscribe(nb, self.id, self.tx.clone());
            self.subs.insert(nb, s.cursor);
            let last = self.send_from_db(sink, nb, s.cursor, None).await?;
            self.subs.insert(nb, last);
            send(sink, &ServerMsg::CaughtUp { notebook: nb, seq: last }).await?;
        }
        Ok(())
    }

    /// Send the stored batches after `from` (up to `upto`, or all). Returns the last seq sent.
    async fn send_from_db(&self, sink: &mut Sink, nb: Uuid, from: u64, upto: Option<u64>) -> anyhow::Result<u64> {
        let mut last = from;
        loop {
            let page = self
                .app
                .db(move |db| match upto {
                    Some(u) => db.batches_between(nb, last, u),
                    None => db.batches_after(nb, last, BACKLOG_PAGE),
                })
                .await?;
            let n = page.len();
            for b in page {
                last = b.seq;
                send(sink, &ServerMsg::Batch { notebook: nb, seq: b.seq, batch: b.sealed }).await?;
                self.app.metrics.sent();
            }
            if upto.is_some() || n < BACKLOG_PAGE {
                return Ok(last);
            }
        }
    }

    async fn forward(&mut self, sink: &mut Sink, f: Fwd) -> anyhow::Result<()> {
        match f {
            Fwd::Batch { notebook, seq, bytes } => {
                let Some(&last) = self.subs.get(&notebook) else { return Ok(()) };
                if seq <= last {
                    return Ok(());
                }
                if seq > last + 1 {
                    self.send_from_db(sink, notebook, last, Some(seq - 1)).await?;
                }
                send(sink, &ServerMsg::Batch { notebook, seq, batch: bytes.as_ref().clone() }).await?;
                self.app.metrics.sent();
                self.subs.insert(notebook, seq);
            }
            Fwd::MemberChanged { notebook } => send(sink, &ServerMsg::MemberChanged { notebook }).await?,
            Fwd::KeysChanged { notebook, epoch } => send(sink, &ServerMsg::KeysChanged { notebook, epoch }).await?,
            Fwd::Deleted { notebook } => {
                self.app.hub.leave(self.id, [notebook]);
                if self.subs.remove(&notebook).is_some() {
                    send(sink, &ServerMsg::SubscribeRefused { notebook, reason: Reject::UnknownNotebook }).await?;
                }
            }
            Fwd::Presence { notebook, from, sealed } => {
                if self.minor >= wire::MINOR_SHARE && self.subs.contains_key(&notebook) {
                    send(sink, &ServerMsg::Presence { notebook, from, sealed: sealed.as_ref().clone() }).await?;
                }
            }
            Fwd::Out { notebook } => {
                self.away(notebook);
                self.app.hub.leave(self.id, [notebook]);
                if self.subs.remove(&notebook).is_some() {
                    send(sink, &ServerMsg::SubscribeRefused { notebook, reason: Reject::NotMember }).await?;
                }
            }
            Fwd::DeviceRevoked | Fwd::Suspended => {}
            // The device that asks is not asked to help itself.
            Fwd::Account(m) => match &*m {
                _ if self.minor < wire::MINOR_ACCOUNT => {}
                ServerMsg::LinkRequested(r) if r.device == self.who.device => {}
                ServerMsg::InvitesChanged if self.minor < wire::MINOR_SHARE => {}
                ServerMsg::SettingsChanged { .. } if self.minor < wire::MINOR_SETTINGS => {}
                m => send(sink, m).await?,
            },
        }
        Ok(())
    }

    /// Returns false to close the connection.
    async fn handle(&mut self, sink: &mut Sink, frame: &[u8]) -> anyhow::Result<bool> {
        let msg = match wire::decode::<ClientMsg>(frame) {
            Ok(m) => m,
            Err(e) => {
                let code = match e {
                    WireError::UnsupportedMajor { supported, .. } => ErrorCode::UnsupportedVersion { supported_major: supported },
                    _ => ErrorCode::BadMessage,
                };
                send(sink, &ServerMsg::Error { code, message: e.to_string() }).await?;
                return Ok(false);
            }
        };
        match msg {
            ClientMsg::Push { notebook, batch } => self.push(sink, notebook, batch).await?,
            ClientMsg::Subscribe { subs } => self.subscribe(sink, subs).await?,
            ClientMsg::Unsubscribe { notebooks } => {
                self.app.hub.leave(self.id, notebooks.iter().copied());
                notebooks.iter().for_each(|nb| {
                    self.away(*nb);
                    self.subs.remove(nb);
                });
            }
            ClientMsg::Ping { nonce } => send(sink, &ServerMsg::Pong { nonce }).await?,
            ClientMsg::Pong { .. } => {}
            ClientMsg::Presence { notebook, sealed } => self.presence(notebook, sealed),
            ClientMsg::Hello { .. } => {
                send(sink, &ServerMsg::Error { code: ErrorCode::BadMessage, message: "hello was already sent".into() }).await?;
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Pass on where the device is to whoever has the notebook now. It is checked by them.
    fn presence(&mut self, notebook: Uuid, sealed: Vec<u8>) {
        if self.said.0.elapsed() >= Duration::from_secs(1) {
            self.said = (Instant::now(), 0);
        }
        self.said.1 += 1;
        if self.said.1 > PRESENCE_PER_SEC || sealed.is_empty() || sealed.len() > MAX_SEALED || !self.subs.contains_key(&notebook) {
            return;
        }
        self.present.insert(notebook);
        self.app.hub.forward(notebook, self.id, Fwd::Presence { notebook, from: self.who.device, sealed: Arc::new(sealed) });
    }

    /// Tell the others this device is no longer in the notebook, if it had said it was.
    fn away(&mut self, notebook: Uuid) {
        if self.present.remove(&notebook) {
            self.app.hub.forward(notebook, self.id, Fwd::Presence { notebook, from: self.who.device, sealed: Arc::default() });
        }
    }

    async fn push(&mut self, sink: &mut Sink, notebook: Uuid, batch: Vec<u8>) -> anyhow::Result<()> {
        // The counter, for the answer, even when the batch is refused.
        let (counter, kind) = folio_cloud_proto::seal::parse(&batch).map_or((0, Kind::Batch), |p| (p.header.counter, p.header.kind));
        let (kind, max) = if kind == Kind::Talk { (kind, crate::MAX_TALK.min(self.app.cfg.max_batch_bytes)) } else { (Kind::Batch, self.app.cfg.max_batch_bytes) };
        if let Err(reason) = self.app.rate_check(self.who.account) {
            self.app.metrics.refused();
            return send(sink, &ServerMsg::Rejected { notebook, counter, reason }).await;
        }
        let (app, who, conn) = (self.app.clone(), self.who.clone(), self.id);
        let b2 = Arc::new(batch);
        let size = b2.len();
        let res = self
            .app
            .db(move |db| {
                let (h, _) = match crate::check_sealed(db, &who, notebook, kind, Some(&[]), &b2, max) {
                    Ok(v) => v,
                    Err(r) => return Ok(Err((r, None))),
                };
                if db.device_revoked(who.device)? {
                    return Ok(Err((Reject::WrongDevice, None)));
                }
                // The head, when a snapshot up to it would make room.
                let room = |db: &mut crate::db::Db| -> anyhow::Result<Option<u64>> {
                    let head = db.notebook(notebook)?.unwrap_or_default().head;
                    Ok(app.want_room(notebook, db.batch_bytes(notebook, head)?).then_some(head))
                };
                let mut full = false;
                if !db.has_batch(notebook, who.device, h.counter, &b2)? {
                    match crate::check_space(db, &app.cfg, notebook, b2.len() as u64, true) {
                        Ok(over) => full = over,
                        Err(r @ Reject::QuotaExceeded { .. }) => return Ok(Err((r, room(db)?))),
                        Err(r) => return Ok(Err((r, None))),
                    }
                }
                let out = db.push(notebook, who.device, h.epoch, h.counter, &b2)?;
                // Forwarded while the database is still held: forwards leave in seq order, so the
                // other connections rarely see a gap they must fill from the database.
                if let PushOutcome::Stored { seq } = out {
                    app.hub.forward(notebook, conn, Fwd::Batch { notebook, seq, bytes: b2.clone() });
                }
                let snap = db.snapshot(notebook, WHOLE_NOTEBOOK)?.map_or(0, |x| x.0);
                Ok(Ok((out, snap, if full { room(db)? } else { None })))
            })
            .await;
        let need = |upto| ServerMsg::NeedSnapshot { notebook, doc_key: WHOLE_NOTEBOOK.into(), upto };
        let (out, snap, room) = match res {
            Ok(Ok(v)) => v,
            Ok(Err((reason, room))) => {
                self.app.metrics.refused();
                if let Some(upto) = room {
                    send(sink, &need(upto)).await?;
                }
                folio_log::debug("cloud: push refused", &[("notebook", folio_log::text(notebook.to_string())), ("reason", folio_log::text(reason.to_string()))]);
                if matches!(reason, Reject::TooLarge { .. } | Reject::Internal) {
                    let kind = if reason == Reject::Internal { "internal" } else { "too_large" };
                    self.app.note_error(kind, Some(self.who.account), "push".into());
                }
                return send(sink, &ServerMsg::Rejected { notebook, counter, reason }).await;
            }
            Err(e) => {
                self.app.note_error("internal", Some(self.who.account), "push".into());
                folio_log::error("cloud: push failed", &[("error", folio_log::err(&e))]);
                return send(sink, &ServerMsg::Rejected { notebook, counter, reason: Reject::Internal }).await;
            }
        };
        match out {
            PushOutcome::Stored { seq } => {
                self.app.metrics.stored(size);
                send(sink, &ServerMsg::Ack { notebook, counter, seq }).await?;
                if let Some(last) = self.subs.get_mut(&notebook) {
                    if seq == *last + 1 {
                        *last = seq;
                    }
                }
                if self.app.want_snapshot(notebook, seq, snap) || room.is_some() {
                    send(sink, &need(seq)).await?;
                }
            }
            PushOutcome::Duplicate { seq } => send(sink, &ServerMsg::Ack { notebook, counter, seq }).await?,
            PushOutcome::Replay { last } => send(sink, &ServerMsg::Rejected { notebook, counter, reason: Reject::CounterReplay { last } }).await?,
        }
        Ok(())
    }
}
