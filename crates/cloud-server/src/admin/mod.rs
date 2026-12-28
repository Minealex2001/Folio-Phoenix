//! The administration panel (docs/FOLIO_CLOUD_PANEL.md): its own address and port, its own passkeys and
//! sessions, and a page that talks JSON to the routes of [`ROUTES`]. Nobody reaches it through the public
//! server, and an account's session is worth nothing here.
//!
//! [`guard`] checks before any handler: that the request names this host (a page elsewhere that resolves to
//! this machine does not), that a change comes from this page, and what [`ROUTES`] asks for the route. One that
//! is not in the table is refused.

pub(crate) mod auth;
pub mod backup;
pub mod cli;
pub(crate) mod db;
pub(crate) mod disk;
pub(crate) mod health;
pub(crate) mod pages;
pub(crate) mod people;
mod plans;

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Context, Result};
use axum::extract::rejection::JsonRejection;
use axum::extract::{ConnectInfo, DefaultBodyLimit, FromRequest, MatchedPath, Path, Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde_json::json;
use webauthn_rs::prelude::Url;

use crate::App;
use crate::billing::panel as billing;
use crate::home::{cloudflare, routes as own};
use crate::ink::panel as ink;
use crate::license;
use crate::passkey::Passkeys;
use db::AdminWho;

pub(crate) struct Admin {
    pub(crate) app: Arc<App>,
    pub(crate) pk: Passkeys,
    /// The `Host` of the panel's address.
    host: String,
    secure: bool,
}

impl Admin {
    /// `url`: the address the panel is opened at.
    pub(crate) fn new(app: Arc<App>, url: &str) -> Result<Admin> {
        let pk = Passkeys::new(url, None, &[]).context("--admin-url")?;
        let u = Url::parse(&pk.origin)?;
        let host = match (u.host_str(), u.port()) {
            (Some(h), Some(p)) => format!("{h}:{p}"),
            (h, _) => h.unwrap_or_default().to_string(),
        };
        *app.admin_url.lock().unwrap_or_else(|e| e.into_inner()) = Some(pk.origin.clone());
        Ok(Admin { app, secure: u.scheme() == "https", host, pk })
    }

    /// `__Host-`: the browser takes it only from this very host, over https.
    fn cookie_name(&self) -> &'static str {
        if self.secure { "__Host-folio_admin" } else { "folio_admin" }
    }

    fn cookie(&self, token: Option<&str>) -> String {
        let secure = if self.secure { "; Secure" } else { "" };
        let end = if token.is_none() { "; Max-Age=0" } else { "" };
        format!("{}={}; Path=/; HttpOnly; SameSite=Strict{secure}{end}", self.cookie_name(), token.unwrap_or_default())
    }

    fn token(&self, headers: &HeaderMap) -> Option<String> {
        headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|c| c.trim().strip_prefix(self.cookie_name())?.strip_prefix('=').map(str::to_string))
    }
}

// ------------------------------------------------------------------ errors and bodies

/// An error the page understands: it shows its own words for `code`.
#[derive(Debug)]
pub struct AdminErr(StatusCode, &'static str, String);

impl AdminErr {
    pub(crate) fn new(status: StatusCode, code: &'static str, message: &str) -> AdminErr {
        AdminErr(status, code, message.into())
    }

    pub(crate) fn gone() -> AdminErr {
        AdminErr::new(StatusCode::NOT_FOUND, "gone", "it is not there any more")
    }

    pub(crate) fn conflict(message: &str) -> AdminErr {
        AdminErr::new(StatusCode::CONFLICT, "conflict", message)
    }

    pub(crate) fn bad(message: &str) -> AdminErr {
        AdminErr::new(StatusCode::BAD_REQUEST, "bad", message)
    }

    pub(crate) fn confirm() -> AdminErr {
        AdminErr::new(StatusCode::FORBIDDEN, "confirm", "use your passkey first")
    }
}

impl From<anyhow::Error> for AdminErr {
    fn from(e: anyhow::Error) -> AdminErr {
        folio_log::error("admin: request failed", &[("error", folio_log::err(&e))]);
        AdminErr::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", "server error")
    }
}

impl IntoResponse for AdminErr {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "code": self.1, "message": self.2 }))).into_response()
    }
}

pub(crate) type Res = Result<Response, AdminErr>;

pub(crate) fn done() -> Json<serde_json::Value> {
    Json(json!({}))
}

/// A JSON body whose errors are the panel's.
pub struct Body<T>(pub T);

impl<S: Send + Sync, T: serde::de::DeserializeOwned> FromRequest<S> for Body<T> {
    type Rejection = AdminErr;

    async fn from_request(req: Request, s: &S) -> Result<Self, AdminErr> {
        Json::<T>::from_request(req, s).await.map(|Json(v)| Body(v)).map_err(|e: JsonRejection| AdminErr::bad(&e.body_text()))
    }
}

// ------------------------------------------------------------------ routes

/// What a route asks of the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// No session: the page itself, and coming in.
    Open,
    SignedIn,
    /// A session that has just used its passkey (or, on a server of one's own, its password) again, for this one action.
    Confirmed,
}

pub const ROUTES: &[(&str, &str, Access)] = {
    use Access::*;
    &[
        ("GET", "/", Open),
        ("GET", "/{file}", Open),
        ("GET", "/fonts/{file}", Open),
        ("GET", "/api/state", Open),
        ("POST", "/api/first/code", Open),
        ("POST", "/api/first/ask", Open),
        ("POST", "/api/first/finish", Open),
        ("POST", "/api/login/start", Open),
        ("POST", "/api/login/finish", Open),
        ("POST", "/api/logout", SignedIn),
        ("POST", "/api/confirm/start", SignedIn),
        ("POST", "/api/confirm/finish", SignedIn),
        ("GET", "/api/passkeys", SignedIn),
        ("POST", "/api/passkeys/start", Confirmed),
        ("POST", "/api/passkeys/finish", SignedIn),
        ("DELETE", "/api/passkeys/{id}", Confirmed),
        ("GET", "/api/overview", SignedIn),
        ("GET", "/api/invites", SignedIn),
        ("POST", "/api/invites", SignedIn),
        ("POST", "/api/invites/{id}/resend", SignedIn),
        ("DELETE", "/api/invites/{id}", SignedIn),
        ("PUT", "/api/registration", SignedIn),
        ("GET", "/api/accounts", SignedIn),
        ("GET", "/api/plans", SignedIn),
        ("POST", "/api/plans", SignedIn),
        // Less history deletes versions, and less space stops people's notebooks.
        ("POST", "/api/plans/publish", Confirmed),
        ("DELETE", "/api/plans/{id}", Confirmed),
        ("PUT", "/api/plans/{id}/draft", SignedIn),
        ("DELETE", "/api/plans/{id}/draft", SignedIn),
        ("GET", "/api/billing", SignedIn),
        ("PUT", "/api/billing", Confirmed),
        ("GET", "/api/discounts", SignedIn),
        ("POST", "/api/discounts", Confirmed),
        ("PUT", "/api/discounts/{id}", Confirmed),
        ("POST", "/api/discounts/{id}/stop", SignedIn),
        ("DELETE", "/api/discounts/{id}", SignedIn),
        ("GET", "/api/subscriptions", SignedIn),
        ("GET", "/api/licenses", SignedIn),
        ("GET", "/api/ink", SignedIn),
        // Where people's questions go, and whose money pays for them.
        ("PUT", "/api/ink", Confirmed),
        ("POST", "/api/ink/providers", Confirmed),
        ("PUT", "/api/ink/providers/{id}", Confirmed),
        ("DELETE", "/api/ink/providers/{id}", Confirmed),
        ("GET", "/api/ink/providers/{id}/models", SignedIn),
        ("PUT", "/api/ink/models", Confirmed),
        ("PUT", "/api/ink/tools/{id}", Confirmed),
        ("GET", "/api/schools", SignedIn),
        ("PUT", "/api/schools", SignedIn),
        ("DELETE", "/api/schools/{domain}", SignedIn),
        ("PUT", "/api/accounts/{id}/plan", Confirmed),
        ("DELETE", "/api/accounts/{id}/plan", Confirmed),
        ("GET", "/api/accounts/{id}", SignedIn),
        ("PUT", "/api/accounts/{id}/limit", SignedIn),
        ("POST", "/api/accounts/{id}/suspend", SignedIn),
        ("POST", "/api/accounts/{id}/resume", SignedIn),
        ("DELETE", "/api/accounts/{id}", Confirmed),
        ("POST", "/api/accounts/{id}/undelete", SignedIn),
        ("DELETE", "/api/accounts/{id}/devices", SignedIn),
        ("DELETE", "/api/accounts/{id}/devices/{device}", SignedIn),
        ("GET", "/api/pages", SignedIn),
        ("POST", "/api/pages/{id}/withdraw", Confirmed),
        ("POST", "/api/pages/{id}/restore", SignedIn),
        ("DELETE", "/api/pages/{id}/reports", SignedIn),
        ("GET", "/api/server", SignedIn),
        ("POST", "/api/backups", SignedIn),
        ("POST", "/api/backups/{id}/check", SignedIn),
        // It asks for the passkey itself when copies would be deleted.
        ("PUT", "/api/backups/keep", SignedIn),
        ("POST", "/api/mail/test", SignedIn),
        ("POST", "/api/errors/{kind}/seen", SignedIn),
        ("GET", "/api/log", SignedIn),
        // A server of one's own (`home`). The first three, only while it has no password.
        ("POST", "/api/own/password", Open),
        ("GET", "/api/own/restorable", Open),
        ("POST", "/api/own/restore", Open),
        ("POST", "/api/own/login", Open),
        ("POST", "/api/own/forgot", Open),
        ("POST", "/api/own/forgot/finish", Open),
        ("POST", "/api/own/confirm", SignedIn),
        ("POST", "/api/own/change-password", SignedIn),
        ("DELETE", "/api/own/sessions", SignedIn),
        // The settings of Folio's own server. Changing them asks for the passkey itself when something would be
        // deleted, or when it is the mail, which carries the codes people sign in with.
        ("GET", "/api/settings", SignedIn),
        ("PUT", "/api/settings", SignedIn),
        ("POST", "/api/settings/mail-test", SignedIn),
        ("POST", "/api/settings/version", SignedIn),
        ("DELETE", "/api/settings/sessions", SignedIn),
        // It asks for the passkey itself.
        ("GET", "/api/settings/key", SignedIn),
        ("GET", "/api/settings/diagnostics", SignedIn),
        ("GET", "/api/own", SignedIn),
        // It asks for the password itself when something would be deleted.
        ("PUT", "/api/own", SignedIn),
        ("POST", "/api/own/finish", SignedIn),
        ("POST", "/api/own/check-address", SignedIn),
        // It asks for the password itself when it would change what somebody else made.
        ("POST", "/api/own/cloudflare", SignedIn),
        ("DELETE", "/api/own/cloudflare", SignedIn),
        ("POST", "/api/own/cloudflare/look", SignedIn),
        ("DELETE", "/api/own/cloudflare/left", SignedIn),
        ("POST", "/api/own/mail-test", SignedIn),
        ("POST", "/api/own/version", SignedIn),
        ("GET", "/api/own/license", SignedIn),
        ("POST", "/api/own/license/ask", SignedIn),
        ("DELETE", "/api/own/license/ask", SignedIn),
        ("POST", "/api/own/license/check", SignedIn),
        ("POST", "/api/own/license/release", Confirmed),
        ("POST", "/api/own/license/family", SignedIn),
        ("POST", "/api/licenses/{id}/free", Confirmed),
        ("POST", "/api/licenses/{id}/keep", SignedIn),
        // It asks for the password itself once the wizard is over.
        ("GET", "/api/own/key", SignedIn),
        ("GET", "/api/own/diagnostics", SignedIn),
        ("GET", "/api/own/codes", SignedIn),
    ]
};

pub(crate) fn router(a: Arc<Admin>) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/{file}", get(file))
        .route("/fonts/{file}", get(font))
        .route("/api/state", get(state))
        .route("/api/first/code", post(auth::first_code))
        .route("/api/first/ask", post(auth::first_ask))
        .route("/api/first/finish", post(auth::first_finish))
        .route("/api/login/start", post(auth::use_start))
        .route("/api/login/finish", post(auth::login_finish))
        .route("/api/logout", post(auth::logout))
        .route("/api/confirm/start", post(auth::use_start))
        .route("/api/confirm/finish", post(auth::confirm_finish))
        .route("/api/passkeys", get(auth::passkeys))
        .route("/api/passkeys/start", post(auth::passkey_start))
        .route("/api/passkeys/finish", post(auth::passkey_finish))
        .route("/api/passkeys/{id}", delete(auth::passkey_remove))
        .route("/api/overview", get(health::overview))
        .route("/api/invites", get(people::invites).post(people::invite))
        .route("/api/invites/{id}/resend", post(people::resend))
        .route("/api/invites/{id}", delete(people::uninvite))
        .route("/api/registration", put(people::registration))
        .route("/api/accounts", get(people::accounts))
        .route("/api/plans", get(plans::list).post(plans::new))
        .route("/api/plans/publish", post(plans::publish))
        .route("/api/plans/{id}", delete(plans::delete))
        .route("/api/plans/{id}/draft", put(plans::draft).delete(plans::discard))
        .route("/api/billing", get(billing::get).put(billing::put))
        .route("/api/discounts", get(billing::discounts).post(billing::new_discount))
        .route("/api/discounts/{id}", put(billing::edit_discount).delete(billing::delete_discount))
        .route("/api/discounts/{id}/stop", post(billing::stop_discount))
        .route("/api/subscriptions", get(billing::subscriptions))
        .route("/api/licenses", get(billing::licenses))
        .route("/api/ink", get(ink::get).put(ink::put))
        .route("/api/ink/providers", post(ink::new_provider))
        .route("/api/ink/providers/{id}", put(ink::put_provider).delete(ink::drop_provider))
        .route("/api/ink/providers/{id}/models", get(ink::models_of))
        .route("/api/ink/models", put(ink::put_models))
        .route("/api/ink/tools/{id}", put(ink::put_tool))
        .route("/api/schools", get(billing::schools).put(billing::set_school))
        .route("/api/schools/{domain}", delete(billing::forget_school))
        .route("/api/accounts/{id}/plan", put(plans::give).delete(plans::take))
        .route("/api/accounts/{id}", get(people::account).delete(people::delete))
        .route("/api/accounts/{id}/limit", put(people::limit))
        .route("/api/accounts/{id}/suspend", post(people::suspend))
        .route("/api/accounts/{id}/resume", post(people::resume))
        .route("/api/accounts/{id}/undelete", post(people::undelete))
        .route("/api/accounts/{id}/devices", delete(people::sign_out_all))
        .route("/api/accounts/{id}/devices/{device}", delete(people::sign_out_one))
        .route("/api/pages", get(pages::list))
        .route("/api/pages/{id}/withdraw", post(pages::withdraw))
        .route("/api/pages/{id}/restore", post(pages::restore))
        .route("/api/pages/{id}/reports", delete(pages::dismiss))
        .route("/api/server", get(health::server))
        .route("/api/backups", post(health::backup))
        .route("/api/backups/{id}/check", post(health::check))
        .route("/api/backups/keep", put(health::set_keep))
        .route("/api/mail/test", post(health::mail_test))
        .route("/api/errors/{kind}/seen", post(health::error_seen))
        .route("/api/log", get(health::log))
        .route("/api/settings", get(own::get).put(own::put))
        .route("/api/settings/mail-test", post(own::mail_test))
        .route("/api/settings/version", post(own::version))
        .route("/api/settings/sessions", delete(own::end_sessions))
        .route("/api/settings/key", get(own::key))
        .route("/api/settings/diagnostics", get(own::diagnostics))
        .route("/api/own", get(own::get).put(own::put))
        .route("/api/own/password", post(own::password))
        .route("/api/own/restorable", get(own::restorable))
        .route("/api/own/restore", post(own::restore))
        .route("/api/own/login", post(own::login))
        .route("/api/own/forgot", post(own::forgot))
        .route("/api/own/forgot/finish", post(own::forgot_finish))
        .route("/api/own/confirm", post(own::confirm))
        .route("/api/own/change-password", post(own::change_password))
        .route("/api/own/sessions", delete(own::end_sessions))
        .route("/api/own/finish", post(own::finish))
        .route("/api/own/check-address", post(own::check_address))
        .route("/api/own/cloudflare", post(cloudflare::setup).delete(cloudflare::stop))
        .route("/api/own/cloudflare/look", post(cloudflare::look))
        .route("/api/own/cloudflare/left", delete(cloudflare::seen))
        .route("/api/own/mail-test", post(own::mail_test))
        .route("/api/own/version", post(own::version))
        .route("/api/own/license", get(license::own::get))
        .route("/api/own/license/ask", post(license::own::ask).delete(license::own::cancel))
        .route("/api/own/license/check", post(license::own::check))
        .route("/api/own/license/release", post(license::own::release))
        .route("/api/own/license/family", post(license::own::family))
        .route("/api/licenses/{id}/free", post(crate::billing::panel::free_license))
        .route("/api/licenses/{id}/keep", post(crate::billing::panel::keep_license))
        .route("/api/own/key", get(own::key))
        .route("/api/own/diagnostics", get(own::diagnostics))
        .route("/api/own/codes", get(own::codes))
        .layer(middleware::from_fn_with_state(a.clone(), guard))
        .layer(DefaultBodyLimit::max(256 * 1024))
        .with_state(a)
}

/// What not every server has: a panel opened with a password has no passkeys, and one's own server, no plans.
fn in_edition(path: &str, app: &App) -> bool {
    const PASSKEYS: &[&str] = &["/api/first/", "/api/login/", "/api/confirm/", "/api/passkeys", "/api/settings"];
    const PLANS: &[&str] = &["/api/plans", "/api/billing", "/api/discounts", "/api/subscriptions", "/api/licenses", "/api/schools", "/api/registration", "/api/accounts/{id}/plan", "/api/backups/keep", "/api/mail/test"];
    let of = |all: &[&str]| all.iter().any(|f| path.starts_with(f));
    if app.home.is_none() { !path.starts_with("/api/own") } else { !of(PASSKEYS) && !(app.is_own() && of(PLANS)) }
}

fn access(method: &str, path: &str) -> Option<Access> {
    let method = if method == "HEAD" { "GET" } else { method };
    ROUTES.iter().find(|(m, p, _)| *m == method && *p == path).map(|r| r.2)
}

async fn guard(State(a): State<Arc<Admin>>, mut req: Request, next: Next) -> Response {
    if let Err(e) = check(&a, &mut req).await {
        return private(e.into_response());
    }
    private(next.run(req).await)
}

async fn check(a: &Arc<Admin>, req: &mut Request) -> Result<(), AdminErr> {
    let Some(access) = may_come(a, req)? else { return Ok(()) };
    // The page itself comes out, to say why.
    let page = !req.uri().path().starts_with("/api/") || req.uri().path() == "/api/state";
    // Whoever comes first sets the password: only from home. The panel of Folio's server, never from anywhere else.
    if a.app.home.is_some() && !page && (a.app.cfg.folio || !a.app.db(|db| db.has_password()).await?) {
        let peer = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip());
        if !peer.is_some_and(own::from_home) {
            return Err(AdminErr::new(StatusCode::FORBIDDEN, "home_only", "open it from the network the server is in"));
        }
    }
    if access == Access::Open {
        return Ok(());
    }
    let who = session(a, req.headers()).await?.ok_or_else(|| AdminErr::new(StatusCode::UNAUTHORIZED, "signed_out", "sign in"))?;
    if access == Access::Confirmed {
        let h = who.token_hash.clone();
        if !a.app.db(move |db| db.take_confirmation(&h)).await? {
            return Err(AdminErr::confirm());
        }
    }
    req.extensions_mut().insert(who);
    Ok(())
}

/// Where the request comes from, and what its route needs (`None`: there is no such route, the 404 says it).
fn may_come(a: &Admin, req: &Request) -> Result<Option<Access>, AdminErr> {
    let head = |n: header::HeaderName| req.headers().get(n).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let host = head(header::HOST);
    // The tunnel only comes to Folio's port. Were it pointed here by hand, in Cloudflare, it is still the internet.
    if req.headers().contains_key(crate::proxy::CF_CALLER) && a.app.home.as_ref().is_some_and(|h| h.settings().way == crate::home::settings::Way::Tunnel) {
        return Err(AdminErr::new(StatusCode::FORBIDDEN, "home_only", "open it from the network the server is in"));
    }
    let ours = match &a.app.home {
        Some(h) => own::may_open(host, &h.settings().domain),
        None => host == a.host,
    };
    if !ours {
        return Err(AdminErr::new(StatusCode::FORBIDDEN, "origin", &format!("open the panel at {}", a.pk.origin)));
    }
    let Some(path) = req.extensions().get::<MatchedPath>() else { return Ok(None) };
    if !in_edition(path.as_str(), &a.app) {
        return Err(AdminErr::gone());
    }
    let access = access(req.method().as_str(), path.as_str()).ok_or_else(|| AdminErr::new(StatusCode::METHOD_NOT_ALLOWED, "bad", "no such route"))?;
    if !matches!(*req.method(), Method::GET | Method::HEAD) {
        // Browsers put `Origin` on every one of these.
        let json = *req.method() == Method::DELETE || head(header::CONTENT_TYPE).split(';').next().is_some_and(|t| t.trim() == "application/json");
        let origin = head(header::ORIGIN);
        let same = if a.app.home.is_some() { origin.split_once("://").is_some_and(|(s, h)| matches!(s, "http" | "https") && h == host) } else { origin == a.pk.origin };
        if !same || !json {
            return Err(AdminErr::new(StatusCode::FORBIDDEN, "origin", "not from this page"));
        }
    }
    Ok(Some(access))
}

async fn session(a: &Arc<Admin>, headers: &HeaderMap) -> Result<Option<AdminWho>, AdminErr> {
    let Some(token) = a.token(headers) else { return Ok(None) };
    // The page asking on its own, with nobody there.
    let renew = !headers.contains_key("x-folio-alone");
    Ok(a.app.db(move |db| db.admin_session(&token, renew)).await?)
}

/// Nothing of the panel is kept by the browser, framed, or read by another site.
fn private(mut r: Response) -> Response {
    const HEADERS: &[(&str, &str)] = &[
        ("cache-control", "no-store"),
        ("content-security-policy", CSP),
        ("referrer-policy", "no-referrer"),
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("cross-origin-opener-policy", "same-origin"),
        ("cross-origin-resource-policy", "same-origin"),
        ("permissions-policy", "publickey-credentials-get=(self), publickey-credentials-create=(self), camera=(), microphone=(), geolocation=()"),
    ];
    for (k, v) in HEADERS {
        r.headers_mut().insert(header::HeaderName::from_static(k), header::HeaderValue::from_static(v));
    }
    r
}

const CSP: &str =
    "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; font-src 'self'; img-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

// ------------------------------------------------------------------ the page

async fn state(State(a): State<Arc<Admin>>, headers: HeaderMap) -> Res {
    let who = session(&a, &headers).await?;
    if let Some(h) = &a.app.home {
        let s = h.settings();
        let password = a.app.db(|db| db.has_password()).await?;
        return Ok(Json(json!({ "edition": if a.app.is_own() { "own" } else { "folio" }, "signed_in": who.is_some(), "email": null, "host": if a.app.is_own() { s.name.clone() } else { public_host(&a.app) }, "has_admin": password, "password": password, "ready": password && s.ready, "service": crate::install::password_command(), "restarting": h.restarting() })).into_response());
    }
    let has = a.app.db(|db| db.has_admin()).await?;
    Ok(Json(json!({ "edition": "folio", "signed_in": who.is_some(), "email": who.map(|w| w.email), "host": public_host(&a.app), "has_admin": has })).into_response())
}

/// The server's public name, for the page's header.
fn public_host(app: &App) -> String {
    let url = app.cfg.public_url.as_deref().and_then(|u| Url::parse(u).ok());
    url.and_then(|u| Some(u.port().map_or_else(|| u.host_str().map(str::to_string), |p| Some(format!("{}:{p}", u.host_str()?)))?)).unwrap_or_else(|| app.cfg.listen.to_string())
}

fn found(f: Option<(&'static str, &'static [u8])>) -> Response {
    match f {
        Some((kind, bytes)) => ([(header::CONTENT_TYPE, kind)], bytes).into_response(),
        None => AdminErr::gone().into_response(),
    }
}

async fn index() -> Response {
    found(Some(("text/html; charset=utf-8", include_bytes!("../web/admin/index.html"))))
}

async fn file(Path(name): Path<String>) -> Response {
    const CSS: &str = "text/css; charset=utf-8";
    const JS: &str = "text/javascript; charset=utf-8";
    found(match name.as_str() {
        "admin.css" => Some((CSS, include_bytes!("../web/admin/admin.css"))),
        "admin.js" => Some((JS, include_bytes!("../web/admin/admin.js"))),
        "billing.js" => Some((JS, include_bytes!("../web/admin/billing.js"))),
        "ink.js" => Some((JS, include_bytes!("../web/admin/ink.js"))),
        "own.js" => Some((JS, include_bytes!("../web/admin/own.js"))),
        "es.js" => Some((JS, include_bytes!("../web/admin/es.js"))),
        "en.js" => Some((JS, include_bytes!("../web/admin/en.js"))),
        _ => None,
    })
}

async fn font(Path(name): Path<String>) -> Response {
    found(FONTS.iter().find(|(n, _)| *n == name).map(|(_, b)| ("font/woff2", *b)))
}

const FONTS: &[(&str, &[u8])] = &[("inter.woff2", include_bytes!("../web/admin/fonts/inter.woff2")), ("serif.woff2", include_bytes!("../web/admin/fonts/serif.woff2"))];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_has_both_languages_and_nothing_from_elsewhere() {
        let file = |f: &'static [u8]| std::str::from_utf8(f).unwrap();
        let (es, en, js, css, html) = (file(include_bytes!("../web/admin/es.js")), file(include_bytes!("../web/admin/en.js")), file(include_bytes!("../web/admin/admin.js")), file(include_bytes!("../web/admin/admin.css")), file(include_bytes!("../web/admin/index.html")));
        let pay = file(include_bytes!("../web/admin/billing.js"));
        let ink = file(include_bytes!("../web/admin/ink.js"));
        // Each key and the values it takes.
        let texts = |t: &str| {
            let entry = |l: &str| Some((l.trim().strip_prefix('"')?.split_once("\": ")?.0.to_string(), l.to_string()));
            t.lines().filter_map(entry).map(|(k, l)| (k, l.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|(v, _)| v.to_string()).filter(|v| v.chars().all(char::is_alphanumeric)).collect())).collect::<Vec<(String, std::collections::BTreeSet<String>)>>()
        };
        assert_eq!(texts(es), texts(en));
        assert!(texts(es).len() > 100);
        for t in [es, en, js, pay, ink, css, html] {
            assert!(!t.contains("http://") && !t.contains("https://") && !t.contains("@import") && !t.contains("eval("));
        }
        assert!(!html.contains("style=") && !html.contains("<style") && [js, pay, ink].iter().all(|j| !j.contains("style=\"") && !j.contains(" onclick=")));
    }

    #[test]
    fn every_route_of_the_panel_is_in_the_table() {
        let src = include_str!("mod.rs");
        let body = src.split("pub(crate) fn router(").nth(1).unwrap().split("\n}\n").next().unwrap();
        let mut n = 0;
        for line in body.lines().filter(|l| l.contains(".route(\"")) {
            let (path, handlers) = line.split_once(".route(\"").unwrap().1.split_once('"').unwrap();
            for (call, method) in [("get(", "GET"), ("put(", "PUT"), ("post(", "POST"), ("delete(", "DELETE"), ("patch(", "PATCH"), ("any(", "ANY")] {
                if handlers.contains(&format!(" {call}")) || handlers.contains(&format!(".{call}")) {
                    assert!(access(method, path).is_some(), "{method} {path} is not in ROUTES");
                    n += 1;
                }
            }
        }
        assert_eq!(n, ROUTES.len(), "a route of the table is not in the router");
        // What needs no session is the page and coming in, nothing else.
        assert!(ROUTES.iter().all(|(_, p, a)| *a != Access::Open || !p.starts_with("/api/") || ["/api/state", "/api/first/", "/api/login/", "/api/own/password", "/api/own/restor", "/api/own/login", "/api/own/forgot"].iter().any(|s| p.starts_with(s))));
    }
}
