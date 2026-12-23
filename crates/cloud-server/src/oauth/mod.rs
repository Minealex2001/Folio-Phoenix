//! «Sign in with Folio» for Folio's website (docs/FOLIO_CLOUD_WEB.md, 4 and 5): OpenID Connect, authorization
//! code with PKCE, for websites registered in the server's terminal (`folio-cloud admin web add`).
//!
//! 1. The website sends the browser to `GET /oauth/authorize`. A request that names no website of ours, or an
//!    address that is not its own, gets an error page: nobody is sent anywhere.
//! 2. The page signs the person in, with a code by mail or a passkey, never the password (it opens the notes).
//!    There is no session of the page itself: every sign-in is a new one. An address without an account gets
//!    one only when the person says so on the page.
//! 3. The browser goes back with a one-use code, kept hashed for a minute; `token.rs` has the rest.
//!
//! **What comes out reaches [`token::userinfo`] and [`token::account`] and nothing else**: no notebook, device
//! or key. It is not a session of `db.rs`, and a mail code asked here is of no use in the app.
//!
//! Flows and codes live in memory: a restart only makes people start again.

pub(crate) mod db;
pub(crate) mod token;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{ConnectInfo, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::crypto::{hex, random, unb64url};
use folio_cloud_proto::wire::Reject;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use webauthn_rs::prelude::Url;
use zeroize::Zeroizing;

use crate::App;
use crate::account::{code_hash, email_tag, may_send_code, new_code, normalize_email, under_limit};
use crate::db::{CodeCheck, now_ms};
use crate::desktop::{asset, same_origin};
use crate::http::{HttpErr, Res, plain};
use crate::mail::{Lang, Mail};
use crate::passkey::{Ceremony, enabled};

/// What a website may ask for. The ones for paying come with C9.
pub(crate) const SCOPES: [&str; 3] = ["openid", "email", "account:read"];
/// How long the website has to exchange the code.
const CODE_TTL: Duration = Duration::from_secs(60);
/// A code used stays known this long, to notice a second use.
const SPENT_TTL: Duration = Duration::from_secs(600);
/// Longer than a mail code: the person has to go and find it.
const FLOW_EXTRA: Duration = Duration::from_secs(300);
const MAX_FLOWS: usize = 20_000;
/// Passkey tries on one page.
const MAX_OPTIONS: u32 = 5;

struct Ask {
    client: String,
    redirect_uri: String,
    scope: String,
    state: Option<String>,
    nonce: Option<String>,
    challenge: [u8; 32],
    lang: Lang,
}

struct Flow {
    ask: Ask,
    until: Instant,
    /// Where the last code went.
    email: Option<String>,
    /// The address proved, without an account yet.
    proved: Option<String>,
    ceremony: Option<Ceremony>,
    options: u32,
}

/// What a code is good for.
pub(crate) struct Given {
    client: String,
    pub redirect_uri: String,
    pub scope: String,
    pub nonce: Option<String>,
    pub challenge: [u8; 32],
    pub account: Uuid,
    pub auth_time: i64,
    /// The session it opens.
    pub session: Uuid,
}

enum Code {
    Ready(Given),
    Spent { client: String, session: Uuid },
}

#[derive(Default)]
pub(crate) struct Web {
    flows: Mutex<HashMap<Uuid, Flow>>,
    codes: Mutex<HashMap<[u8; 32], (Code, Instant)>>,
}

impl Web {
    fn flow<R>(&self, id: Uuid, f: impl FnOnce(&mut Flow) -> Result<R, HttpErr>) -> Result<R, HttpErr> {
        let mut m = self.flows.lock().unwrap_or_else(|e| e.into_inner());
        match m.get_mut(&id) {
            Some(fl) if fl.until > Instant::now() => f(fl),
            _ => Err(gone()),
        }
    }

    pub(crate) fn forget_expired(&self) {
        let now = Instant::now();
        self.flows.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, f| f.until > now);
        self.codes.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, (_, u)| *u > now);
    }

    /// Take a code given to `client`. `Err(Some(session))`: it was used before, and opened that session.
    pub(crate) fn spend(&self, code: &str, client: &str) -> Result<Given, Option<Uuid>> {
        let now = Instant::now();
        let mut m = self.codes.lock().unwrap_or_else(|e| e.into_inner());
        let slot = m.get_mut(&hash(code)).filter(|(_, until)| *until > now).ok_or(None)?;
        let spent = match &slot.0 {
            Code::Ready(g) if g.client == client => Code::Spent { client: g.client.clone(), session: g.session },
            Code::Spent { client: c, session } if c == client => return Err(Some(*session)),
            _ => return Err(None),
        };
        match std::mem::replace(slot, (spent, now + SPENT_TTL)).0 {
            Code::Ready(g) => Ok(g),
            Code::Spent { .. } => Err(None),
        }
    }
}

fn hash(s: &str) -> [u8; 32] {
    Sha256::digest(s.as_bytes()).into()
}

fn gone() -> HttpErr {
    plain(StatusCode::GONE, "this page expired: start again from the website")
}

pub(crate) fn private(r: impl IntoResponse) -> Response {
    let mut r = r.into_response();
    r.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    r
}

/// The website's address with an answer in it. `iss` says who answers (RFC 9207).
fn back(redirect_uri: &str, issuer: &str, state: Option<&str>, answer: (&str, &str)) -> String {
    let Ok(mut u) = Url::parse(redirect_uri) else { return redirect_uri.into() }; // (checked when it was registered)
    {
        let mut q = u.query_pairs_mut();
        q.append_pair(answer.0, answer.1);
        if let Some(s) = state {
            q.append_pair("state", s);
        }
        q.append_pair("iss", issuer);
    }
    u.into()
}

// ------------------------------------------------------------------ the page

#[derive(Deserialize)]
pub struct Authorize {
    client_id: Option<String>,
    redirect_uri: Option<String>,
    response_type: Option<String>,
    response_mode: Option<String>,
    scope: Option<String>,
    state: Option<String>,
    nonce: Option<String>,
    code_challenge: Option<String>,
    code_challenge_method: Option<String>,
    prompt: Option<String>,
    ui_locales: Option<String>,
    request: Option<String>,
    request_uri: Option<String>,
}

/// What is wrong with a request whose website is known.
fn check(q: &Authorize) -> Result<(String, [u8; 32]), &'static str> {
    if q.request.is_some() {
        return Err("request_not_supported");
    }
    if q.request_uri.is_some() {
        return Err("request_uri_not_supported");
    }
    match q.response_type.as_deref() {
        Some("code") => {}
        Some(_) => return Err("unsupported_response_type"),
        None => return Err("invalid_request"),
    }
    let asked: Vec<&str> = q.scope.as_deref().unwrap_or_default().split_whitespace().collect();
    if !asked.contains(&"openid") {
        return Err("invalid_scope");
    }
    if [&q.state, &q.nonce].iter().any(|v| v.as_ref().is_some_and(|v| v.len() > 1024)) {
        return Err("invalid_request");
    }
    let prompt: Vec<&str> = q.prompt.as_deref().unwrap_or_default().split_whitespace().collect();
    if prompt.contains(&"none") {
        // Nobody is ever signed in to the page itself.
        return Err(if prompt.len() == 1 { "login_required" } else { "invalid_request" });
    }
    let challenge = q.code_challenge.as_deref().and_then(unb64url).and_then(|c| <[u8; 32]>::try_from(c).ok());
    let challenge = challenge.filter(|_| q.code_challenge_method.as_deref() == Some("S256")).ok_or("invalid_request")?;
    // Scopes nobody knows are left out; the answer says which it got.
    Ok((SCOPES.iter().filter(|s| asked.contains(s)).copied().collect::<Vec<_>>().join(" "), challenge))
}

pub async fn authorize(State(app): State<Arc<App>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, q: Result<Query<Authorize>, axum::extract::rejection::QueryRejection>) -> Response {
    let browser = Lang::of(&headers).unwrap_or(Lang::En);
    let refuse = |why: &'static str| {
        folio_log::warn("web: sign-in page refused", &[("reason", folio_log::text(why))]);
        let mut r = html(browser, "expired", None, None);
        *r.status_mut() = StatusCode::BAD_REQUEST;
        r
    };
    let Ok(issuer) = enabled(&app).map(|p| p.origin.clone()) else { return refuse("no public address") };
    let Ok(Query(q)) = q else { return refuse("a parameter twice") };
    let (Some(id), Some(uri)) = (q.client_id.clone(), q.redirect_uri.clone()) else { return refuse("no client or address") };
    let client = match app.db(move |db| db.web_client(&id)).await {
        Ok(Some(c)) => c,
        Ok(None) => return refuse("unknown client"),
        Err(e) => return HttpErr::from(e).into_response(),
    };
    if !client.redirects.contains(&uri) {
        return refuse("an address the client did not register");
    }
    if q.response_mode.as_deref().is_some_and(|m| m != "query") {
        return refuse("response mode");
    }
    let (scope, challenge) = match check(&q) {
        Ok(v) => v,
        Err(e) => {
            folio_log::warn("web: sign-in request refused", &[("error", folio_log::text(e))]);
            return private((StatusCode::SEE_OTHER, [(header::LOCATION, back(&uri, &issuer, q.state.as_deref(), ("error", e)))]));
        }
    };
    if !under_limit(&app, format!("web:{}", crate::proxy::limit_key(peer.ip())), app.cfg.passkeys_per_ip_hour) {
        return HttpErr::from(Reject::RateLimited { retry_after_ms: 3_600_000 }).into_response();
    }
    // Whom the page says it goes back to.
    let site = Url::parse(&uri).map(|u| u.host_str().unwrap_or_default().to_string() + &u.port().map(|p| format!(":{p}")).unwrap_or_default()).unwrap_or_default();
    // The first of the languages it asks for that there is.
    let lang = q.ui_locales.as_deref().and_then(|l| l.split_whitespace().find_map(Lang::parse)).unwrap_or(browser);
    let flow = Uuid::new_v4();
    let f = Flow {
        ask: Ask { client: client.id, redirect_uri: uri, scope, state: q.state, nonce: q.nonce, challenge, lang },
        until: Instant::now() + app.cfg.code_ttl + FLOW_EXTRA,
        email: None,
        proved: None,
        ceremony: None,
        options: 0,
    };
    {
        let mut m = app.web.flows.lock().unwrap_or_else(|e| e.into_inner());
        if m.len() >= MAX_FLOWS {
            m.retain(|_, f| f.until > Instant::now());
        }
        if m.len() >= MAX_FLOWS {
            return HttpErr::from(Reject::RateLimited { retry_after_ms: 1000 }).into_response();
        }
        m.insert(flow, f);
    }
    html(lang, "start", Some(flow), Some(&site))
}

// ------------------------------------------------------------------ the page's calls

#[derive(Deserialize)]
pub struct PageFlow {
    flow: Uuid,
}

#[derive(Deserialize)]
pub struct PageEmail {
    flow: Uuid,
    email: String,
}

#[derive(Deserialize)]
pub struct PageCode {
    flow: Uuid,
    code: String,
}

#[derive(Deserialize)]
pub struct PageCredential {
    flow: Uuid,
    /// The credential as JSON text, without extension results.
    credential: String,
}

fn next(view: &str) -> Response {
    private(Json(json!({ "view": view })))
}

/// The key of a flow's mail code: another page's, or the app's, is another.
fn code_row(flow: Uuid) -> String {
    format!("web:{flow}")
}

pub async fn email(State(app): State<Arc<App>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, Json(req): Json<PageEmail>) -> Res {
    same_origin(&app, &headers)?;
    let email = normalize_email(&req.email).ok_or_else(|| plain(StatusCode::BAD_REQUEST, "invalid email"))?;
    let lang = app.web.flow(req.flow, |f| Ok(f.ask.lang))?;
    may_send_code(&app, peer, &email)?;
    let row = code_row(req.flow);
    let (e2, open) = (email.clone(), app.cfg.dev);
    // As in the app: the answer is the same for everybody.
    let mail = if app.db(move |db| db.may_register(&e2, open)).await? {
        let code = Zeroizing::new(new_code());
        let (h, ttl) = (code_hash(&app, &format!("{row}:{email}"), &code), app.cfg.code_ttl.as_millis() as i64);
        app.db(move |db| db.put_code(&row, &h, ttl)).await?;
        Mail::Code { code }
    } else {
        Mail::NotInvited
    };
    app.web.flow(req.flow, |f| {
        f.email = Some(email.clone());
        f.proved = None;
        f.until = Instant::now() + app.cfg.code_ttl + FLOW_EXTRA;
        Ok(())
    })?;
    let invited = matches!(mail, Mail::Code { .. });
    if app.mail(&email, mail, Some(lang)).await.is_err() {
        return Err(plain(StatusCode::BAD_GATEWAY, "the code could not be sent"));
    }
    folio_log::info("web: code asked", &[("email", folio_log::text(email_tag(&email))), ("invited", invited.into())]);
    Ok(next("code"))
}

pub async fn code(State(app): State<Arc<App>>, headers: HeaderMap, Json(req): Json<PageCode>) -> Res {
    same_origin(&app, &headers)?;
    let email = app.web.flow(req.flow, |f| f.email.clone().ok_or_else(gone))?;
    let digits: String = req.code.chars().filter(char::is_ascii_digit).collect();
    let row = code_row(req.flow);
    let h = code_hash(&app, &format!("{row}:{email}"), &digits);
    let (tries, e2) = (app.cfg.code_tries, email.clone());
    let account = app
        .db(move |db| {
            Ok(match db.check_code(&row, &h, tries)? {
                CodeCheck::Ok => Ok(db.account_by_email(&e2)?),
                CodeCheck::Wrong => Err(plain(StatusCode::UNAUTHORIZED, "wrong code")),
                CodeCheck::Gone => Err(plain(StatusCode::NOT_FOUND, "no valid code: ask for a new one")),
            })
        })
        .await??;
    match account {
        Some(a) => finish(&app, req.flow, a).await,
        None => {
            app.web.flow(req.flow, |f| {
                f.proved = Some(email);
                Ok(())
            })?;
            Ok(next("new"))
        }
    }
}

/// The person wants an account with the address they proved. Its keys are made in the app.
pub async fn create(State(app): State<Arc<App>>, headers: HeaderMap, Json(req): Json<PageFlow>) -> Res {
    same_origin(&app, &headers)?;
    let (email, lang) = app.web.flow(req.flow, |f| Ok((f.proved.take().ok_or_else(gone)?, f.ask.lang)))?;
    let open = app.cfg.dev;
    let account = app
        .db(move |db| {
            if !db.may_register(&email, open)? {
                return Ok(None);
            }
            let (account, created) = db.account_for_email(&email)?;
            if created {
                db.accept_invite(&email)?;
                db.set_lang(account, lang)?;
            }
            Ok(Some(account))
        })
        .await?
        .ok_or_else(gone)?;
    folio_log::info("web: account created", &[("account", folio_log::text(account.to_string()))]);
    finish(&app, req.flow, account).await
}

pub async fn passkey_options(State(app): State<Arc<App>>, headers: HeaderMap, Json(req): Json<PageFlow>) -> Res {
    same_origin(&app, &headers)?;
    let (mut options, ceremony) = enabled(&app)?.login_options()?;
    // The page has no use for what opens the notes: it is not even asked for.
    if let Some(e) = options.pointer_mut("/publicKey/extensions").and_then(Value::as_object_mut) {
        e.remove("prf");
    }
    app.web.flow(req.flow, |f| {
        f.options += 1;
        if f.options > MAX_OPTIONS {
            return Err(gone());
        }
        f.ceremony = Some(ceremony);
        Ok(())
    })?;
    Ok(private(Json(options)))
}

pub async fn passkey_finish(State(app): State<Arc<App>>, headers: HeaderMap, Json(req): Json<PageCredential>) -> Res {
    same_origin(&app, &headers)?;
    let ceremony = app.web.flow(req.flow, |f| f.ceremony.take().ok_or_else(gone))?;
    let (account, _) = enabled(&app)?.check_login(&app, ceremony, &req.credential).await?;
    finish(&app, req.flow, account).await
}

/// `account` signed in: where the browser goes now. The flow ends.
async fn finish(app: &Arc<App>, flow: Uuid, account: Uuid) -> Res {
    if app.db(move |db| db.is_suspended(account)).await? {
        return Ok(next("suspended"));
    }
    let ask = {
        let mut m = app.web.flows.lock().unwrap_or_else(|e| e.into_inner());
        m.remove(&flow).filter(|f| f.until > Instant::now()).ok_or_else(gone)?.ask
    };
    let code = hex(&random::<32>()[..]);
    let to = back(&ask.redirect_uri, &enabled(app)?.origin, ask.state.as_deref(), ("code", &code));
    let given =
        Given { client: ask.client, redirect_uri: ask.redirect_uri, scope: ask.scope, nonce: ask.nonce, challenge: ask.challenge, account, auth_time: now_ms() / 1000, session: Uuid::new_v4() };
    app.web.codes.lock().unwrap_or_else(|e| e.into_inner()).insert(hash(&code), (Code::Ready(given), Instant::now() + CODE_TTL));
    Ok(private(Json(json!({ "redirect": to }))))
}

/// Back to the website without signing in.
pub async fn cancel(State(app): State<Arc<App>>, headers: HeaderMap, Json(req): Json<PageFlow>) -> Res {
    same_origin(&app, &headers)?;
    let f = app.web.flows.lock().unwrap_or_else(|e| e.into_inner()).remove(&req.flow).ok_or_else(gone)?;
    let to = back(&f.ask.redirect_uri, &enabled(&app)?.origin, f.ask.state.as_deref(), ("error", "access_denied"));
    Ok(private(Json(json!({ "redirect": to }))))
}

// ------------------------------------------------------------------ its texts

/// The same keys in both languages (a test checks it). `{site}`: the website it goes back to.
const ES: &[(&str, &str)] = &[
    ("start_title", "Entrar en Folio"),
    ("email", "Correo"),
    ("continue", "Continuar"),
    ("or", "o"),
    ("passkey", "Usar passkey"),
    ("code_title", "Revisa tu correo"),
    ("code_text", "Hemos enviado un código a"),
    ("code", "Código"),
    ("change", "Cambiar correo"),
    ("resend", "Enviar otro código"),
    ("sent", "Código enviado."),
    ("new_title", "Crear tu cuenta"),
    ("new_text", "no tiene cuenta de Folio."),
    ("new_do", "Crear cuenta"),
    ("expired_title", "Esta página ha caducado"),
    ("expired_text", "Vuelve a {site} para probar de nuevo."),
    ("expired_text_any", "Vuelve a la web para probar de nuevo."),
    ("suspended_title", "Cuenta suspendida"),
    ("suspended_text", "Escribe a quien te invitó o al administrador del servidor."),
    ("back", "Volver"),
    ("to", "Para seguir en"),
    ("bad_email", "Ese correo no es válido."),
    ("wrong_code", "Código incorrecto."),
    ("old_code", "Ese código ya no vale. Pide otro."),
    ("not_sent", "No se ha podido enviar el código."),
    ("too_many", "Demasiados intentos. Prueba más tarde."),
    ("no_passkey", "No se ha usado ninguna passkey."),
    ("unsupported", "Este navegador no admite passkeys."),
    ("refused", "No se ha aceptado la passkey."),
    ("failed", "No se ha podido completar."),
    ("offline", "No hay conexión con el servidor."),
];

const EN: &[(&str, &str)] = &[
    ("start_title", "Sign in to Folio"),
    ("email", "Email"),
    ("continue", "Continue"),
    ("or", "or"),
    ("passkey", "Use passkey"),
    ("code_title", "Check your email"),
    ("code_text", "We sent a code to"),
    ("code", "Code"),
    ("change", "Change email"),
    ("resend", "Send another code"),
    ("sent", "Code sent."),
    ("new_title", "Create your account"),
    ("new_text", "has no Folio account."),
    ("new_do", "Create account"),
    ("expired_title", "This page has expired"),
    ("expired_text", "Go back to {site} to try again."),
    ("expired_text_any", "Go back to the website to try again."),
    ("suspended_title", "Account suspended"),
    ("suspended_text", "Contact whoever invited you or the server’s administrator."),
    ("back", "Go back"),
    ("to", "To continue to"),
    ("bad_email", "That email is not valid."),
    ("wrong_code", "Wrong code."),
    ("old_code", "That code is no longer valid. Ask for another."),
    ("not_sent", "The code could not be sent."),
    ("too_many", "Too many tries. Try again later."),
    ("no_passkey", "No passkey was used."),
    ("unsupported", "This browser does not support passkeys."),
    ("refused", "The passkey was not accepted."),
    ("failed", "It could not be completed."),
    ("offline", "Cannot reach the server."),
];

const HTML: &str = include_str!("../web/oauth.html");
const JS: &str = include_str!("../web/oauth.js");
const CSS: &str = include_str!("../web/oauth.css");

fn fill(lang: Lang, view: &str, flow: Option<Uuid>, site: Option<&str>) -> String {
    let texts = match lang {
        Lang::Es => ES,
        Lang::En => EN,
    };
    let text = |k: &str| texts.iter().find(|(x, _)| *x == k).map_or("", |(_, v)| v);
    let expired = site.map_or_else(|| text("expired_text_any").to_string(), |s| text("expired_text").replace("{site}", s));
    let mut t = HTML.replace("{{expired_text}}", &expired);
    for (k, v) in texts {
        t = t.replace(&format!("{{{{{k}}}}}"), v);
    }
    // The site is the host of a registered address: letters, digits, dots, hyphens and a port.
    for (k, v) in [("lang", lang.code()), ("view", view), ("site", site.unwrap_or_default()), ("flow", &flow.map(|f| f.to_string()).unwrap_or_default())] {
        t = t.replace(&format!("{{{{{k}}}}}"), v);
    }
    t
}

fn html(lang: Lang, view: &str, flow: Option<Uuid>, site: Option<&str>) -> Response {
    asset("text/html; charset=utf-8", fill(lang, view, flow, site))
}

pub async fn script() -> Response {
    asset("text/javascript; charset=utf-8", JS.to_string())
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
            assert!(HTML.contains(&format!("{{{{{k}}}}}")) || k == "expired_text_any", "{k} is not on the page");
        }
        for (_, v) in ES.iter().chain(EN) {
            assert!(!v.contains(['<', '&', '"']), "{v} would need escaping");
        }
        for lang in [Lang::Es, Lang::En] {
            for t in [fill(lang, "start", Some(Uuid::nil()), Some("example.org")), fill(lang, "expired", None, None)] {
                assert!(!t.contains("{{") && !t.contains("{site}"), "a text is missing");
            }
        }
    }

    #[test]
    fn nothing_from_elsewhere_and_nothing_inline() {
        for t in [HTML, JS, CSS] {
            assert!(!t.contains("https://") && !t.contains("//cdn") && !t.contains("@import") && !t.contains("innerHTML"));
        }
        assert!(!HTML.contains("style=") && !HTML.contains("onclick") && !HTML.contains("<style"));
    }

    #[test]
    fn the_answer_goes_in_the_address_escaped() {
        assert_eq!(back("https://example.org/cb?a=1", "https://api.example.org", Some("x y&z"), ("code", "c")), "https://example.org/cb?a=1&code=c&state=x+y%26z&iss=https%3A%2F%2Fapi.example.org");
        assert_eq!(back("https://example.org/cb", "i", None, ("error", "access_denied")), "https://example.org/cb?error=access_denied&iss=i");
    }
}
