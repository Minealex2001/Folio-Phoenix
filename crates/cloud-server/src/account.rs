//! Account and key routes (docs/PLAN_FOLIO_CLOUD.md 7.5, docs/FOLIO_CLOUD_CRIPTO.md; bodies in
//! `folio_cloud_proto::api`, all CBOR):
//!
//! - email codes: 8 digits, kept as an HMAC with the server's code key, 10 minutes, 5 tries, a few
//!   per address and per IP address per hour. A code gives a session that can do nothing yet but prove
//!   itself (`http::ROUTES`): with the password, the recovery key, a passkey or another device. Holding the
//!   account key proves nothing: a stolen computer has it.
//! - OPAQUE: register and log in for the account (`acct:<id>`) or for a notebook's own password
//!   (`nb:<notebook>:<account>`). Every login start counts as a failure until it finishes well;
//!   after 10 in a row the record locks (15 min, doubling with each further one); nothing is
//!   ever deleted. Replacing an existing record needs, on this session and in the last 10 minutes: for the
//!   account, a successful login, the recovery key, or having just come in with a passkey or another
//!   device; for a notebook, a login of the same record or a proof of its member key.
//! - account keys, slots, signed device list; notebooks with a signed roster and envelopes.
//!
//! What the server checks is only what keeps it consistent (sizes, versions, signatures against
//! keys it stores); clients check everything again and trust nothing from here unsigned.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use folio_cloud_proto::account::{DeviceList, SlotKind};
use folio_cloud_proto::api::{
    AccountCard, AccountKeys, AccountSetup, AccountState, CreateNotebook, DevCode, DeviceRevoked, Devices, EmailStart, EmailVerify, MemberChallenge, MemberKeys, MemberProof, Notebooks, PutName, OpaqueFinish, OpaqueReply, OpaqueScope,
    OpaqueStart, PutAccountSlots, PutDeviceList, PutRoster, PutSlots, RecoveryProof, RosterBundle, SessionInfo, SignedDevices, Slot, UsedBlobs, UsedReply, Purge, RekeyNotebook, SignedPurge,
};
use folio_cloud_proto::api::team_log;
use folio_cloud_proto::crypto::{WRAP_OVERHEAD, ct_eq, hex};
use folio_cloud_proto::opaque;
use folio_cloud_proto::renew::{PLAIN_SLOT_LEN, SLOT_LEN};
use folio_cloud_proto::roster::{self, ENVELOPE_LEN, MAX_MEMBERS, OwnerPin, Roster};
use folio_cloud_proto::wire::{self, ApiError, Reject, Role, WireError};
use folio_cloud_proto::Uuid;
use hmac::{KeyInit as _, Mac as _};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

use crate::App;
use crate::db::{Authed, CodeCheck, LoginGate, Proved};
use crate::http::{HttpErr, Res, auth, auth_any, auth_returning, auth_unproven, cbor, plain};
use crate::hub::Fwd;
use crate::mail::{Lang, Mail};
use crate::own::tell;

/// How long a started OPAQUE login waits for its finish.
const LOGIN_WAIT: Duration = Duration::from_secs(120);
/// How long a proven password or recovery key allows what needs one.
const REAUTH: Duration = Duration::from_secs(600);
const MAX_SLOTS: usize = 4;

pub(crate) struct PendingLogin {
    owner: String,
    token_hash: Vec<u8>,
    state: Zeroizing<Vec<u8>>,
    until: Instant,
}

impl PendingLogin {
    pub(crate) fn expired(&self) -> bool {
        self.until <= Instant::now()
    }
}

pub(crate) fn body<T: serde::de::DeserializeOwned>(b: &[u8]) -> Result<T, HttpErr> {
    wire::decode(b).map_err(|e| match e {
        // (426: the app says which of the two has to update)
        WireError::UnsupportedMajor { supported, .. } => HttpErr(StatusCode::UPGRADE_REQUIRED, ApiError { reject: None, message: e.to_string(), proto_major: Some(supported) }),
        e => plain(StatusCode::BAD_REQUEST, &format!("bad request body: {e}")),
    })
}

pub(crate) fn normalize_email(e: &str) -> Option<String> {
    let e = e.trim().to_lowercase();
    (e.len() <= folio_cloud_proto::api::MAX_EMAIL && e.contains('@') && !e.starts_with('@') && !e.ends_with('@') && !e.chars().any(char::is_whitespace)).then_some(e)
}

/// The app answers it with a new device id and the same request.
pub(crate) fn device_taken() -> HttpErr {
    plain(StatusCode::CONFLICT, "device id belongs to another account or key")
}

/// A short hash of an address for the log (never the address).
pub(crate) fn email_tag(email: &str) -> String {
    hex(&Sha256::digest(email.as_bytes())[..6])
}

pub(crate) fn code_hash(app: &App, email: &str, code: &str) -> Vec<u8> {
    let mut m = <hmac::Hmac<Sha256>>::new_from_slice(&app.setup.code_key[..]).expect("HMAC takes any key length");
    m.update(email.as_bytes());
    m.update(&[0]);
    m.update(code.as_bytes());
    m.finalize().into_bytes().to_vec()
}

pub(crate) fn new_code() -> String {
    // Uniform over 10^8 (rejection sampling of a u32).
    loop {
        let r = u32::from_be_bytes(*folio_cloud_proto::crypto::random::<4>());
        if r < 4_200_000_000 {
            return format!("{:08}", r % 100_000_000);
        }
    }
}

/// Count a send against `key`'s hourly limit; false if over it.
pub(crate) fn under_limit(app: &App, key: String, per_hour: u32) -> bool {
    let mut m = app.code_sends.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let v = m.entry(key).or_default();
    v.retain(|t| now.duration_since(*t) < Duration::from_secs(3600));
    if v.len() >= per_hour as usize {
        return false;
    }
    v.push(now);
    true
}

/// One more code to `email`, asked from `peer`: within the hour's limits?
pub(crate) fn may_send_code(app: &App, peer: SocketAddr, email: &str) -> Result<(), HttpErr> {
    if under_limit(app, format!("ip:{}", crate::proxy::limit_key(peer.ip())), app.cfg.codes_per_ip_hour) && under_limit(app, format!("email:{email}"), app.cfg.codes_per_email_hour) {
        return Ok(());
    }
    folio_log::warn("auth: code send rate-limited", &[("email", folio_log::text(email_tag(email)))]);
    Err(Reject::RateLimited { retry_after_ms: 3_600_000 }.into())
}

/// What needs the password proved again, and it was not in the last minutes.
pub(crate) fn needs_reauth() -> HttpErr {
    Reject::ConfirmPassword.into()
}

/// The owner under which a session that came in with a passkey or another device may replace the account's
/// password, and nothing else that needs a [`grant_reauth`].
fn reset_owner(account: Uuid) -> String {
    format!("reset:{}", opaque::owner_account(account))
}

/// Someone who came in with a passkey or another device may have forgotten the password: they may set a new
/// one in the next minutes. A stolen computer has neither.
pub(crate) fn grant_reset(app: &App, token_hash: &[u8], account: Uuid) {
    grant_reauth(app, token_hash, &reset_owner(account));
}

fn reauth_key(token_hash: &[u8], owner: &str) -> String {
    format!("reauth:{}:{owner}", hex(token_hash))
}

fn grant_reauth(app: &App, token_hash: &[u8], owner: &str) {
    app.code_sends.lock().unwrap_or_else(|e| e.into_inner()).insert(reauth_key(token_hash, owner), vec![Instant::now()]);
}

/// Forget what every session proved for `owner` (the right to a [`grant_reset`] too).
fn drop_reauths(app: &App, owner: &str) {
    let end = format!(":{owner}");
    app.code_sends.lock().unwrap_or_else(|e| e.into_inner()).retain(|k, _| !(k.starts_with("reauth:") && k.ends_with(&end)));
}

pub(crate) fn has_reauth(app: &App, token_hash: &[u8], owner: &str) -> bool {
    app.code_sends.lock().unwrap_or_else(|e| e.into_inner()).get(&reauth_key(token_hash, owner)).and_then(|v| v.first()).is_some_and(|t| t.elapsed() < REAUTH)
}

fn owner_of_scope(who: &Authed, scope: OpaqueScope) -> String {
    match scope {
        OpaqueScope::Account => opaque::owner_account(who.account),
        OpaqueScope::Notebook(nb) => opaque::owner_notebook(nb, who.account),
    }
}

/// A session that proved itself, of an account with its keys.
pub(crate) async fn ready(app: &Arc<App>, headers: &HeaderMap) -> Result<Authed, HttpErr> {
    let who = auth(app, headers).await?;
    if !who.ready {
        return Err(plain(StatusCode::FORBIDDEN, "the account has no keys yet (finish the setup first)"));
    }
    Ok(who)
}

/// Tell the account by mail of a device it did not know, once its session proved itself.
pub(crate) fn welcome(app: &Arc<App>, who: &Authed, proved: Proved) {
    if proved == Proved::NewDevice {
        tell(app, who.account, Mail::NewDevice { device: who.device });
    }
}

/// The hash of the recovery key's proof to store with these slots: there is one exactly when a recovery slot is
/// put, so the key that proves is always the key that opens.
fn recovery_hash(slots: &[Slot], proof: Option<&[u8; 32]>) -> Result<Option<Vec<u8>>, HttpErr> {
    if slots.iter().any(|s| s.kind == SlotKind::Recovery) != proof.is_some() {
        return Err(plain(StatusCode::BAD_REQUEST, "a recovery slot and its proof go together"));
    }
    Ok(proof.map(|p| Sha256::digest(p).to_vec()))
}

/// Sizes and kinds: the account key may also have passkey slots (`passkeys`), a member key may not.
fn check_slots(slots: &[Slot]) -> Result<(), HttpErr> {
    slots_ok(slots, false, &[PLAIN_SLOT_LEN])
}

/// Of the account key: they may be of those that are renewed (`renew.rs`).
fn check_account_slots(slots: &[Slot], passkeys: bool) -> Result<(), HttpErr> {
    slots_ok(slots, passkeys, &[PLAIN_SLOT_LEN, SLOT_LEN])
}

fn slots_ok(slots: &[Slot], passkeys: bool, lens: &[usize]) -> Result<(), HttpErr> {
    if slots.len() > MAX_SLOTS || slots.iter().any(|s| matches!(s.kind, SlotKind::Prf(_)) && !passkeys) || slots.iter().any(|s| !lens.contains(&s.wrapped.len())) {
        return Err(plain(StatusCode::BAD_REQUEST, "bad slot"));
    }
    Ok(())
}

// ------------------------------------------------------------------ email codes

pub async fn email_start(State(app): State<Arc<App>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, b: Bytes) -> Res {
    let req: EmailStart = body(&b)?;
    let email = normalize_email(&req.email).ok_or_else(|| plain(StatusCode::BAD_REQUEST, "invalid email"))?;
    may_send_code(&app, peer, &email)?;
    let (e2, open) = (email.clone(), app.cfg.dev);
    // The answer is the same for everybody; only the owner of the address learns whether there is a code.
    let mail = if app.db(move |db| db.may_register(&e2, open)).await? {
        let code = Zeroizing::new(new_code());
        let (e2, h, ttl) = (email.clone(), code_hash(&app, &email, &code), app.cfg.code_ttl.as_millis() as i64);
        app.db(move |db| db.put_code(&e2, &h, ttl)).await?;
        Mail::Code { code }
    } else {
        Mail::NotInvited
    };
    let invited = matches!(mail, Mail::Code { .. });
    if app.mail(&email, mail, Lang::of(&headers)).await.is_err() {
        return Err(plain(StatusCode::BAD_GATEWAY, "the code could not be sent"));
    }
    folio_log::info("auth: code asked", &[("email", folio_log::text(email_tag(&email))), ("invited", invited.into())]);
    Ok(StatusCode::OK.into_response())
}

pub async fn email_verify(State(app): State<Arc<App>>, b: Bytes) -> Res {
    let req: EmailVerify = body(&b)?;
    let email = normalize_email(&req.email).ok_or_else(|| plain(StatusCode::BAD_REQUEST, "invalid email"))?;
    let code: String = req.code.chars().filter(char::is_ascii_digit).collect();
    let h = code_hash(&app, &email, &code);
    let tries = app.cfg.code_tries;
    let label: String = req.label.chars().take(64).collect();
    let (device, key) = (req.device, req.device_key);
    let (e2, open) = (email.clone(), app.cfg.dev);
    let out = app
        .db(move |db| {
            // Said before the code is spent: the app tries again with a new device (another account was here).
            if db.device_taken(db.account_by_email(&e2)?, device, &key)? {
                return Ok(Err(device_taken()));
            }
            match db.check_code(&e2, &h, tries)? {
                CodeCheck::Ok => {}
                CodeCheck::Wrong => return Ok(Err(plain(StatusCode::UNAUTHORIZED, "wrong code"))),
                CodeCheck::Gone => return Ok(Err(plain(StatusCode::GONE, "no valid code: ask for a new one"))),
            }
            if !db.may_register(&e2, open)? {
                return Ok(Err(plain(StatusCode::GONE, "no valid code: ask for a new one")));
            }
            if db.account_by_email(&e2)?.is_some_and(|a| db.is_suspended(a).unwrap_or(true)) {
                return Ok(Err(Reject::Suspended.into()));
            }
            let (account, created) = db.account_for_email(&e2)?;
            if created {
                db.accept_invite(&e2)?;
            }
            if !db.register_device(account, device, &key, &label)? {
                return Ok(Err(device_taken()));
            }
            let session = db.new_session(device)?;
            let state = if db.account_ready(account)? { AccountState::Ready } else { AccountState::New };
            Ok(Ok((SessionInfo { account, device, session, state }, created)))
        })
        .await?;
    let (info, created) = match out {
        Ok(v) => v,
        Err(e) => {
            folio_log::warn("auth: code refused", &[("email", folio_log::text(email_tag(&email))), ("status", (e.0.as_u16() as i64).into())]);
            return Err(e);
        }
    };
    folio_log::info(
        "auth: device signed in",
        &[("account", folio_log::text(info.account.to_string())), ("device", folio_log::text(info.device.to_string())), ("new_account", created.into())],
    );
    Ok(cbor(wire::encode(&info)))
}

pub async fn logout(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = auth_any(&app, &headers).await?;
    let h = who.token_hash.clone();
    app.db(move |db| db.delete_session(&h)).await?;
    Ok(StatusCode::OK.into_response())
}

/// This session is on somebody else's computer.
pub async fn brief(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = auth(&app, &headers).await?;
    app.db(move |db| db.make_brief(&who.token_hash)).await?;
    Ok(StatusCode::OK.into_response())
}

pub async fn dev_last_code(State(app): State<Arc<App>>, Query(q): Query<EmailQuery>) -> Res {
    let email = normalize_email(&q.email).ok_or_else(|| plain(StatusCode::BAD_REQUEST, "invalid email"))?;
    match app.mailer().last_code(&email) {
        Some(code) => Ok(axum::Json(DevCode { code }).into_response()),
        None => Err(plain(StatusCode::NOT_FOUND, "no code sent to that address")),
    }
}

#[derive(Deserialize)]
pub struct EmailQuery {
    pub(crate) email: String,
}

// ------------------------------------------------------------------ OPAQUE

/// The caller of an OPAQUE route: a session that has not proved itself only gets to the account's own record
/// (a notebook's is for members, once proven).
async fn opaque_caller(app: &Arc<App>, headers: &HeaderMap, scope: OpaqueScope) -> Result<Authed, HttpErr> {
    match scope {
        OpaqueScope::Account => auth_unproven(app, headers).await,
        OpaqueScope::Notebook(_) => ready(app, headers).await,
    }
}

/// [`opaque_caller`] of a login: the owner of an account being deleted proves itself with it, to keep it.
async fn login_caller(app: &Arc<App>, headers: &HeaderMap, scope: OpaqueScope) -> Result<Authed, HttpErr> {
    match scope {
        OpaqueScope::Account => auth_returning(app, headers).await,
        OpaqueScope::Notebook(_) => ready(app, headers).await,
    }
}

/// May this session put a password in `owner`'s record?
fn may_replace(app: &App, db: &crate::db::Db, who: &Authed, scope: OpaqueScope, owner: &str) -> anyhow::Result<Result<(), HttpErr>> {
    if scope == OpaqueScope::Account {
        // Without its keys the account holds nothing: a setup that was cut short after registering the
        // password starts over.
        if !db.account_ready(who.account)? {
            return Ok(Ok(()));
        }
        if !who.proven {
            return Ok(Err(Reject::Unproven.into()));
        }
        let may = has_reauth(app, &who.token_hash, owner) || has_reauth(app, &who.token_hash, &reset_owner(who.account));
        return Ok(if may { Ok(()) } else { Err(needs_reauth()) });
    }
    // A record of a notebook that has no password is what a change that did not finish left behind.
    let unused = matches!(scope, OpaqueScope::Notebook(nb) if db.notebook(nb)?.is_some() && !db.own_password(nb)?);
    // And that of a notebook the account is not in, an invitation it did not finish accepting.
    let unused = unused || matches!(scope, OpaqueScope::Notebook(nb) if db.role(nb, who.account)?.is_none());
    if db.opaque_record(owner)?.is_some() && !unused && !has_reauth(app, &who.token_hash, owner) {
        return Ok(Err(needs_reauth()));
    }
    Ok(Ok(()))
}

pub async fn register_start(State(app): State<Arc<App>>, headers: HeaderMap, b: Bytes) -> Res {
    let req: OpaqueStart = body(&b)?;
    let who = opaque_caller(&app, &headers, req.scope).await?;
    let owner = owner_of_scope(&who, req.scope);
    let (a, o) = (app.clone(), owner.clone());
    app.db(move |db| may_replace(&a, db, &who, req.scope, &o)).await??;
    let message = app.setup.opaque.register_start(&owner, &req.message).map_err(|_| plain(StatusCode::BAD_REQUEST, "bad OPAQUE message"))?;
    Ok(cbor(wire::encode(&OpaqueReply { login: None, message, tries_left: None })))
}

pub async fn register_finish(State(app): State<Arc<App>>, headers: HeaderMap, b: Bytes) -> Res {
    let req: OpaqueFinish = body(&b)?;
    let who = opaque_caller(&app, &headers, req.scope).await?;
    let owner = owner_of_scope(&who, req.scope);
    let record = opaque::server_register_finish(&req.message).map_err(|_| plain(StatusCode::BAD_REQUEST, "bad OPAQUE message"))?;
    let acc = who.account;
    let (scope, nb) = match req.scope {
        OpaqueScope::Account => ("account".to_string(), None),
        OpaqueScope::Notebook(nb) => (scope_tag(req.scope), Some(nb)),
    };
    if let Some(s) = &req.slot {
        match req.scope {
            OpaqueScope::Account => check_account_slots(std::slice::from_ref(s), false)?,
            OpaqueScope::Notebook(_) => check_slots(std::slice::from_ref(s))?,
        }
        if s.kind != SlotKind::Opaque {
            return Err(plain(StatusCode::BAD_REQUEST, "bad slot"));
        }
    }
    let (a, replaced) = (app.clone(), req.slot.is_some());
    app.db(move |db| {
        // Checked with the database held: nobody sets the account up in between.
        if let Err(e) = may_replace(&a, db, &who, req.scope, &owner)? {
            return Ok(Err(e));
        }
        let ready = db.account_ready(acc)?;
        match &req.slot {
            Some(_) if !ready => return Ok(Err(plain(StatusCode::BAD_REQUEST, "bad slot"))),
            // The slot the old password opened would be left behind.
            None if ready && nb.is_none() => return Ok(Err(plain(StatusCode::CONFLICT, "the account has its keys already: a new password comes with its slot"))),
            None => db.put_opaque_record(&owner, &record)?,
            Some(slot) => {
                if let Some(nb) = nb {
                    if let Err(r) = crate::check_member(db, nb, acc) {
                        return Ok(Err(HttpErr::from(r)));
                    }
                }
                db.replace_opaque_record(&owner, &record, acc, nb, slot)?;
            }
        }
        // The new password counts as proven for this session, and only for it: what others proved was the
        // earlier one (two devices creating the account at once do not mix).
        drop_reauths(&a, &owner);
        grant_reauth(&a, &who.token_hash, &owner);
        Ok(Ok(()))
    })
    .await??;
    if replaced && nb.is_none() {
        tell(&app, acc, Mail::NewPassword);
    }
    folio_log::info("auth: password registered", &[("account", folio_log::text(acc.to_string())), ("scope", folio_log::text(scope))]);
    Ok(StatusCode::OK.into_response())
}

fn scope_tag(s: OpaqueScope) -> String {
    match s {
        OpaqueScope::Account => "account".into(),
        OpaqueScope::Notebook(nb) => format!("notebook {nb}"),
    }
}

pub async fn login_start(State(app): State<Arc<App>>, headers: HeaderMap, b: Bytes) -> Res {
    let req: OpaqueStart = body(&b)?;
    let who = login_caller(&app, &headers, req.scope).await?;
    let owner = owner_of_scope(&who, req.scope);
    let o = owner.clone();
    let (gate, record) = app.db(move |db| Ok((db.login_attempt(&o)?, db.opaque_record(&o)?))).await?;
    let tries_left = match gate {
        LoginGate::Open { left } => left,
        LoginGate::LockedFor { ms } => {
            folio_log::warn("auth: password login locked", &[("account", folio_log::text(who.account.to_string())), ("ms", ms.into())]);
            return Err(HttpErr::from(Reject::RateLimited { retry_after_ms: ms as u64 }));
        }
    };
    let (message, state) = app.setup.opaque.login_start(&owner, record.as_deref(), &req.message).map_err(|_| plain(StatusCode::BAD_REQUEST, "bad OPAQUE message"))?;
    let id = Uuid::new_v4();
    {
        let mut m = app.logins.lock().unwrap_or_else(|e| e.into_inner());
        m.retain(|_, p| p.until > Instant::now());
        if m.len() > 100_000 {
            return Err(HttpErr::from(Reject::RateLimited { retry_after_ms: 1000 }));
        }
        m.insert(id, PendingLogin { owner, token_hash: who.token_hash.clone(), state, until: Instant::now() + LOGIN_WAIT });
    }
    Ok(cbor(wire::encode(&OpaqueReply { login: Some(id), message, tries_left })))
}

pub async fn login_finish(State(app): State<Arc<App>>, headers: HeaderMap, b: Bytes) -> Res {
    let req: OpaqueFinish = body(&b)?;
    let who = login_caller(&app, &headers, req.scope).await?;
    let owner = owner_of_scope(&who, req.scope);
    let pending = req.login.and_then(|id| app.logins.lock().unwrap_or_else(|e| e.into_inner()).remove(&id));
    let Some(p) = pending.filter(|p| p.owner == owner && p.token_hash == who.token_hash && p.until > Instant::now()) else {
        return Err(plain(StatusCode::BAD_REQUEST, "no such login in progress"));
    };
    if opaque::server_login_finish(&owner, &p.state, &req.message).is_err() {
        folio_log::warn("auth: password login failed", &[("account", folio_log::text(who.account.to_string())), ("scope", folio_log::text(scope_tag(req.scope)))]);
        return Err(plain(StatusCode::UNAUTHORIZED, "wrong password"));
    }
    let (o, h) = (owner.clone(), who.token_hash.clone());
    let live = app
        .db(move |db| {
            db.login_succeeded(&o)?;
            if req.scope == OpaqueScope::Account { db.prove_session(&h) } else { Ok(Proved::Known) }
        })
        .await?;
    if live == Proved::Gone {
        return Err(plain(StatusCode::UNAUTHORIZED, "unknown or expired session"));
    }
    grant_reauth(&app, &who.token_hash, &owner);
    welcome(&app, &who, live);
    folio_log::info("auth: password login", &[("account", folio_log::text(who.account.to_string())), ("scope", folio_log::text(scope_tag(req.scope)))]);
    Ok(StatusCode::OK.into_response())
}

// ------------------------------------------------------------------ account keys and devices

pub async fn account_setup(State(app): State<Arc<App>>, headers: HeaderMap, b: Bytes) -> Res {
    let who = auth_unproven(&app, &headers).await?;
    let req: AccountSetup = body(&b)?;
    check_account_slots(&req.slots, false)?;
    let recovery = recovery_hash(&req.slots, req.recovery_proof.as_ref())?;
    if !req.slots.iter().any(|s| s.kind == SlotKind::Opaque) {
        return Err(plain(StatusCode::BAD_REQUEST, "the encryption password's slot is required"));
    }
    if req.sealed_identity.len() != WRAP_OVERHEAD + 64 {
        return Err(plain(StatusCode::BAD_REQUEST, "bad sealed identity"));
    }
    let list = DeviceList::verify(&req.device_list, who.account, &req.identity.ed25519).map_err(|_| plain(StatusCode::BAD_REQUEST, "device list does not verify"))?;
    if list.device(&who.device).is_none_or(|d| d.ed25519 != who.device_key) {
        return Err(plain(StatusCode::BAD_REQUEST, "the device list must hold this device"));
    }
    let owner = opaque::owner_account(who.account);
    let (acc, a) = (who.account, app.clone());
    let done = app
        .db(move |db| {
            if db.opaque_record(&owner)?.is_none() {
                return Ok(Err(plain(StatusCode::BAD_REQUEST, "register the encryption password first")));
            }
            if db.account_ready(acc)? {
                return Ok(Err(plain(StatusCode::CONFLICT, "the account has its keys already")));
            }
            // The password registered must be this session's: its slot is made with it.
            if !has_reauth(&a, &who.token_hash, &owner) {
                return Ok(Err(needs_reauth()));
            }
            if !db.setup_account(acc, &req.identity, &req.sealed_identity, &req.device_list, list.version, &req.slots, recovery.as_deref(), &who.token_hash)? {
                return Ok(Err(plain(StatusCode::CONFLICT, "the account has its keys already")));
            }
            Ok(Ok(()))
        })
        .await?;
    done?;
    folio_log::info("auth: account keys set up", &[("account", folio_log::text(acc.to_string()))]);
    // Who invited this address can seal the invitation to it now.
    for o in app.db(move |db| db.inviters_of(acc)).await? {
        app.hub.notify(o, folio_cloud_proto::wire::ServerMsg::InvitesChanged);
    }
    Ok(StatusCode::OK.into_response())
}

pub async fn account_keys(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = ready(&app, &headers).await?;
    let acc = who.account;
    let out = app.db(move |db| Ok(db.account_keys(acc)?.map(|k| (k, db.account_slots(acc), db.renewed(acc, who.device))))).await?;
    let Some(((identity, sealed_identity, device_list), slots, renewed)) = out else { return Err(plain(StatusCode::NOT_FOUND, "no keys")) };
    let (former, line, boxed) = renewed?;
    Ok(cbor(wire::encode(&AccountKeys { account: acc, identity, sealed_identity, slots: slots?, device_list, renews: true, former, line, boxed })))
}

/// The session proves the account's recovery key. Tries are counted like a password's, apart from it.
pub async fn recover(State(app): State<Arc<App>>, headers: HeaderMap, b: Bytes) -> Res {
    let who = auth_returning(&app, &headers).await?;
    let req: RecoveryProof = body(&b)?;
    let (acc, h) = (who.account, who.token_hash.clone());
    let given = Sha256::digest(req.proof);
    let proved = app
        .db(move |db| {
            Ok(match db.check_recovery(acc, &given)? {
                Ok(right) => Ok(if right { db.prove_session(&h)? } else { Proved::Gone }),
                Err(ms) => Err(HttpErr::from(Reject::RateLimited { retry_after_ms: ms as u64 })),
            })
        })
        .await??;
    if proved == Proved::Gone {
        folio_log::warn("auth: recovery key refused", &[("account", folio_log::text(acc.to_string()))]);
        return Err(plain(StatusCode::UNAUTHORIZED, "wrong recovery key"));
    }
    grant_reauth(&app, &who.token_hash, &opaque::owner_account(acc));
    welcome(&app, &who, proved);
    folio_log::info("auth: recovery key proved", &[("account", folio_log::text(acc.to_string()))]);
    Ok(StatusCode::OK.into_response())
}

pub async fn put_account_slots(State(app): State<Arc<App>>, headers: HeaderMap, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: PutAccountSlots = body(&b)?;
    check_account_slots(&req.slots, true)?;
    let recovery = recovery_hash(&req.slots, req.recovery_proof.as_ref())?;
    if !has_reauth(&app, &who.token_hash, &opaque::owner_account(who.account)) {
        return Err(needs_reauth());
    }
    let acc = who.account;
    let new_key = app.db(move |db| {
        for s in &req.slots {
            if let SlotKind::Prf(c) = &s.kind {
                if db.passkey(c)?.is_none_or(|(owner, _)| owner != acc) {
                    return Ok(Err(plain(StatusCode::BAD_REQUEST, "slot for a passkey the account does not have")));
                }
            }
        }
        Ok(Ok(db.put_account_slots(acc, &req.slots, recovery.as_deref())?))
    })
    .await??;
    if new_key {
        tell(&app, acc, Mail::NewRecoveryKey);
    }
    folio_log::info("auth: account slots replaced", &[("account", folio_log::text(acc.to_string()))]);
    Ok(StatusCode::OK.into_response())
}

pub async fn put_device_list(State(app): State<Arc<App>>, headers: HeaderMap, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: PutDeviceList = body(&b)?;
    let acc = who.account;
    let proven = has_reauth(&app, &who.token_hash, &opaque::owner_account(acc));
    let notebooks = app
        .db(move |db| {
            let Some(identity) = db.identity_of(acc)? else { return Ok(Err(plain(StatusCode::NOT_FOUND, "no keys"))) };
            let list = match DeviceList::verify(&req.signed, acc, &identity.ed25519) {
                Ok(l) => l,
                Err(_) => return Ok(Err(plain(StatusCode::BAD_REQUEST, "device list does not verify"))),
            };
            if list.version != db.device_list_version(acc)? + 1 {
                return Ok(Err(plain(StatusCode::CONFLICT, "device list version is not the next one")));
            }
            let before = db.account_keys(acc)?.and_then(|k| DeviceList::verify(&k.2, acc, &identity.ed25519).ok());
            // One the server already removed (with the password) may leave the list later: a removal that
            // was cut short is finished without asking again.
            for d in before.iter().flat_map(|b| &b.devices).filter(|d| list.device(&d.id).is_none()) {
                if !proven && !db.device_revoked(d.id)? {
                    return Ok(Err(needs_reauth()));
                }
            }
            db.put_device_list(acc, &req.signed, list.version)?;
            Ok(Ok(db.notebook_ids_of(acc)?))
        })
        .await??;
    folio_log::info("auth: device list updated", &[("account", folio_log::text(acc.to_string()))]);
    for nb in notebooks {
        app.hub.forward(nb, 0, Fwd::MemberChanged { notebook: nb });
    }
    Ok(StatusCode::OK.into_response())
}

pub async fn revoke_device(State(app): State<Arc<App>>, headers: HeaderMap, Path(device): Path<Uuid>) -> Res {
    let who = ready(&app, &headers).await?;
    let acc = who.account;
    if device == who.device {
        return Err(plain(StatusCode::BAD_REQUEST, "a device does not remove itself: sign out"));
    }
    let proven = has_reauth(&app, &who.token_hash, &opaque::owner_account(acc));
    let last_counter = app
        .db(move |db| {
            let Some(d) = db.devices_of(acc)?.into_iter().find(|d| d.id == device) else {
                return Ok(Err(plain(StatusCode::NOT_FOUND, "no such device")));
            };
            // Again, for one already removed: nothing new is taken from anybody.
            if !proven && !d.revoked {
                return Ok(Err(needs_reauth()));
            }
            Ok(db.revoke_device(acc, device)?.ok_or_else(|| plain(StatusCode::NOT_FOUND, "no such device")))
        })
        .await??;
    app.links.end_of_device(&app, device);
    app.hub.revoke_device(device);
    folio_log::info("auth: device revoked", &[("account", folio_log::text(acc.to_string())), ("device", folio_log::text(device.to_string()))]);
    Ok(cbor(wire::encode(&DeviceRevoked { last_counter })))
}

pub async fn list_devices(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = ready(&app, &headers).await?;
    let devices = app.db(move |db| db.devices_of(who.account)).await?;
    Ok(cbor(wire::encode(&Devices { devices })))
}

pub async fn account_info(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = ready(&app, &headers).await?;
    let quota = app.cfg.quota_bytes;
    let a = app.clone();
    let (space, page) = app.db(move |db| Ok((db.space(who.account, quota)?, crate::billing::page(&a, db)?))).await?;
    let mut space = space.ok_or_else(|| plain(StatusCode::NOT_FOUND, "no such account"))?;
    space.plans_at = page;
    Ok(cbor(wire::encode(&space)))
}

pub async fn put_account_name(State(app): State<Arc<App>>, headers: HeaderMap, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let name = folio_cloud_proto::api::tidy_name(&body::<folio_cloud_proto::api::AccountName>(&b)?.name).ok_or_else(|| plain(StatusCode::BAD_REQUEST, "the name is too long"))?;
    if !under_limit(&app, format!("name:{}", who.account), 30) {
        return Err(plain(StatusCode::TOO_MANY_REQUESTS, "too many changes"));
    }
    app.db(move |db| db.set_name(who.account, &name)).await?;
    Ok(StatusCode::OK.into_response())
}

pub async fn lookup(State(app): State<Arc<App>>, headers: HeaderMap, Query(q): Query<EmailQuery>) -> Res {
    ready(&app, &headers).await?;
    let email = normalize_email(&q.email).ok_or_else(|| plain(StatusCode::BAD_REQUEST, "invalid email"))?;
    let card = app
        .db(move |db| {
            let Some(acc) = db.account_by_email(&email)? else { return Ok(None) };
            Ok(db.identity_of(acc)?.map(|identity| AccountCard { account: acc, identity }))
        })
        .await?;
    match card {
        Some(c) => Ok(cbor(wire::encode(&c))),
        None => Err(plain(StatusCode::NOT_FOUND, "no account with keys at that address")),
    }
}

// ------------------------------------------------------------------ notebooks: roster and keys

/// The envelopes of a new epoch. `owner` may get those of the earlier ones too: it may be new.
fn envelopes_ok(r: &Roster, env: &[folio_cloud_proto::api::EnvelopePut], epoch: u32, owner: Uuid) -> Result<Vec<(Uuid, u32, Vec<u8>)>, HttpErr> {
    if env.len() > MAX_MEMBERS + r.epochs.len() {
        return Err(plain(StatusCode::BAD_REQUEST, "too many envelopes"));
    }
    let mut out = Vec::new();
    for e in env {
        let earlier = e.account == owner && e.epoch >= 1 && e.epoch < epoch;
        if !(e.epoch == epoch || earlier) || e.sealed.len() != ENVELOPE_LEN || r.member(&e.account).and_then(|m| m.role_at(epoch)).is_none() {
            return Err(plain(StatusCode::BAD_REQUEST, "envelope for a non-member, another epoch, or of the wrong size"));
        }
        out.push((e.account, e.epoch, e.sealed.clone()));
    }
    // A new epoch: every current member gets its key.
    for m in r.current_members() {
        if !out.iter().any(|(a, e, _)| *a == m.account && *e == epoch) {
            return Err(plain(StatusCode::BAD_REQUEST, "a member has no envelope for the epoch"));
        }
    }
    Ok(out)
}

pub async fn create_notebook(State(app): State<Arc<App>>, headers: HeaderMap, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: CreateNotebook = body(&b)?;
    check_slots(&req.slots)?;
    let acc = who.account;
    let id = req.notebook;
    let res = app
        .db(move |db| {
            let Some(identity) = db.identity_of(acc)? else { return Ok(Err(plain(StatusCode::NOT_FOUND, "no keys"))) };
            let pin = OwnerPin { account: acc, ed25519: identity.ed25519, version: 0, handed_by: None };
            let r = match Roster::verify(&req.roster, id, Some(&pin), &[]) {
                Ok((r, _)) => r,
                Err(e) => return Ok(Err(plain(StatusCode::BAD_REQUEST, &format!("roster: {e}")))),
            };
            if r.version != 1 || r.owner != acc || r.epoch() != 1 || r.members.len() != 1 || r.members[0].identity != identity {
                return Ok(Err(plain(StatusCode::BAD_REQUEST, "a new notebook's roster is version 1, epoch 1, with its owner alone")));
            }
            if r.own_password != !req.slots.is_empty() {
                return Ok(Err(plain(StatusCode::BAD_REQUEST, "own-password notebooks carry the owner's member-key slots (and only they)")));
            }
            if r.own_password && db.opaque_record(&opaque::owner_notebook(id, acc))?.is_none() {
                return Ok(Err(plain(StatusCode::BAD_REQUEST, "register the notebook's password first")));
            }
            let env = match envelopes_ok(&r, &req.envelopes, 1, acc) {
                Ok(e) => e,
                Err(e) => return Ok(Err(e)),
            };
            if !db.create_notebook(id, &r, &req.roster, &env, &req.slots)? {
                return Ok(Err(plain(StatusCode::CONFLICT, "notebook id taken")));
            }
            Ok(Ok(r.own_password))
        })
        .await??;
    folio_log::info("cloud: notebook registered", &[("notebook", folio_log::text(id.to_string())), ("own_password", res.into())]);
    Ok(StatusCode::OK.into_response())
}

pub async fn list_notebooks(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = ready(&app, &headers).await?;
    let notebooks = app.db(move |db| db.notebooks_of(who.account)).await?;
    Ok(cbor(wire::encode(&Notebooks { notebooks })))
}

pub async fn join_size(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>) -> Res {
    let who = ready(&app, &headers).await?;
    let size = app
        .db(move |db| {
            if let Err(r) = crate::check_member(db, id, who.account) {
                return Ok(Err(r));
            }
            db.join_size(id).map(Ok)
        })
        .await??;
    Ok(cbor(wire::encode(&size)))
}

pub async fn put_used(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: UsedBlobs = body(&b)?;
    if !req.ids.iter().all(|i| folio_cloud_proto::keys::is_blob_id(i)) {
        return Err(plain(StatusCode::BAD_REQUEST, "invalid blob id"));
    }
    let ids: std::collections::HashSet<String> = req.ids.into_iter().collect();
    let audio: std::collections::HashSet<String> = req.audio.into_iter().collect();
    let reply = app
        .db(move |db| {
            match crate::check_member(db, id, who.account) {
                Ok(r) if r.may_write() => {}
                Ok(_) => return Ok(Err(Reject::ReadOnly)),
                Err(r) => return Ok(Err(r)),
            }
            if db.notebook(id)?.unwrap_or_default().head != req.cursor {
                return Ok(Ok(UsedReply { stale: true, missing: Vec::new() }));
            }
            Ok(Ok(UsedReply { stale: false, missing: db.note_used(id, &ids, &audio)? }))
        })
        .await??;
    Ok(cbor(wire::encode(&reply)))
}

pub async fn put_name(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: PutName = body(&b)?;
    if !folio_cloud_proto::names::valid_len(req.sealed.len()) {
        return Err(plain(StatusCode::BAD_REQUEST, "bad sealed name"));
    }
    app.db(move |db| {
        if let Err(r) = crate::check_member(db, id, who.account) {
            return Ok(Err(r));
        }
        db.put_name(who.account, id, &req.sealed).map(Ok)
    })
    .await??;
    Ok(StatusCode::OK.into_response())
}

/// Delete the notebook and everything stored for it. Only its owner, with the password proved again, but for
/// one that holds nothing yet (its first upload failed).
pub async fn delete_notebook(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>) -> Res {
    let who = ready(&app, &headers).await?;
    let blobs = app.blobs.clone();
    let proven = has_reauth(&app, &who.token_hash, &opaque::owner_account(who.account));
    app.db(move |db| {
        if db.owner_of(id)?.is_none() {
            return Ok(Err(HttpErr::from(Reject::UnknownNotebook)));
        }
        let Some(owner) = db.leads(id, who.account)? else { return Ok(Err(plain(StatusCode::FORBIDDEN, "only the owner deletes a notebook"))) };
        let empty = db.notebook(id)?.unwrap_or_default().head == 0 && db.snapshot(id, wire::WHOLE_NOTEBOOK)?.is_none();
        if !proven && !empty {
            return Ok(Err(needs_reauth()));
        }
        db.note_book(owner, who.account, team_log::DELETED, None, id, None)?;
        db.delete_notebook(id)?;
        // A file that cannot be deleted now goes when the server next starts.
        if let Err(e) = crate::delete_files(&*blobs, id) {
            folio_log::error("cloud: deleting a notebook's files failed", &[("notebook", folio_log::text(id.to_string())), ("error", folio_log::err(&e))]);
        }
        Ok(Ok(()))
    })
    .await??;
    folio_log::info("cloud: notebook deleted", &[("notebook", folio_log::text(id.to_string()))]);
    app.hub.forward(id, 0, Fwd::Deleted { notebook: id });
    Ok(StatusCode::OK.into_response())
}

/// A value sealed to the member key: who sends it back holds the key, and may replace the password it is
/// kept under.
pub async fn prove_start(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>) -> Res {
    let who = ready(&app, &headers).await?;
    let acc = who.account;
    let key = app
        .db(move |db| {
            if let Err(r) = crate::check_member(db, id, acc) {
                return Ok(Err(HttpErr::from(r)));
            }
            Ok(db.member_pub(id, acc)?.ok_or_else(|| plain(StatusCode::BAD_REQUEST, "the notebook has no password of its own")))
        })
        .await??;
    let value = folio_cloud_proto::crypto::random::<32>();
    let sealed = roster::seal_member_challenge(id, acc, &key, &value).map_err(|_| plain(StatusCode::BAD_REQUEST, "bad member key"))?;
    let challenge = Uuid::new_v4();
    let mut m = app.logins.lock().unwrap_or_else(|e| e.into_inner());
    m.retain(|_, p| p.until > Instant::now());
    if m.len() > 100_000 {
        return Err(HttpErr::from(Reject::RateLimited { retry_after_ms: 1000 }));
    }
    let owner = format!("prove:{}", opaque::owner_notebook(id, acc));
    m.insert(challenge, PendingLogin { owner, token_hash: who.token_hash.clone(), state: Zeroizing::new(value.to_vec()), until: Instant::now() + LOGIN_WAIT });
    drop(m);
    Ok(cbor(wire::encode(&MemberChallenge { challenge, sealed })))
}

pub async fn prove_finish(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: MemberProof = body(&b)?;
    let owner = opaque::owner_notebook(id, who.account);
    let pending = app.logins.lock().unwrap_or_else(|e| e.into_inner()).remove(&req.challenge);
    let ok = pending.is_some_and(|p| p.owner == format!("prove:{owner}") && p.token_hash == who.token_hash && !p.expired() && ct_eq(&p.state, &req.value));
    if !ok {
        folio_log::warn("auth: member key proof refused", &[("notebook", folio_log::text(id.to_string()))]);
        return Err(plain(StatusCode::UNAUTHORIZED, "wrong member key"));
    }
    grant_reauth(&app, &who.token_hash, &owner);
    Ok(StatusCode::OK.into_response())
}

pub async fn get_roster(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>) -> Res {
    let who = ready(&app, &headers).await?;
    let acc = who.account;
    let bundle = app
        .db(move |db| {
            // (who administrates a team may not be in every notebook of it)
            if db.leads(id, acc)?.is_none()
                && let Err(r) = crate::check_member(db, id, acc)
            {
                return Ok(Err(HttpErr::from(r)));
            }
            let Some((roster, _, handovers)) = db.roster(id)? else { return Ok(Err(HttpErr::from(Reject::UnknownNotebook))) };
            let accounts: Vec<Uuid> = Roster::peek(&roster).map(|(_, r)| r.members.iter().map(|m| m.account).collect()).unwrap_or_default();
            let devices = db.device_lists(&accounts)?.into_iter().map(|(account, signed)| SignedDevices { account, signed }).collect();
            let head = db.notebook(id)?.unwrap_or_default().head;
            let lines = db.lines(accounts)?;
            Ok(Ok(RosterBundle { lines, roster, handovers: handovers.into_iter().map(serde_bytes::ByteBuf::from).collect(), devices, head }))
        })
        .await??;
    Ok(cbor(wire::encode(&bundle)))
}

pub async fn put_roster(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: PutRoster = body(&b)?;
    let acc = who.account;
    let proven = has_reauth(&app, &who.token_hash, &opaque::owner_account(acc));
    let quota = app.cfg.quota_bytes;
    let (epoch_changed, epoch, came, went, admins) = app
        .db(move |db| {
            let Some(owner) = db.owner_of(id)? else { return Ok(Err(HttpErr::from(Reject::UnknownNotebook))) };
            if db.leads(id, acc)?.is_none() {
                return Ok(Err(plain(StatusCode::FORBIDDEN, "only the owner changes the roster")));
            }
            let (Some(identity), Some((_, version, _)), Some(nb)) = (db.identity_of(owner)?, db.roster(id)?, db.notebook(id)?) else {
                return Ok(Err(HttpErr::from(Reject::UnknownNotebook)));
            };
            let pin = OwnerPin { account: owner, ed25519: identity.ed25519, version, handed_by: None };
            let r = match Roster::verify(&req.roster, id, Some(&pin), &[]) {
                Ok((r, _)) => r,
                Err(e) => return Ok(Err(plain(StatusCode::BAD_REQUEST, &format!("roster: {e}")))),
            };
            if r.own_password != db.own_password(id)? {
                return Ok(Err(plain(StatusCode::BAD_REQUEST, "a notebook does not change between own password and none")));
            }
            let (from, to) = (db.team_of(owner)?, db.team_of(r.owner)?);
            if to.is_some() && r.member(&r.owner).map(|m| m.identity) != db.identity_of(r.owner)? {
                return Ok(Err(plain(StatusCode::BAD_REQUEST, "a team with another identity")));
            }
            if r.own_password && to.is_none() && r.member(&r.owner).is_none_or(|m| m.member_key.is_none()) {
                return Ok(Err(plain(StatusCode::BAD_REQUEST, "the owner has no key for the notebook's password")));
            }
            // To a team, or to its next identity. It has to be able to open what it gets.
            if r.owner != owner && to.is_some() {
                if from != to && !proven {
                    return Ok(Err(needs_reauth()));
                }
                if let Err(e) = db.may_hand(id, owner, r.owner, acc, quota)? {
                    return Ok(Err(e));
                }
                if !req.envelopes.iter().any(|e| e.account == r.owner && e.epoch == r.epoch()) {
                    return Ok(Err(plain(StatusCode::BAD_REQUEST, "the team has no envelope for the epoch")));
                }
            }
            // Handing it over cannot be undone by who does it, and its space is the new owner's from now on.
            if r.owner != owner && to.is_none() {
                if !proven {
                    return Ok(Err(needs_reauth()));
                }
                if db.role(id, r.owner)?.is_none() || !db.is_active(r.owner)? || db.used_bytes(r.owner)? + db.notebook_bytes(id)? > db.quota_of(r.owner, quota)? {
                    return Ok(Err(plain(StatusCode::UNPROCESSABLE_ENTITY, "that account cannot take the notebook (not a member, not in use, or without room)")));
                }
            }
            let changed = r.epoch() != nb.epoch;
            let env = if changed {
                match envelopes_ok(&r, &req.envelopes, r.epoch(), r.owner) {
                    Ok(e) => e,
                    Err(e) => return Ok(Err(e)),
                }
            } else {
                // Envelopes for members added now: the current epoch's key and, so they can read the
                // history, the keys of earlier epochs.
                if req.envelopes.iter().any(|e| e.epoch > nb.epoch || r.epoch_info(e.epoch).is_none() || e.sealed.len() != ENVELOPE_LEN || r.member(&e.account).and_then(|m| m.role_now(&r)).is_none()) {
                    return Ok(Err(plain(StatusCode::BAD_REQUEST, "bad envelope")));
                }
                req.envelopes.iter().map(|e| (e.account, e.epoch, e.sealed.clone())).collect()
            };
            let before = db.members_of(id)?;
            if !db.put_roster(id, &r, &req.roster, r.owner != owner, &env)? {
                return Ok(Err(plain(StatusCode::CONFLICT, "the notebook moved on (another roster, or a batch arrived): fetch it and try again")));
            }
            let after = db.members_of(id)?;
            let not_in = |a: &[Uuid], b: &[Uuid]| a.iter().filter(|m| !b.contains(m)).copied().collect::<Vec<_>>();
            let (came, went) = (not_in(&after, &before), not_in(&before, &after));
            // What a team's activity says of it.
            if let Some(t) = to.or(from) {
                if from != to {
                    db.note_book(if to.is_some() { r.owner } else { owner }, acc, if to.is_some() { team_log::MOVED } else { team_log::GIVEN }, to.is_none().then_some(r.owner), id, None)?;
                } else {
                    for (list, what) in [(&came, team_log::SHARED), (&went, team_log::UNSHARED)] {
                        for a in list.iter().filter(|a| db.email_of(**a).is_ok_and(|e| e.is_some())) {
                            if db.team_role(t, *a)?.is_none() {
                                db.note_book(owner, acc, what, Some(*a), id, r.member(a).and_then(|m| m.role_now(&r)).map(Role::as_str))?;
                            }
                        }
                    }
                }
            }
            // A team's notebook is for its admins to finish.
            let admins = if to.is_some() && from != to { db.leaders(r.owner)? } else { Vec::new() };
            Ok(Ok((changed, r.epoch(), came, went, admins)))
        })
        .await??;
    for a in admins {
        app.hub.notify(a, folio_cloud_proto::wire::ServerMsg::InvitesChanged);
    }
    folio_log::info("cloud: roster updated", &[("notebook", folio_log::text(id.to_string())), ("epoch", (epoch as i64).into()), ("new_epoch", epoch_changed.into())]);
    for m in went {
        app.hub.drop_account(id, m);
        app.hub.notify(m, folio_cloud_proto::wire::ServerMsg::InvitesChanged);
    }
    for m in came {
        app.hub.let_in(id, m);
        app.hub.notify(m, folio_cloud_proto::wire::ServerMsg::InvitesChanged);
    }
    app.hub.forward(id, 0, Fwd::MemberChanged { notebook: id });
    if epoch_changed {
        app.hub.forward(id, 0, Fwd::KeysChanged { notebook: id, epoch });
    }
    Ok(StatusCode::OK.into_response())
}

/// Give the notebook a password of its own, or take it away ([`RekeyNotebook`]). Either way the session proved the
/// password: it just registered the new one, or it holds the member key that goes away.
pub async fn rekey(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: RekeyNotebook = body(&b)?;
    check_slots(&req.slots)?;
    let acc = who.account;
    let password = opaque::owner_notebook(id, acc);
    let proven = has_reauth(&app, &who.token_hash, &password);
    let (own, epoch) = app
        .db(move |db| {
            let bad = |m: &str| Ok(Err(plain(StatusCode::BAD_REQUEST, m)));
            let Some(owner) = db.owner_of(id)? else { return Ok(Err(HttpErr::from(Reject::UnknownNotebook))) };
            if owner != acc {
                return Ok(Err(plain(StatusCode::FORBIDDEN, "only the owner changes how the notebook opens")));
            }
            let (Some(identity), Some((_, version, _)), Some(nb)) = (db.identity_of(acc)?, db.roster(id)?, db.notebook(id)?) else {
                return Ok(Err(HttpErr::from(Reject::UnknownNotebook)));
            };
            let pin = OwnerPin { account: acc, ed25519: identity.ed25519, version, handed_by: None };
            let r = match Roster::verify(&req.roster, id, Some(&pin), &[]) {
                Ok((r, _)) => r,
                Err(e) => return bad(&format!("roster: {e}")),
            };
            if r.version != version + 1 || r.epoch() != nb.epoch + 1 {
                return Ok(Err(plain(StatusCode::CONFLICT, "the notebook moved on: fetch it and try again")));
            }
            if r.own_password == db.own_password(id)? {
                return bad("the notebook opens like that already");
            }
            if r.owner != acc || r.current_members().any(|m| m.account != acc) || db.member_count(id)? != 1 {
                return bad("only a notebook with no other members");
            }
            if r.own_password != req.slots.iter().any(|s| s.kind == SlotKind::Opaque) || (!r.own_password && !req.slots.is_empty()) {
                return bad("a notebook with its own password carries the member key's slots (and only it)");
            }
            if !proven || (r.own_password && db.opaque_record(&password)?.is_none()) {
                return Ok(Err(needs_reauth()));
            }
            let mut epochs: Vec<u32> = req.envelopes.iter().map(|e| e.epoch).collect();
            epochs.sort_unstable();
            if req.envelopes.iter().any(|e| e.account != acc || e.sealed.len() != ENVELOPE_LEN) || !epochs.iter().copied().eq(1..=r.epoch()) {
                return bad("one envelope for the owner and each epoch");
            }
            let env: Vec<_> = req.envelopes.into_iter().map(|e| (e.account, e.epoch, e.sealed)).collect();
            if !db.rekey(id, &r, &req.roster, &env, &req.slots, &password)? {
                return Ok(Err(plain(StatusCode::CONFLICT, "the notebook moved on: fetch it and try again")));
            }
            Ok(Ok((r.own_password, r.epoch())))
        })
        .await??;
    folio_log::info("cloud: notebook opens another way", &[("notebook", folio_log::text(id.to_string())), ("own_password", own.into()), ("epoch", (epoch as i64).into())]);
    app.hub.forward(id, 0, Fwd::KeysChanged { notebook: id, epoch });
    Ok(StatusCode::OK.into_response())
}

/// Delete what is on the server again under the current keys ([`Purge`]).
pub async fn purge(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: SignedPurge = body(&b)?;
    let bad = |m: &str| plain(StatusCode::BAD_REQUEST, m);
    folio_cloud_proto::crypto::verify(&who.device_key, folio_cloud_proto::api::PURGE_CTX, &req.body, &req.sig).map_err(|_| HttpErr::from(Reject::BadSignature))?;
    let p: Purge = wire::decode(&req.body).map_err(|_| bad("bad request"))?;
    if p.notebook != id || p.blobs.len() > folio_cloud_proto::api::MAX_PURGE || !p.blobs.iter().all(|i| folio_cloud_proto::keys::is_blob_id(i)) {
        return Err(bad("bad request"));
    }
    let blobs = app.blobs.clone();
    let (batches, files) = app
        .db(move |db| {
            if db.leads(id, who.account)?.is_none() {
                return Ok(Err(plain(StatusCode::FORBIDDEN, "only the owner deletes what a notebook held")));
            }
            let nb = db.notebook(id)?.unwrap_or_default();
            if nb.epoch != p.epoch {
                return Ok(Err(HttpErr::from(Reject::WrongEpoch { expected: nb.epoch })));
            }
            if p.upto > 0 && db.snapshot(id, wire::WHOLE_NOTEBOOK)?.is_none_or(|(upto, ..)| upto < p.upto) {
                return Ok(Err(plain(StatusCode::CONFLICT, "no snapshot covers those batches")));
            }
            let batches = if p.upto > 0 { db.compact(id, p.upto, i64::MAX)?.0 } else { 0 };
            // Each device sends its versions again, sealed with the new keys.
            let old = db.drop_versions(id, crate::versions::Which::BeforeEpoch(nb.epoch))?;
            crate::delete_keys(&*blobs, old.iter().map(|g| g.0.as_str()));
            let gone = db.delete_blobs(id, &p.blobs)?;
            for g in &gone {
                // One that cannot be deleted now goes with the notebook.
                if let Err(e) = blobs.delete(&format!("blob/{id}/{g}")) {
                    folio_log::error("cloud: deleting an attachment failed", &[("notebook", folio_log::text(id.to_string())), ("error", folio_log::err(&e))]);
                }
            }
            Ok(Ok((batches, gone.len())))
        })
        .await??;
    folio_log::info("cloud: earlier contents deleted", &[("notebook", folio_log::text(id.to_string())), ("batches", batches.into()), ("files", files.into())]);
    Ok(StatusCode::OK.into_response())
}

pub async fn member_keys(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>) -> Res {
    let who = ready(&app, &headers).await?;
    let acc = who.account;
    let keys = app
        .db(move |db| {
            if let Err(r) = crate::check_member(db, id, acc) {
                return Ok(Err(HttpErr::from(r)));
            }
            Ok(Ok(MemberKeys { own_password: db.own_password(id)?, envelopes: db.envelopes_for(id, acc)?, slots: db.member_slots(id, acc)? }))
        })
        .await??;
    Ok(cbor(wire::encode(&keys)))
}

pub async fn put_member_slots(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, b: Bytes) -> Res {
    let who = ready(&app, &headers).await?;
    let req: PutSlots = body(&b)?;
    check_slots(&req.slots)?;
    let acc = who.account;
    let proven = has_reauth(&app, &who.token_hash, &opaque::owner_notebook(id, acc));
    app.db(move |db| {
        match crate::check_member(db, id, acc) {
            Err(r) => return Ok(Err(HttpErr::from(r))),
            Ok(Role::Owner | Role::Editor | Role::Reader) => {}
        }
        if !db.member_slots(id, acc)?.is_empty() && !proven {
            return Ok(Err(needs_reauth()));
        }
        db.put_member_slots(id, acc, &req.slots)?;
        Ok(Ok(()))
    })
    .await??;
    Ok(StatusCode::OK.into_response())
}
