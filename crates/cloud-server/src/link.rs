//! «Usar un equipo con sesión» on the server (messages in `folio_cloud_proto::link`): a new device that
//! has a session but cannot open the account key asks, a device of the account shows a code, and the
//! server carries their messages. It sees the locator, two SPAKE2 messages, two confirmations and a
//! wrapped key: nothing that lets it test codes offline.
//!
//! All in memory, gone after `link_ttl` (5 minutes). Per account: one request per new device and a few
//! an hour. Per request: [`MAX_TRIES`] runs and [`MAX_LOCATORS`] wrong locators, whatever the two
//! devices say. Only a device in the account's signed list may show a code. The new device's session has only
//! an email code behind it until the other device approves ([`grant`]), which proves it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use folio_cloud_proto::Uuid;
use folio_cloud_proto::account::DeviceList;
use folio_cloud_proto::api::{LinkAnswer, LinkClaim, LinkClaimed, LinkEnd, LinkGrant, LinkList, LinkOffer, LinkPhase, LinkRequest, LinkStarted, LinkView};
use folio_cloud_proto::crypto::{WRAP_OVERHEAD, ct_eq};
use folio_cloud_proto::link::{LOCATOR_LEN, MAX_TRIES, PAKE_LEN};
use folio_cloud_proto::wire::{self, Reject, ServerMsg};
use serde::Deserialize;
use tokio::sync::watch;

use crate::App;
use crate::account::{body, grant_reset, ready, under_limit};
use crate::db::{Authed, Proved};
use crate::http::{HttpErr, Res, auth_unproven, cbor, plain};

const MAX_LOCATORS: u32 = 5;
const PER_ACCOUNT_HOUR: u32 = 20;
const LONG_POLL: Duration = Duration::from_secs(25);

struct Link {
    account: Uuid,
    guest: (Uuid, [u8; 32], String),
    /// The new device's session (its hash): what the approval proves.
    guest_session: Vec<u8>,
    host: Option<(Uuid, [u8; 32])>,
    run: u32,
    locator: String,
    offer: Vec<u8>,
    bad_locators: u32,
    phase: LinkPhase,
    until: Instant,
    changed: watch::Sender<u64>,
}

impl Link {
    fn expires_in_ms(&self) -> u64 {
        self.until.saturating_duration_since(Instant::now()).as_millis() as u64
    }

    fn set(&mut self, phase: LinkPhase) {
        self.phase = phase;
        self.changed.send_modify(|n| *n += 1);
    }

    fn ended(&self) -> bool {
        matches!(self.phase, LinkPhase::Ended(_))
    }

    fn request(&self, link: Uuid) -> LinkRequest {
        LinkRequest { link, device: self.guest.0, device_key: self.guest.1, label: self.guest.2.clone(), expires_in_ms: self.expires_in_ms() }
    }
}

#[derive(Default)]
pub(crate) struct Links(Mutex<HashMap<Uuid, Link>>);

impl Links {
    fn with<R>(&self, f: impl FnOnce(&mut HashMap<Uuid, Link>) -> R) -> R {
        f(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// The requests of `account` still open.
    pub(crate) fn requests(&self, account: Uuid) -> Vec<LinkRequest> {
        self.with(|m| m.iter().filter(|(_, l)| l.account == account && !l.ended() && l.until > Instant::now()).map(|(id, l)| l.request(*id)).collect())
    }

    /// A device was removed: what it asked for, or was helping with, is over.
    pub(crate) fn end_of_device(&self, app: &App, device: Uuid) {
        self.with(|m| {
            for (id, l) in m.iter_mut().filter(|(_, l)| (l.guest.0 == device || l.host.is_some_and(|h| h.0 == device)) && !l.ended()) {
                end(app, *id, l, LinkEnd::Cancelled);
            }
        });
    }

    /// Run `f` on a live link of the caller's account.
    fn act<R>(&self, id: Uuid, who: &Authed, f: impl FnOnce(&mut Link) -> Result<R, HttpErr>) -> Result<R, HttpErr> {
        self.with(|m| match m.get_mut(&id) {
            Some(l) if l.account == who.account && l.until > Instant::now() => f(l),
            _ => Err(gone()),
        })
    }
}

fn gone() -> HttpErr {
    plain(StatusCode::GONE, "no such request, or it expired")
}

fn wrong_step() -> HttpErr {
    plain(StatusCode::CONFLICT, "the request is at another step")
}

fn only(ok: bool) -> Result<(), HttpErr> {
    if ok { Ok(()) } else { Err(plain(StatusCode::FORBIDDEN, "not this device's part")) }
}

fn size(ok: bool) -> Result<(), HttpErr> {
    if ok { Ok(()) } else { Err(plain(StatusCode::BAD_REQUEST, "bad size")) }
}

/// The caller, proven or not: the new device's part. Each route checks that it is the one that asked.
async fn guest(app: &Arc<App>, headers: &HeaderMap) -> Result<Authed, HttpErr> {
    let who = auth_unproven(app, headers).await?;
    if !who.ready {
        return Err(plain(StatusCode::FORBIDDEN, "the account has no keys yet (finish the setup first)"));
    }
    Ok(who)
}

/// The caller, if its device is in the account's signed list: it holds the account key.
async fn listed(app: &Arc<App>, headers: &HeaderMap) -> Result<Authed, HttpErr> {
    let who = ready(app, headers).await?;
    let (acc, dev, key) = (who.account, who.device, who.device_key);
    let ok = app
        .db(move |db| {
            let Some((identity, _, list)) = db.account_keys(acc)? else { return Ok(false) };
            Ok(DeviceList::verify(&list, acc, &identity.ed25519).is_ok_and(|l| l.device(&dev).is_some_and(|d| d.ed25519 == key)))
        })
        .await?;
    only(ok)?;
    Ok(who)
}

fn end(app: &App, id: Uuid, l: &mut Link, how: LinkEnd) {
    l.set(LinkPhase::Ended(how));
    folio_log::info("auth: device link ended", &[("link", folio_log::text(id.to_string())), ("how", folio_log::text(format!("{how:?}")))]);
    app.hub.notify(l.account, ServerMsg::LinkEnded { link: id });
}

pub async fn start(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = guest(&app, &headers).await?;
    if !under_limit(&app, format!("link:{}", who.account), PER_ACCOUNT_HOUR) {
        folio_log::warn("auth: device links rate-limited", &[("account", folio_log::text(who.account.to_string()))]);
        return Err(HttpErr::from(Reject::RateLimited { retry_after_ms: 3_600_000 }));
    }
    let dev = who.device;
    let label = app.db(move |db| db.device_label(dev)).await?;
    let id = Uuid::new_v4();
    let ttl = app.cfg.link_ttl;
    let request = app.links.with(|m| {
        // One at a time per new device: a new request replaces the earlier one.
        for (old, l) in m.iter_mut().filter(|(_, l)| l.guest.0 == who.device && !l.ended()) {
            end(&app, *old, l, LinkEnd::Cancelled);
        }
        let l = Link {
            account: who.account,
            guest: (who.device, who.device_key, label),
            guest_session: who.token_hash.clone(),
            host: None,
            run: 0,
            locator: String::new(),
            offer: Vec::new(),
            bad_locators: 0,
            phase: LinkPhase::Waiting,
            until: Instant::now() + ttl,
            changed: watch::Sender::new(1),
        };
        let r = l.request(id);
        m.insert(id, l);
        r
    });
    folio_log::info("auth: device link asked for", &[("account", folio_log::text(who.account.to_string())), ("device", folio_log::text(who.device.to_string())), ("link", folio_log::text(id.to_string()))]);
    app.hub.notify(who.account, ServerMsg::LinkRequested(request));
    let a = app.clone();
    tokio::spawn(async move {
        tokio::time::sleep(ttl).await;
        // Dropping the sender wakes whoever waits; they find it gone.
        if let Some(l) = a.links.with(|m| m.remove(&id)) {
            if !l.ended() {
                a.hub.notify(l.account, ServerMsg::LinkEnded { link: id });
            }
        }
    });
    Ok(cbor(wire::encode(&LinkStarted { link: id, expires_in_ms: ttl.as_millis() as u64 })))
}

pub async fn list(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = listed(&app, &headers).await?;
    Ok(cbor(wire::encode(&LinkList { requests: app.links.requests(who.account) })))
}

#[derive(Deserialize)]
pub struct Seen {
    #[serde(default)]
    seen: u64,
}

pub async fn view(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, Query(q): Query<Seen>) -> Res {
    let who = guest(&app, &headers).await?;
    let mut rx = app.links.act(id, &who, |l| {
        only(l.guest.0 == who.device || (who.proven && l.host.is_some_and(|h| h.0 == who.device)))?;
        Ok(l.changed.subscribe())
    })?;
    let _ = tokio::time::timeout(LONG_POLL, rx.wait_for(|n| *n > q.seen)).await;
    let v = app.links.act(id, &who, |l| {
        let guest = l.guest.0 == who.device;
        let phase = match &mut l.phase {
            LinkPhase::Answered { run, .. } if guest => LinkPhase::Offered { run: *run },
            LinkPhase::Granted { run, .. } if !guest => LinkPhase::Granted { run: *run, confirm: Vec::new(), wrapped: Vec::new() },
            // Given out once.
            LinkPhase::Granted { run, confirm, wrapped } => LinkPhase::Granted { run: *run, confirm: std::mem::take(confirm), wrapped: std::mem::take(wrapped) },
            p => p.clone(),
        };
        Ok(LinkView { seen: *l.changed.borrow(), phase, expires_in_ms: l.expires_in_ms() })
    })?;
    Ok(cbor(wire::encode(&v)))
}

/// The host's first run, or the next one after a wrong code.
pub async fn offer(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, b: Bytes) -> Res {
    let who = listed(&app, &headers).await?;
    let req: LinkOffer = body(&b)?;
    size(req.message.len() == PAKE_LEN && req.locator.len() == LOCATOR_LEN && req.locator.is_ascii())?;
    app.links.act(id, &who, |l| {
        only(l.guest.0 != who.device && l.host.is_none_or(|h| h.0 == who.device))?;
        let ok = match &l.phase {
            LinkPhase::Waiting => req.run == 1,
            LinkPhase::Answered { run, .. } => req.run == run + 1 && req.run <= MAX_TRIES,
            _ => false,
        };
        if !ok {
            return Err(wrong_step());
        }
        l.host = Some((who.device, who.device_key));
        l.run = req.run;
        l.locator = req.locator;
        l.offer = req.message;
        l.set(LinkPhase::Offered { run: req.run });
        Ok(())
    })?;
    Ok(StatusCode::OK.into_response())
}

/// The new device typed a code: the run whose locator it has.
pub async fn claim(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, b: Bytes) -> Res {
    let who = guest(&app, &headers).await?;
    let req: LinkClaim = body(&b)?;
    let out = app.links.act(id, &who, |l| {
        only(l.guest.0 == who.device)?;
        let (LinkPhase::Offered { run }, Some(host)) = (&l.phase, l.host) else { return Err(wrong_step()) };
        if !ct_eq(req.locator.as_bytes(), l.locator.as_bytes()) {
            l.bad_locators += 1;
            if l.bad_locators >= MAX_LOCATORS {
                end(&app, id, l, LinkEnd::Exhausted);
            }
            return Err(plain(StatusCode::UNAUTHORIZED, "wrong code"));
        }
        Ok(LinkClaimed { run: *run, message: l.offer.clone(), host: host.0, host_key: host.1 })
    })?;
    Ok(cbor(wire::encode(&out)))
}

pub async fn answer(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, b: Bytes) -> Res {
    let who = guest(&app, &headers).await?;
    let req: LinkAnswer = body(&b)?;
    size(req.message.len() == PAKE_LEN && req.confirm.len() == 32)?;
    app.links.act(id, &who, |l| {
        only(l.guest.0 == who.device)?;
        if l.phase != (LinkPhase::Offered { run: req.run }) {
            return Err(wrong_step());
        }
        l.set(LinkPhase::Answered { run: req.run, message: req.message, confirm: req.confirm });
        Ok(())
    })?;
    Ok(StatusCode::OK.into_response())
}

pub async fn grant(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, b: Bytes) -> Res {
    let who = listed(&app, &headers).await?;
    let req: LinkGrant = body(&b)?;
    size(req.confirm.len() == 32 && req.wrapped.len() == WRAP_OVERHEAD + 32)?;
    let may = |l: &Link| {
        only(l.host.is_some_and(|h| h.0 == who.device))?;
        if !matches!(&l.phase, LinkPhase::Answered { run, .. } if *run == req.run) {
            return Err(wrong_step());
        }
        Ok(())
    };
    // Proven before it is told: with the key in hand it goes straight on to the account.
    let (session, guest) = app.links.act(id, &who, |l| may(l).map(|()| (l.guest_session.clone(), l.guest.0)))?;
    let s2 = session.clone();
    match app.db(move |db| db.prove_session(&s2)).await? {
        Proved::Gone => return Err(gone()),
        Proved::NewDevice => crate::own::tell(&app, who.account, crate::mail::Mail::NewDevice { device: guest }),
        Proved::Known => {}
    }
    grant_reset(&app, &session, who.account);
    app.links.act(id, &who, |l| {
        may(l)?;
        l.set(LinkPhase::Granted { run: req.run, confirm: req.confirm, wrapped: req.wrapped });
        Ok(())
    })?;
    Ok(StatusCode::OK.into_response())
}

/// The new device opened the account.
pub async fn done(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>) -> Res {
    let who = guest(&app, &headers).await?;
    app.links.act(id, &who, |l| {
        only(l.guest.0 == who.device)?;
        if !matches!(l.phase, LinkPhase::Granted { .. }) {
            return Err(wrong_step());
        }
        end(&app, id, l, LinkEnd::Done);
        Ok(())
    })?;
    Ok(StatusCode::OK.into_response())
}

/// From the new device, or from any device of the account that could have helped.
pub async fn cancel(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>) -> Res {
    let who = guest(&app, &headers).await?;
    if !app.links.act(id, &who, |l| Ok(l.guest.0 == who.device))? {
        listed(&app, &headers).await?;
    }
    app.links.act(id, &who, |l| {
        if !l.ended() {
            // The host gives up after the last wrong code.
            let last = matches!(l.phase, LinkPhase::Answered { run, .. } if run >= MAX_TRIES) && l.guest.0 != who.device;
            end(&app, id, l, if last { LinkEnd::Exhausted } else { LinkEnd::Cancelled });
        }
        Ok(())
    })?;
    Ok(StatusCode::OK.into_response())
}
