//! `/auth/desktop`: the page Folio opens in the browser to use a passkey where the system gives the app no
//! way of its own (docs/FOLIO_CLOUD_CRIPTO.md, «La página»). A sign-in for native apps as RFC 8252
//! wants it: the system browser, a loopback redirect and PKCE.
//!
//! 1. `POST /start` (the app): what it wants, its PKCE challenge, `state`, loopback port and a one-use X25519
//!    key. It gets the address to open; nothing but the flow's id goes in it.
//! 2. The page asks for the WebAuthn options, uses the passkey, **seals the PRF output to the app's key** and
//!    sends the credential (without that output) and the sealed bytes: `options`, `finish`.
//! 3. The answer is `http://127.0.0.1:<port>/?code&state`: a one-use code, stored hashed.
//! 4. `POST /exchange` (the app): code and PKCE verifier; it gets the session (or, for a new passkey, its
//!    id) and the sealed PRF output. A wrong code or verifier ends the flow.
//!
//! Everything lives in memory. A new passkey is stored only at the exchange, by the session that started.
//! The page is the server's: like the web app, it is trusted with what the browser shows it.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Json;
use axum::body::Bytes;
use axum::extract::{ConnectInfo, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::account::CredId;
use folio_cloud_proto::api::{DesktopExchange, DesktopPurpose, DesktopResult, DesktopStart, DesktopStarted};
use folio_cloud_proto::crypto::{b64url, ct_eq, random, unb64url};
use folio_cloud_proto::prf::RELAY_LEN;
use folio_cloud_proto::wire::{self, Reject};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::App;
use crate::account::body;
use crate::http::{HttpErr, Res, auth, cbor, plain};
use crate::passkey::{self, Ceremony, enabled, limit, proven};

/// How long the app has to exchange the code.
const CODE_TTL: Duration = Duration::from_secs(120);
/// Tries at the passkey on one page.
const MAX_OPTIONS: u32 = 5;
const MAX_FLOWS: usize = 20_000;

/// What the page proved.
enum Outcome {
    Login { account: Uuid },
    Register { passkey: String },
}

struct Done {
    code_hash: [u8; 32],
    until: Instant,
    credential: CredId,
    sealed_prf: Option<Vec<u8>>,
    outcome: Outcome,
}

struct Flow {
    /// For a new passkey: the account, the session that asked and the passkey's name.
    register: Option<(Uuid, Vec<u8>, String)>,
    code_challenge: [u8; 32],
    state: String,
    port: u16,
    recipient: [u8; 32],
    lang: Lang,
    until: Instant,
    options: u32,
    ceremony: Option<Ceremony>,
    done: Option<Done>,
}

impl Flow {
    fn back(&self, query: &str) -> String {
        // A literal address, not `localhost` (RFC 8252, 8.3).
        format!("http://127.0.0.1:{}/?{query}&state={}", self.port, self.state)
    }
}

#[derive(Default)]
pub(crate) struct Flows(Mutex<HashMap<Uuid, Flow>>);

impl Flows {
    fn with<R>(&self, f: impl FnOnce(&mut HashMap<Uuid, Flow>) -> R) -> R {
        f(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub(crate) fn forget_expired(&self) {
        self.with(|m| m.retain(|_, f| f.until > Instant::now()));
    }

    /// Run `f` on a flow the page may still work on.
    fn open<R>(&self, id: Uuid, f: impl FnOnce(&mut Flow) -> Result<R, HttpErr>) -> Result<R, HttpErr> {
        self.with(|m| match m.get_mut(&id) {
            Some(fl) if fl.until > Instant::now() && fl.done.is_none() => f(fl),
            _ => Err(gone()),
        })
    }
}

fn gone() -> HttpErr {
    plain(StatusCode::GONE, "this page expired: start again from Folio")
}

// ------------------------------------------------------------------ the app's calls (CBOR)

pub async fn start(State(app): State<Arc<App>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, b: Bytes) -> Res {
    let pk = enabled(&app)?;
    let req: DesktopStart = body(&b)?;
    let state_ok = (16..=128).contains(&req.state.len()) && req.state.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_');
    if !state_ok || req.port < 1024 {
        return Err(plain(StatusCode::BAD_REQUEST, "bad state or port"));
    }
    let register = match req.purpose {
        DesktopPurpose::Login => None,
        DesktopPurpose::Register { label } => {
            let who = proven(&app, &headers).await?;
            Some((who.account, who.token_hash, passkey::label(&label)))
        }
    };
    limit(&app, peer)?;
    let flow = Uuid::new_v4();
    let f = Flow {
        register,
        code_challenge: req.code_challenge,
        state: req.state,
        port: req.port,
        recipient: req.recipient,
        lang: Lang::of(&req.lang),
        until: Instant::now() + app.cfg.passkey_ttl,
        options: 0,
        ceremony: None,
        done: None,
    };
    let kept = app.flows.with(|m| {
        if m.len() >= MAX_FLOWS {
            m.retain(|_, f| f.until > Instant::now());
        }
        m.len() < MAX_FLOWS && m.insert(flow, f).is_none()
    });
    if !kept {
        return Err(HttpErr::from(Reject::RateLimited { retry_after_ms: 1000 }));
    }
    folio_log::info("auth: browser page started", &[("flow", folio_log::text(flow.to_string()))]);
    Ok(cbor(wire::encode(&DesktopStarted { flow, url: format!("{}/auth/desktop?flow={flow}", pk.origin) })))
}

pub async fn exchange(State(app): State<Arc<App>>, headers: HeaderMap, b: Bytes) -> Res {
    enabled(&app)?;
    let req: DesktopExchange = body(&b)?;
    // Before the flow is spent: see [`crate::account::device_taken`].
    let who = app.flows.with(|m| match m.get(&req.flow)?.done.as_ref()?.outcome {
        Outcome::Login { account } => Some(account),
        _ => None,
    });
    if let Some(a) = who {
        let (device, key) = (req.device, req.device_key);
        if app.db(move |db| db.device_taken(Some(a), device, &key)).await? {
            return Err(crate::account::device_taken());
        }
    }
    // Taken out whatever happens: one try.
    let flow = app.flows.with(|m| m.remove(&req.flow)).filter(|f| f.until > Instant::now()).ok_or_else(gone)?;
    let done = flow.done.filter(|d| d.until > Instant::now()).ok_or_else(gone)?;
    let code: [u8; 32] = Sha256::digest(req.code.as_bytes()).into();
    let challenge: [u8; 32] = Sha256::digest(req.verifier.as_bytes()).into();
    if !ct_eq(&code, &done.code_hash) || !ct_eq(&challenge, &flow.code_challenge) {
        folio_log::warn("auth: browser code or PKCE verifier refused", &[("flow", folio_log::text(req.flow.to_string()))]);
        return Err(plain(StatusCode::UNAUTHORIZED, "wrong code"));
    }
    let session = match (done.outcome, flow.register) {
        (Outcome::Login { account }, None) => Some(passkey::open_session(&app, account, done.credential.clone(), req.device, req.device_key, &req.label).await?),
        (Outcome::Register { passkey }, Some((account, token_hash, label))) => {
            if auth(&app, &headers).await?.token_hash != token_hash {
                return Err(plain(StatusCode::FORBIDDEN, "another session started this"));
            }
            passkey::store_new(&app, account, &done.credential, passkey, label).await?;
            None
        }
        _ => return Err(gone()),
    };
    Ok(cbor(wire::encode(&DesktopResult { session, credential: done.credential, sealed_prf: done.sealed_prf })))
}

// ------------------------------------------------------------------ the page's calls (JSON)

#[derive(Deserialize)]
pub struct PageFlow {
    flow: Uuid,
}

#[derive(Deserialize)]
pub struct PageFinish {
    flow: Uuid,
    /// The credential as JSON text, without the PRF output.
    credential: String,
    sealed_prf: Option<String>,
}

#[derive(Serialize)]
struct Redirect {
    redirect: String,
}

/// Only our own page calls these: browsers put `Origin` on every POST, and the JSON body keeps other
/// sites from sending one without a preflight nobody answers.
pub(crate) fn same_origin(app: &App, headers: &HeaderMap) -> Result<(), HttpErr> {
    let ok = headers.get(header::ORIGIN).and_then(|o| o.to_str().ok()) == Some(enabled(app)?.origin.as_str());
    if ok { Ok(()) } else { Err(plain(StatusCode::FORBIDDEN, "not from this page")) }
}

fn private(r: impl IntoResponse) -> Response {
    let mut r = r.into_response();
    r.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    r
}

pub async fn options(State(app): State<Arc<App>>, headers: HeaderMap, Json(req): Json<PageFlow>) -> Res {
    same_origin(&app, &headers)?;
    let pk = enabled(&app)?;
    let (account, recipient) = app.flows.open(req.flow, |f| {
        f.options += 1;
        if f.options > MAX_OPTIONS {
            return Err(plain(StatusCode::TOO_MANY_REQUESTS, "too many tries"));
        }
        Ok((f.register.as_ref().map(|r| r.0), f.recipient))
    })?;
    let (options, ceremony) = match account {
        None => pk.login_options()?,
        Some(acc) => passkey::register_ceremony(&app, pk, acc).await?,
    };
    app.flows.open(req.flow, |f| {
        f.ceremony = Some(ceremony);
        Ok(())
    })?;
    Ok(private(Json(serde_json::json!({ "options": options, "recipient": b64url(&recipient) }))))
}

pub async fn finish(State(app): State<Arc<App>>, headers: HeaderMap, Json(req): Json<PageFinish>) -> Res {
    same_origin(&app, &headers)?;
    let pk = enabled(&app)?;
    let sealed_prf = match req.sealed_prf {
        None => None,
        Some(s) => Some(unb64url(&s).filter(|b| b.len() == RELAY_LEN).ok_or_else(|| plain(StatusCode::BAD_REQUEST, "bad sealed bytes"))?),
    };
    let (ceremony, registers) = app.flows.open(req.flow, |f| Ok((f.ceremony.take().ok_or_else(gone)?, f.register.is_some())))?;
    let (credential, outcome) = if registers {
        let (cred, passkey) = pk.check_new(ceremony, &req.credential)?;
        (cred, Outcome::Register { passkey })
    } else {
        let (account, cred) = pk.check_login(&app, ceremony, &req.credential).await?;
        (cred, Outcome::Login { account })
    };
    let code = b64url(&random::<32>()[..]);
    let redirect = app.flows.open(req.flow, |f| {
        let until = Instant::now() + CODE_TTL;
        f.until = f.until.max(until);
        f.done = Some(Done { code_hash: Sha256::digest(code.as_bytes()).into(), until, credential, sealed_prf, outcome });
        Ok(f.back(&format!("code={code}")))
    })?;
    Ok(private(Json(Redirect { redirect })))
}

pub async fn cancel(State(app): State<Arc<App>>, headers: HeaderMap, Json(req): Json<PageFlow>) -> Res {
    same_origin(&app, &headers)?;
    let redirect = app.flows.open(req.flow, |f| Ok(f.back("error=access_denied")))?;
    app.flows.with(|m| m.remove(&req.flow));
    Ok(private(Json(Redirect { redirect })))
}

// ------------------------------------------------------------------ the page

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Lang {
    Es,
    En,
}

impl Lang {
    fn of(s: &str) -> Lang {
        // (who reads Folio in Catalan, Basque or Galician reads Spanish)
        if ["es", "ca", "eu", "gl"].iter().any(|l| s.to_ascii_lowercase().starts_with(l)) { Lang::Es } else { Lang::En }
    }

    pub(crate) fn code(self) -> &'static str {
        match self {
            Lang::Es => "es",
            Lang::En => "en",
        }
    }

    fn texts(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Lang::Es => ES,
            Lang::En => EN,
        }
    }
}

/// Texts of the page. The same keys in both languages (a test checks it).
const ES: &[(&str, &str)] = &[
    ("login_title", "Entrar en Folio"),
    ("login_do", "Usar passkey"),
    ("register_title", "Crear una passkey"),
    ("register_do", "Crear passkey"),
    ("only_if", "Sigue solo si has abierto esta página desde Folio."),
    ("again_title", "Un paso más"),
    ("again_text", "Usa la passkey otra vez para que también abra tus libretas."),
    ("again_do", "Continuar"),
    ("skip", "Ahora no"),
    ("cancel", "Cancelar"),
    ("done_title", "Listo"),
    ("done_text", "Ya puedes volver a Folio."),
    ("stopped_title", "Cancelado"),
    ("stopped_text", "Vuelve a Folio para probar de nuevo."),
    ("expired_title", "Esta página ha caducado"),
    ("no_passkey", "No se ha usado ninguna passkey."),
    ("already", "Este dispositivo ya tiene una passkey de tu cuenta."),
    ("unsupported", "Este navegador no admite passkeys."),
    ("refused", "No se ha aceptado la passkey."),
    ("offline", "No hay conexión con el servidor."),
];

const EN: &[(&str, &str)] = &[
    ("login_title", "Sign in to Folio"),
    ("login_do", "Use passkey"),
    ("register_title", "Create a passkey"),
    ("register_do", "Create passkey"),
    ("only_if", "Continue only if you opened this page from Folio."),
    ("again_title", "One more step"),
    ("again_text", "Use the passkey once more so it can also open your notebooks."),
    ("again_do", "Continue"),
    ("skip", "Not now"),
    ("cancel", "Cancel"),
    ("done_title", "Done"),
    ("done_text", "You can go back to Folio."),
    ("stopped_title", "Cancelled"),
    ("stopped_text", "Go back to Folio to try again."),
    ("expired_title", "This page has expired"),
    ("no_passkey", "No passkey was used."),
    ("already", "This device already has a passkey for your account."),
    ("unsupported", "This browser does not support passkeys."),
    ("refused", "The passkey was not accepted."),
    ("offline", "Cannot reach the server."),
];

const HTML: &str = include_str!("web/desktop.html");
const JS: &str = include_str!("web/desktop.js");
const CSS: &str = include_str!("web/desktop.css");
/// Shared with the website's sign-in page (`oauth/`).
const PASSKEY_JS: &str = include_str!("web/passkey.js");

const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

pub(crate) fn asset(kind: &'static str, text: String) -> Response {
    (
        [
            (header::CONTENT_TYPE, kind),
            (header::CONTENT_SECURITY_POLICY, CSP),
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::X_FRAME_OPTIONS, "DENY"),
            (header::HeaderName::from_static("cross-origin-opener-policy"), "same-origin"),
            (header::HeaderName::from_static("cross-origin-resource-policy"), "same-origin"),
            (header::HeaderName::from_static("permissions-policy"), "publickey-credentials-get=(self), publickey-credentials-create=(self), camera=(), microphone=(), geolocation=()"),
        ],
        text,
    )
        .into_response()
}

/// The page showing `view`, one of its sections, for `mode` (`login` or `register`).
fn html(lang: Lang, mode: &str, view: &str) -> Response {
    let mut t = HTML.replace("{{lang}}", lang.code()).replace("{{mode}}", mode).replace("{{view}}", view);
    for (k, v) in lang.texts() {
        t = t.replace(&format!("{{{{{k}}}}}"), v);
    }
    let m = if mode == "register" { "register" } else { "login" };
    for k in ["title", "do"] {
        let v = lang.texts().iter().find(|(x, _)| *x == format!("{m}_{k}")).map_or("", |(_, v)| v);
        t = t.replace(&format!("{{{{{k}}}}}"), v);
    }
    asset("text/html; charset=utf-8", t)
}

#[derive(Deserialize)]
pub struct PageQuery {
    flow: Option<Uuid>,
}

/// The browser's language, for a page whose flow is gone.
pub(crate) fn accept_lang(headers: &HeaderMap) -> Lang {
    Lang::of(headers.get(header::ACCEPT_LANGUAGE).and_then(|v| v.to_str().ok()).unwrap_or_default())
}

pub async fn page(State(app): State<Arc<App>>, headers: HeaderMap, Query(q): Query<PageQuery>) -> Response {
    let f = q.flow.and_then(|id| app.flows.open(id, |f| Ok((f.lang, f.register.is_some()))).ok());
    match f {
        Some((lang, registers)) => html(lang, if registers { "register" } else { "login" }, "start"),
        None => html(accept_lang(&headers), "none", "expired"),
    }
}

#[derive(Deserialize)]
pub struct DoneQuery {
    lang: Option<String>,
    #[serde(default)]
    stopped: bool,
}

/// Where the app's loopback listener sends the browser at the end.
pub async fn done_page(headers: HeaderMap, Query(q): Query<DoneQuery>) -> Response {
    let lang = q.lang.as_deref().map_or_else(|| accept_lang(&headers), Lang::of);
    html(lang, "none", if q.stopped { "stopped" } else { "done" })
}

pub async fn script() -> Response {
    asset("text/javascript; charset=utf-8", JS.to_string())
}

pub async fn passkey_script() -> Response {
    asset("text/javascript; charset=utf-8", PASSKEY_JS.to_string())
}

pub async fn style() -> Response {
    asset("text/css; charset=utf-8", CSS.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_have_the_same_texts_and_the_page_uses_them() {
        let keys = |t: &[(&'static str, &str)]| t.iter().map(|(k, _)| *k).collect::<Vec<_>>();
        assert_eq!(keys(ES), keys(EN));
        for k in keys(ES) {
            assert!(HTML.contains(&format!("{{{{{k}}}}}")) || k.starts_with("login_") || k.starts_with("register_"), "{k} is not on the page");
        }
        for lang in [Lang::Es, Lang::En] {
            let mut t = HTML.to_string();
            for (k, v) in lang.texts() {
                assert!(!v.contains(['<', '&', '"', '{']), "{k} would need escaping");
                t = t.replace(&format!("{{{{{k}}}}}"), v);
            }
            for k in ["lang", "mode", "view", "title", "do"] {
                t = t.replace(&format!("{{{{{k}}}}}"), "");
            }
            assert!(!t.contains("{{"), "a text is missing");
        }
    }

    #[test]
    fn nothing_from_elsewhere_and_nothing_inline() {
        for t in [HTML, JS, CSS, PASSKEY_JS] {
            assert!(!t.contains("https://") && !t.contains("//cdn") && !t.contains("@import"));
        }
        assert!(!HTML.contains("style=") && !HTML.contains("onclick") && !HTML.contains("<style"));
        // The page seals with the same context the app opens with.
        assert!(JS.contains(std::str::from_utf8(folio_cloud_proto::prf::RELAY_INFO).unwrap()));
    }
}
