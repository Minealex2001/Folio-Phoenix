//! Passkeys (WebAuthn, docs/FOLIO_CLOUD_CRIPTO.md, «Passkeys»), with `webauthn-rs`.
//!
//! - **Signing in is discoverable**: no address is sent and the options are the same for everybody, so
//!   nothing here tells whether an address has an account. Every failure of the finish is the same
//!   401; the log has the reason.
//! - A session opened with a passkey is proven (`http::ROUTES`), and may set a new encryption password in the
//!   next minutes.
//! - **Adding or removing** one needs a session that proved the encryption password or the recovery key in
//!   the last minutes.
//! - Challenges live in memory, are taken by the first finish that names them (right or wrong), expire,
//!   and are limited per client address.
//! - The PRF input goes in the options; the PRF **output** never reaches these routes (clients take it
//!   out of the credential before sending it; one that does not is refused). The slot it opens is put
//!   with `PUT /account/slots`.
//!
//! `desktop.rs` runs the same ceremonies from the browser page.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use folio_cloud_proto::account::CredId;
use folio_cloud_proto::api::{AccountState, PasskeyAdded, PasskeyList, PasskeyLoginFinish, PasskeyOptions, PasskeyRegisterFinish, PasskeySession, SessionInfo};
use folio_cloud_proto::crypto::b64url;
use folio_cloud_proto::wire::{self, Reject, ServerMsg};
use folio_cloud_proto::{Uuid, opaque, prf};
use webauthn_rs::prelude::{DiscoverableAuthentication, Passkey, PasskeyRegistration, PublicKeyCredential, RegisterPublicKeyCredential, Url};
use webauthn_rs::{Webauthn, WebauthnBuilder};

use crate::App;
use crate::account::{body, grant_reset, has_reauth, needs_reauth, ready, under_limit};
use crate::db::{Authed, token_hash};
use crate::http::{HttpErr, Res, cbor, plain};

/// Passkeys an account may have.
const MAX_PASSKEYS: usize = 20;
/// Ceremonies waiting at once, for the whole server.
const MAX_WAITING: usize = 50_000;
const MAX_LABEL: usize = 64;

pub(crate) enum Ceremony {
    Login(DiscoverableAuthentication),
    Register(PasskeyRegistration),
}

pub(crate) struct Waiting {
    pub(crate) ceremony: Ceremony,
    /// Who may finish it (registrations only): the session that started it.
    pub(crate) token_hash: Option<Vec<u8>>,
    until: Instant,
}

pub(crate) struct Passkeys {
    wa: Webauthn,
    /// The page's origin, without a final slash.
    pub(crate) origin: String,
    pub(crate) rp_id: String,
    waiting: Mutex<HashMap<Uuid, Waiting>>,
}

impl Passkeys {
    pub(crate) fn new(public_url: &str, rp_id: Option<&str>, android: &[crate::android::Cert]) -> Result<Passkeys> {
        let url = Url::parse(public_url.trim()).context("--public-url: not an address")?;
        if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
            bail!("--public-url: give only the scheme, the host and the port");
        }
        let host = url.domain().context("--public-url: passkeys need a domain name, not an IP address")?.to_string();
        if url.scheme() != "https" && !(url.scheme() == "http" && host == "localhost") {
            bail!("--public-url: passkeys need https:// (or http://localhost)");
        }
        let rp_id = rp_id.unwrap_or(&host);
        // Folio's website uses the passkeys of Folio's server: a browser lets it when both are of the same domain.
        let ours: Vec<Url> = crate::site::WEBSITES.iter().filter_map(|w| Url::parse(w).ok()).filter(|w| w.domain().is_some_and(|d| d.ends_with(&format!(".{rp_id}")))).chain(android.iter().filter_map(|c| Url::parse(&crate::android::origin(c)).ok())).collect();
        let wa = WebauthnBuilder::new(rp_id, &url).and_then(|b| ours.iter().fold(b.rp_name("Folio"), |b, w| b.append_allowed_origin(w)).build()).with_context(|| format!("--rp-id {rp_id} does not fit --public-url (it must be its host or a parent domain)"))?;
        let origin = url.origin().ascii_serialization();
        folio_log::info("auth: passkeys on", &[("rp_id", folio_log::text(rp_id)), ("origin", folio_log::text(&origin))]);
        Ok(Passkeys { wa, origin, rp_id: rp_id.into(), waiting: Mutex::default() })
    }

    pub(crate) fn forget_expired(&self) {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, w| w.until > Instant::now());
    }

    pub(crate) fn keep(&self, app: &App, ceremony: Ceremony, token_hash: Option<Vec<u8>>) -> Result<Uuid, HttpErr> {
        let id = Uuid::new_v4();
        let mut m = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        if m.len() >= MAX_WAITING {
            m.retain(|_, w| w.until > Instant::now());
            if m.len() >= MAX_WAITING {
                return Err(HttpErr::from(Reject::RateLimited { retry_after_ms: 1000 }));
            }
        }
        m.insert(id, Waiting { ceremony, token_hash, until: Instant::now() + app.cfg.passkey_ttl });
        Ok(id)
    }

    /// Take a ceremony: it is used up whatever happens next.
    pub(crate) fn take(&self, id: Uuid) -> Option<Waiting> {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner()).remove(&id).filter(|w| w.until > Instant::now())
    }

    /// Options for a discoverable sign-in, with the PRF input.
    pub(crate) fn login_options(&self) -> Result<(serde_json::Value, Ceremony)> {
        let (rcr, state) = self.wa.start_discoverable_authentication()?;
        let mut v = serde_json::to_value(&rcr)?;
        // webauthn-rs has this for the browser's autofill; ours starts from a button.
        v.as_object_mut().context("options")?.remove("mediation");
        ask_prf(&mut v)?;
        Ok((v, Ceremony::Login(state)))
    }

    /// Options for a new passkey of `account`: discoverable (the sign-in depends on it), with user
    /// verification, not on an authenticator that has one already, and with the PRF input.
    pub(crate) fn register_options(&self, account: Uuid, email: &str, existing: Vec<CredId>) -> Result<(serde_json::Value, Ceremony)> {
        let exclude = existing.iter().map(|c| c.bytes().into()).collect();
        let (ccr, state) = self.wa.start_passkey_registration(account, email, email, Some(exclude))?;
        let mut v = serde_json::to_value(&ccr)?;
        let sel = v.pointer_mut("/publicKey/authenticatorSelection").and_then(|s| s.as_object_mut()).context("options without a selection")?;
        sel.insert("residentKey".into(), "required".into());
        sel.insert("requireResidentKey".into(), true.into());
        ask_prf(&mut v)?;
        Ok((v, Ceremony::Register(state)))
    }

    /// Check a new passkey: its id and what to store.
    pub(crate) fn check_new(&self, ceremony: Ceremony, credential: &str) -> Result<(CredId, String), HttpErr> {
        let refused = |why: String| {
            folio_log::warn("auth: new passkey refused", &[("reason", folio_log::text(why))]);
            plain(StatusCode::BAD_REQUEST, "the passkey was not accepted")
        };
        let Ceremony::Register(state) = ceremony else { return Err(refused("another kind of ceremony".into())) };
        no_prf_output(credential)?;
        let reg: RegisterPublicKeyCredential = serde_json::from_str(credential).map_err(|e| refused(e.to_string()))?;
        let pk = self.wa.finish_passkey_registration(&reg, &state).map_err(|e| refused(format!("{e:?}")))?;
        let id = CredId::from_bytes(pk.cred_id().as_ref()).ok_or_else(|| refused("bad credential id".into()))?;
        let json = serde_json::to_string(&pk).map_err(|e| refused(e.to_string()))?;
        Ok((id, json))
    }

    /// Check a sign-in: whose passkey it is. One answer for every failure.
    pub(crate) async fn check_login(&self, app: &Arc<App>, ceremony: Ceremony, credential: &str) -> Result<(Uuid, CredId), HttpErr> {
        no_prf_output(credential)?;
        match self.login(app, ceremony, credential).await {
            Ok(v) => Ok(v),
            Err(e) => {
                folio_log::warn("auth: passkey sign-in refused", &[("reason", folio_log::err(&e))]);
                Err(plain(StatusCode::UNAUTHORIZED, "the passkey was not accepted"))
            }
        }
    }

    async fn login(&self, app: &Arc<App>, ceremony: Ceremony, credential: &str) -> Result<(Uuid, CredId)> {
        let (user, id, cred) = self.whose(credential)?;
        let i2 = id.clone();
        let (account, stored) = app.db(move |db| db.passkey(&i2)).await?.context("unknown passkey")?;
        if account != user {
            bail!("the passkey names another account");
        }
        let json = self.check_use(ceremony, &cred, &stored)?;
        let i2 = id.clone();
        app.db(move |db| db.passkey_used(&i2, &json)).await?;
        Ok((account, id))
    }

    /// Who a credential says it is from: nothing is checked yet ([`Passkeys::check_use`]).
    pub(crate) fn whose(&self, credential: &str) -> Result<(Uuid, CredId, PublicKeyCredential)> {
        let cred: PublicKeyCredential = serde_json::from_str(credential)?;
        let (user, id) = self.wa.identify_discoverable_authentication(&cred).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        let id = CredId::from_bytes(id).context("bad credential id")?;
        Ok((user, id, cred))
    }

    /// Check the use of a `stored` passkey: what to store in its place.
    pub(crate) fn check_use(&self, ceremony: Ceremony, cred: &PublicKeyCredential, stored: &str) -> Result<String> {
        let Ceremony::Login(state) = ceremony else { bail!("another kind of ceremony") };
        let mut pk: Passkey = serde_json::from_str(stored)?;
        let res = self.wa.finish_discoverable_authentication_v2(cred, state, &pk).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        pk.update_credential(&res);
        Ok(serde_json::to_string(&pk)?)
    }
}

fn ask_prf(v: &mut serde_json::Value) -> Result<()> {
    let pk = v.pointer_mut("/publicKey").and_then(|p| p.as_object_mut()).context("options without publicKey")?;
    let ext = pk.entry("extensions").or_insert_with(|| serde_json::json!({}));
    ext.as_object_mut().context("extensions")?.insert("prf".into(), serde_json::json!({ "eval": { "first": b64url(prf::PRF_INPUT) } }));
    Ok(())
}

/// The PRF output opens the account key: a client that sends it here has a bug, and must not pass
/// unnoticed.
fn no_prf_output(credential: &str) -> Result<(), HttpErr> {
    let v: serde_json::Value = serde_json::from_str(credential).map_err(|_| plain(StatusCode::BAD_REQUEST, "bad credential"))?;
    for ext in ["clientExtensionResults", "extensions"] {
        if v.pointer(&format!("/{ext}/prf/results")).is_some_and(|r| !r.is_null()) {
            folio_log::error("auth: a client sent a passkey's PRF output; refused", &[]);
            return Err(plain(StatusCode::BAD_REQUEST, "the PRF output must not leave the device"));
        }
    }
    Ok(())
}

pub(crate) fn enabled(app: &App) -> Result<&Passkeys, HttpErr> {
    app.passkeys.as_ref().ok_or_else(|| plain(StatusCode::NOT_IMPLEMENTED, "this server has no public address set, so no passkeys"))
}

pub(crate) fn limit(app: &App, peer: SocketAddr) -> Result<(), HttpErr> {
    if under_limit(app, format!("passkey:{}", crate::proxy::limit_key(peer.ip())), app.cfg.passkeys_per_ip_hour) {
        return Ok(());
    }
    folio_log::warn("auth: passkey ceremonies rate-limited", &[]);
    Err(HttpErr::from(Reject::RateLimited { retry_after_ms: 3_600_000 }))
}

/// A ready account's session with a recent reauthentication.
pub(crate) async fn proven(app: &Arc<App>, headers: &HeaderMap) -> Result<Authed, HttpErr> {
    let who = ready(app, headers).await?;
    if !has_reauth(app, &who.token_hash, &opaque::owner_account(who.account)) {
        return Err(needs_reauth());
    }
    Ok(who)
}

pub(crate) fn label(s: &str) -> String {
    s.trim().chars().filter(|c| !c.is_control()).take(MAX_LABEL).collect()
}

/// The email and passkeys of `account`, for new registration options.
pub(crate) async fn register_ceremony(app: &Arc<App>, pk: &Passkeys, account: Uuid) -> Result<(serde_json::Value, Ceremony), HttpErr> {
    let (email, existing) = app.db(move |db| Ok((db.email_of(account)?.context("no such account")?, db.passkeys_of(account)?))).await?;
    if existing.len() >= MAX_PASSKEYS {
        return Err(plain(StatusCode::CONFLICT, "the account has too many passkeys"));
    }
    Ok(pk.register_options(account, &email, existing.into_iter().map(|p| p.credential).collect())?)
}

pub(crate) async fn store_new(app: &Arc<App>, account: Uuid, cred: &CredId, passkey: String, label: String) -> Result<(), HttpErr> {
    let (c, name) = (cred.clone(), label.clone());
    if !app.db(move |db| db.add_passkey(account, &c, &passkey, &label, MAX_PASSKEYS)).await? {
        return Err(plain(StatusCode::CONFLICT, "that passkey is registered already, or the account has too many"));
    }
    crate::own::tell(app, account, crate::mail::Mail::NewPasskey { label: name });
    folio_log::info("auth: passkey added", &[("account", folio_log::text(account.to_string()))]);
    app.hub.notify(account, ServerMsg::PasskeysChanged);
    Ok(())
}

/// A session for `device` on `account`, after its passkey was checked.
pub(crate) async fn open_session(app: &Arc<App>, account: Uuid, credential: CredId, device: Uuid, key: [u8; 32], name: &str) -> Result<PasskeySession, HttpErr> {
    let name = label(name);
    let out = app
        .db(move |db| {
            // The account or the passkey may have gone since the check.
            let (Some(email), true) = (db.email_of(account)?, db.passkey(&credential)?.is_some_and(|(a, _)| a == account)) else {
                return Ok(Err(plain(StatusCode::UNAUTHORIZED, "the passkey was not accepted")));
            };
            if db.is_suspended(account)? {
                return Ok(Err(Reject::Suspended.into()));
            }
            if !db.register_device(account, device, &key, &name)? {
                return Ok(Err(crate::account::device_taken()));
            }
            let session = db.new_session(device)?;
            let proved = db.prove_session(&token_hash(&session))?;
            let state = if db.account_ready(account)? { AccountState::Ready } else { AccountState::New };
            Ok(Ok((PasskeySession { session: SessionInfo { account, device, session, state }, email, credential }, proved)))
        })
        .await??;
    let (out, proved) = out;
    if proved == crate::db::Proved::NewDevice {
        crate::own::tell(app, account, crate::mail::Mail::NewDevice { device });
    }
    grant_reset(app, &token_hash(&out.session.session), account);
    folio_log::info("auth: device signed in with a passkey", &[("account", folio_log::text(account.to_string())), ("device", folio_log::text(device.to_string()))]);
    Ok(out)
}

// ------------------------------------------------------------------ routes (native clients)

pub async fn login_start(State(app): State<Arc<App>>, ConnectInfo(peer): ConnectInfo<SocketAddr>) -> Res {
    let pk = enabled(&app)?;
    limit(&app, peer)?;
    let (options, ceremony) = pk.login_options()?;
    let challenge = pk.keep(&app, ceremony, None)?;
    Ok(cbor(wire::encode(&PasskeyOptions { challenge, options: options.to_string(), origin: pk.origin.clone() })))
}

pub async fn login_finish(State(app): State<Arc<App>>, b: Bytes) -> Res {
    let pk = enabled(&app)?;
    let req: PasskeyLoginFinish = body(&b)?;
    // Before the challenge is spent: see [`crate::account::device_taken`].
    if let Ok((_, id, _)) = pk.whose(&req.credential) {
        let (device, key) = (req.device, req.device_key);
        if app.db(move |db| Ok(match db.passkey(&id)? { Some((a, _)) => db.device_taken(Some(a), device, &key)?, None => false })).await? {
            return Err(crate::account::device_taken());
        }
    }
    let Some(w) = pk.take(req.challenge).filter(|w| w.token_hash.is_none()) else {
        return Err(plain(StatusCode::GONE, "no such challenge: start again"));
    };
    let (account, cred) = pk.check_login(&app, w.ceremony, &req.credential).await?;
    let s = open_session(&app, account, cred, req.device, req.device_key, &req.label).await?;
    Ok(cbor(wire::encode(&s)))
}

pub async fn register_start(State(app): State<Arc<App>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap) -> Res {
    let pk = enabled(&app)?;
    let who = proven(&app, &headers).await?;
    limit(&app, peer)?;
    let (options, ceremony) = register_ceremony(&app, pk, who.account).await?;
    let challenge = pk.keep(&app, ceremony, Some(who.token_hash))?;
    Ok(cbor(wire::encode(&PasskeyOptions { challenge, options: options.to_string(), origin: pk.origin.clone() })))
}

pub async fn register_finish(State(app): State<Arc<App>>, headers: HeaderMap, b: Bytes) -> Res {
    let pk = enabled(&app)?;
    let who = proven(&app, &headers).await?;
    let req: PasskeyRegisterFinish = body(&b)?;
    let Some(w) = pk.take(req.challenge).filter(|w| w.token_hash.as_deref() == Some(&who.token_hash[..])) else {
        return Err(plain(StatusCode::GONE, "no such challenge: start again"));
    };
    let (cred, json) = pk.check_new(w.ceremony, &req.credential)?;
    store_new(&app, who.account, &cred, json, label(&req.label)).await?;
    Ok(cbor(wire::encode(&PasskeyAdded { credential: cred })))
}

pub async fn list(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = ready(&app, &headers).await?;
    let passkeys = app.db(move |db| db.passkeys_of(who.account)).await?;
    Ok(cbor(wire::encode(&PasskeyList { passkeys })))
}

pub async fn remove(State(app): State<Arc<App>>, headers: HeaderMap, Path(cred): Path<String>) -> Res {
    let who = proven(&app, &headers).await?;
    let cred = CredId::parse(&cred).ok_or_else(|| plain(StatusCode::NOT_FOUND, "no such passkey"))?;
    let acc = who.account;
    if !app.db(move |db| db.delete_passkey(acc, &cred)).await? {
        return Err(plain(StatusCode::NOT_FOUND, "no such passkey"));
    }
    folio_log::info("auth: passkey removed", &[("account", folio_log::text(acc.to_string()))]);
    app.hub.notify(acc, ServerMsg::PasskeysChanged);
    Ok(StatusCode::OK.into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_address_and_rp_id() {
        for (url, rp) in [("https://api.example.org", None), ("https://api.example.org/", Some("example.org")), ("http://localhost:23650", None)] {
            assert!(Passkeys::new(url, rp, &[]).is_ok(), "{url}");
        }
        for (url, rp) in [("http://api.example.org", None), ("http://127.0.0.1:23650", None), ("https://api.example.org", Some("other.org")), ("https://api.example.org/x", None), ("nothing", None)] {
            assert!(Passkeys::new(url, rp, &[]).is_err(), "{url}");
        }
    }

    #[test]
    fn only_folios_server_takes_folios_website() {
        let takes = |url: &str, rp| Passkeys::new(url, rp, &[]).unwrap().wa.get_allowed_origins().iter().map(|o| o.origin().ascii_serialization()).collect::<Vec<_>>();
        assert_eq!(takes("https://api.folio.com.es", Some("folio.com.es")), ["https://api.folio.com.es", "https://app.folio.com.es"]);
        assert_eq!(takes("https://cloud-dev.folio.com.es", None), ["https://cloud-dev.folio.com.es"]);
        assert_eq!(takes("https://folio.example.org", None), ["https://folio.example.org"]);
    }

    #[test]
    fn options_ask_for_a_discoverable_passkey_with_prf() {
        let p = Passkeys::new("http://localhost:1", None, &[]).unwrap();
        let first = b64url(prf::PRF_INPUT);
        let (v, _) = p.register_options(Uuid::new_v4(), "a@example.test", vec![CredId::from_bytes(&[1; 16]).unwrap()]).unwrap();
        assert_eq!(v.pointer("/publicKey/authenticatorSelection/residentKey").unwrap(), "required");
        assert_eq!(v.pointer("/publicKey/authenticatorSelection/userVerification").unwrap(), "required");
        assert_eq!(v.pointer("/publicKey/extensions/prf/eval/first").unwrap(), &first);
        assert_eq!(v.pointer("/publicKey/excludeCredentials/0/id").unwrap(), &b64url(&[1; 16]));
        let (v, _) = p.login_options().unwrap();
        assert!(v.get("mediation").is_none());
        assert_eq!(v.pointer("/publicKey/allowCredentials").unwrap(), &serde_json::json!([]), "the same options for everybody");
        assert_eq!(v.pointer("/publicKey/extensions/prf/eval/first").unwrap(), &first);
    }

    #[test]
    fn prf_output_is_refused() {
        assert!(no_prf_output(r#"{"clientExtensionResults":{"prf":{"enabled":true}}}"#).is_ok());
        assert!(no_prf_output(r#"{"clientExtensionResults":{"prf":{"results":{"first":"AA"}}}}"#).is_err());
        assert!(no_prf_output("x").is_err());
    }
}
