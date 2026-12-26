//! The HTTP API (docs/PLAN_FOLIO_CLOUD.md 7.5):
//!
//! | Route | |
//! |---|---|
//! | `GET /status` | service status (JSON) |
//! | `GET /ws` | the device's WebSocket (`ws.rs`) |
//! | `GET /notebooks/{id}/batches?after=N&limit=M` | polling fallback (CBOR [`BatchPage`]) |
//! | `PUT/GET /notebooks/{id}/snapshots/{doc_key}` | the latest sealed snapshot of a document |
//! | `PUT/GET /blobs/{notebook}/{blob}` | sealed attachments, and Quill's vectors |
//! | space, backups, pages' versions | `space.rs`, `copies.rs`, `versions.rs` |
//! | account, OPAQUE, roster and key routes | `account.rs` (table in `folio_cloud_proto::api`) |
//! | changing the address, the export, deleting the account | `own.rs` |
//! | teams | `teams.rs` |
//! | published pages: `/pages` for the app, `/p/` for everybody | `pages.rs` |
//! | passkeys, the browser page, a new device's request | `passkey.rs`, `desktop.rs`, `link.rs` |
//! | signing in to the website, and what it may read | `oauth/` |
//! | `GET /dev/last-code?email=` | only with `--dev` (JSON) |
//!
//! Who may call each route is [`ROUTES`]: nobody without a session, but for the few that make one, and
//! nothing with a session that has only an email code behind it, but for what proves it. [`guard`] applies it
//! before any handler, and refuses a route that is not in the table; the handlers check again ([`auth`] takes
//! only proven sessions).
//! Errors are JSON [`ApiError`] with the typed refusal when there is one.

use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, MatchedPath, Path, Query, Request, State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use folio_cloud_proto::wire::{self, ApiError, BatchPage, Reject, Status};
use folio_cloud_proto::{Kind, Uuid};
use serde::Deserialize;

use crate::billing::{self, web};
use crate::App;
use crate::account as acct;
use crate::mail::Lang;
use crate::{copies, desktop, ink, invites, license, link, oauth, own, pages, passkey, settings, space, teams, versions};
use crate::db::Authed;

pub struct HttpErr(pub StatusCode, pub ApiError);

impl IntoResponse for HttpErr {
    fn into_response(self) -> Response {
        (self.0, axum::Json(self.1)).into_response()
    }
}

impl From<Reject> for HttpErr {
    fn from(r: Reject) -> HttpErr {
        let status = match &r {
            Reject::TooLarge { .. } => StatusCode::PAYLOAD_TOO_LARGE,
            Reject::RateLimited { .. } => StatusCode::TOO_MANY_REQUESTS,
            Reject::QuotaExceeded { .. } => StatusCode::INSUFFICIENT_STORAGE,
            Reject::NotMember | Reject::ReadOnly | Reject::WrongDevice | Reject::BadSignature | Reject::Unproven | Reject::ConfirmPassword | Reject::Suspended | Reject::Deleting { .. } => StatusCode::FORBIDDEN,
            Reject::UnknownNotebook => StatusCode::NOT_FOUND,
            Reject::BadHeader { .. } | Reject::WrongEpoch { .. } => StatusCode::BAD_REQUEST,
            Reject::CounterReplay { .. } | Reject::StaleSnapshot { .. } => StatusCode::CONFLICT,
            Reject::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        };
        HttpErr(status, ApiError { message: r.to_string(), reject: Some(r), proto_major: None })
    }
}

impl From<anyhow::Error> for HttpErr {
    fn from(e: anyhow::Error) -> HttpErr {
        if e.is::<crate::license::NoSeats>() {
            return plain(StatusCode::PAYMENT_REQUIRED, &e.to_string());
        }
        folio_log::error("cloud: request failed", &[("error", folio_log::err(&e))]);
        HttpErr(StatusCode::INTERNAL_SERVER_ERROR, ApiError { reject: Some(Reject::Internal), message: "server error".into(), proto_major: None })
    }
}

pub(crate) fn plain(status: StatusCode, message: &str) -> HttpErr {
    HttpErr(status, ApiError { reject: None, message: message.into(), proto_major: None })
}

pub(crate) fn cbor(bytes: Vec<u8>) -> Response {
    ([(header::CONTENT_TYPE, "application/cbor")], bytes).into_response()
}

pub(crate) fn octets(bytes: Vec<u8>) -> Response {
    ([(header::CONTENT_TYPE, "application/octet-stream")], bytes).into_response()
}

pub(crate) type Res = Result<Response, HttpErr>;

pub fn router(app: Arc<App>) -> Router {
    let limit = app.cfg.max_snapshot_bytes.max(app.cfg.max_blob_bytes) as usize + 64 * 1024;
    let mut r = Router::new()
        .route("/status", get(status))
        .route("/ws", get(ws))
        .route("/auth/email/start", post(acct::email_start))
        .route("/auth/email/verify", post(acct::email_verify))
        .route("/auth/logout", post(acct::logout))
        .route("/auth/brief", post(acct::brief))
        .route("/opaque/register/start", post(acct::register_start))
        .route("/opaque/register/finish", post(acct::register_finish))
        .route("/opaque/login/start", post(acct::login_start))
        .route("/opaque/login/finish", post(acct::login_finish))
        .route("/account/setup", put(acct::account_setup))
        .route("/account/keys", get(acct::account_keys))
        .route("/account/recover", post(acct::recover))
        .route("/account/slots", put(acct::put_account_slots))
        .route("/account/devices", put(acct::put_device_list))
        .route("/account/rotate", post(crate::rotate::rotate))
        .route("/auth/passkey/login/start", post(passkey::login_start))
        .route("/auth/passkey/login/finish", post(passkey::login_finish))
        .route("/auth/passkey/register/start", post(passkey::register_start))
        .route("/auth/passkey/register/finish", post(passkey::register_finish))
        .route("/account/passkeys", get(passkey::list))
        .route("/account/passkeys/{cred}", delete(passkey::remove))
        .route("/.well-known/assetlinks.json", get(crate::android::links))
        .route("/i", get(crate::invited::page))
        .route("/i/invited.js", get(crate::invited::script))
        .route("/auth/desktop", get(desktop::page))
        .route("/auth/desktop/done", get(desktop::done_page))
        .route("/auth/desktop/desktop.js", get(desktop::script))
        .route("/auth/desktop/desktop.css", get(desktop::style))
        .route("/auth/desktop/start", post(desktop::start))
        .route("/auth/desktop/options", post(desktop::options))
        .route("/auth/desktop/finish", post(desktop::finish))
        .route("/auth/desktop/cancel", post(desktop::cancel))
        .route("/auth/desktop/exchange", post(desktop::exchange))
        .route("/auth/passkey.js", get(desktop::passkey_script))
        .route("/.well-known/openid-configuration", get(oauth::token::discovery))
        .route("/oauth/jwks", get(oauth::token::jwks))
        .route("/oauth/authorize", get(oauth::authorize))
        .route("/oauth/page.js", get(oauth::script))
        .route("/oauth/page.css", get(oauth::style))
        .route("/oauth/page/email", post(oauth::email))
        .route("/oauth/page/code", post(oauth::code))
        .route("/oauth/page/create", post(oauth::create))
        .route("/oauth/page/passkey/options", post(oauth::passkey_options))
        .route("/oauth/page/passkey/finish", post(oauth::passkey_finish))
        .route("/oauth/page/cancel", post(oauth::cancel))
        .route("/oauth/token", post(oauth::token::exchange))
        .route("/oauth/revoke", post(oauth::token::revoke))
        .route("/oauth/userinfo", get(oauth::token::userinfo).post(oauth::token::userinfo))
        .route("/web/v1/account", get(oauth::token::account))
        .route("/web/v1/catalog", get(web::catalog))
        .route("/web/v1/quote", post(web::quote))
        .route("/web/v1/checkout", post(web::checkout))
        .route("/web/v1/portal", post(web::portal))
        .route("/web/v1/licenses", get(web::licenses))
        .route("/ink", get(ink::relay::info))
        .route("/ink/ask", post(ink::relay::ask).layer(DefaultBodyLimit::max(ink::relay::MAX_ASK)))
        .route("/web/v1/student/start", post(web::student_start))
        .route("/web/v1/student/verify", post(web::student_verify))
        .route("/billing/webhook/stripe", post(billing::webhook))
        .route("/link", post(link::start).get(link::list))
        .route("/link/{id}", get(link::view))
        .route("/link/{id}/offer", post(link::offer))
        .route("/link/{id}/claim", post(link::claim))
        .route("/link/{id}/answer", post(link::answer))
        .route("/link/{id}/grant", post(link::grant))
        .route("/link/{id}/done", post(link::done))
        .route("/link/{id}/cancel", post(link::cancel))
        .route("/account/info", get(acct::account_info))
        .route("/account/name", put(acct::put_account_name))
        .route("/account/settings", get(settings::get).put(settings::put))
        .route("/account/space", get(space::report))
        .route("/account/email/start", post(own::email_start))
        .route("/account/email/finish", post(own::email_finish))
        .route("/account/export", get(own::export))
        .route("/account/delete", post(own::delete))
        .route("/account/keep", post(own::keep))
        .route("/devices", get(acct::list_devices))
        .route("/devices/{id}", delete(acct::revoke_device))
        .route("/accounts/lookup", get(acct::lookup))
        .route("/notebooks", post(acct::create_notebook).get(acct::list_notebooks))
        .route("/notebooks/{id}", delete(acct::delete_notebook))
        .route("/notebooks/{id}/name", put(acct::put_name))
        .route("/notebooks/{id}/size", get(acct::join_size))
        .route("/notebooks/{id}/used", put(acct::put_used))
        .route("/notebooks/{id}/clean", post(space::clean))
        .route("/notebooks/{id}/history", get(versions::list))
        .route("/notebooks/{id}/history/drop", post(versions::drop_some))
        .route("/notebooks/{id}/history/{version}", put(versions::put).get(versions::get))
        .route("/backups", post(copies::start).get(copies::list))
        .route("/backups/{id}", delete(copies::delete))
        .route("/backups/{id}/done", post(copies::done))
        .route("/backups/{id}/piece/{n}", put(copies::put_piece).get(copies::get_piece))
        .route("/pages", get(pages::list).post(pages::start))
        .route("/notebooks/{id}/pages", put(pages::put_editors))
        .route("/pages/{id}", delete(pages::delete))
        .route("/pages/{id}/about", put(pages::put_about))
        .route("/pages/{id}/file/{n}", put(pages::put_file))
        .route("/pages/{id}/done", post(pages::done))
        .route("/p/", get(pages::nothing))
        .route("/p/_/{file}", get(pages::part))
        .route("/p/{slug}", get(pages::view))
        .route("/p/{slug}/{n}", get(pages::view_n))
        .route("/p/{slug}/f/{n}", get(pages::file))
        .route("/p/{slug}/copy", get(pages::copy))
        .route("/p/{slug}/report", get(pages::report).post(pages::put_report))
        .route("/notebooks/{id}/prove", post(acct::prove_start))
        .route("/notebooks/{id}/prove/finish", post(acct::prove_finish))
        .route("/notebooks/{id}/roster", get(acct::get_roster).put(acct::put_roster))
        .route("/notebooks/{id}/rekey", post(acct::rekey))
        .route("/notebooks/{id}/purge", post(acct::purge))
        .route("/notebooks/{id}/keys", get(acct::member_keys))
        .route("/notebooks/{id}/slots", put(acct::put_member_slots))
        .route("/notebooks/{id}/people", get(invites::people))
        .route("/notebooks/{id}/invites", post(invites::create))
        .route("/notebooks/{id}/invites/{invite}", delete(invites::withdraw))
        .route("/notebooks/{id}/invites/{invite}/secret", put(invites::put_secret))
        .route("/notebooks/{id}/leave", post(invites::leave))
        .route("/invites", get(invites::mine))
        .route("/invites/{id}", get(invites::one))
        .route("/invites/{id}/accept", post(invites::accept))
        .route("/invites/{id}/decline", post(invites::decline))
        .route("/teams", get(teams::list).post(teams::create))
        .route("/teams/{id}", put(teams::update).delete(teams::dissolve))
        .route("/teams/{id}/leave", post(teams::leave))
        .route("/teams/{id}/log", get(teams::activity))
        .route("/teams/{id}/invites", post(teams::invite))
        .route("/teams/{id}/invites/{invite}", delete(teams::withdraw))
        .route("/teams/{id}/invites/{invite}/secret", put(teams::put_secret))
        .route("/team-invites", get(teams::invites))
        .route("/team-invites/{id}", get(teams::invited))
        .route("/team-invites/{id}/accept", post(teams::accept))
        .route("/team-invites/{id}/decline", post(teams::decline))
        .route("/notebooks/{id}/team", get(teams::book_keys))
        .route("/notebooks/{id}/team/names", put(teams::put_names))
        .route("/notebooks/{id}/team/ask", post(teams::ask))
        .route("/notebooks/{id}/batches", get(batches))
        .route("/notebooks/{id}/snapshots/{doc_key}", put(put_snapshot).get(get_snapshot))
        .route("/license/v1/ask", post(license::folio::ask))
        .route("/license/v1/poll", post(license::folio::poll))
        .route("/license/v1/check", post(license::folio::check))
        .route("/license/v1/release", post(license::folio::release))
        .route("/web/v1/activations/{code}", get(license::folio::activation))
        .route("/web/v1/activations/{code}/approve", post(license::folio::approve))
        .route("/web/v1/licenses/{id}/move", post(license::folio::ask_move))
        .route("/blobs/{notebook}/{blob}", put(put_blob).get(get_blob));
    if app.cfg.dev {
        r = r.route("/dev/last-code", get(acct::dev_last_code));
        r = r.route("/dev/mails", get(own::dev_mails));
        r = r.route("/dev/stripe", post(billing::dev_tick));
        r = r.route("/dev/stripe/{id}", get(billing::dev_page).post(billing::dev_press));
    }
    r.layer(middleware::from_fn_with_state(app.clone(), guard)).layer(DefaultBodyLimit::max(limit)).with_state(app)
}

/// What a server without its licence answers.
pub const STOPPED: &str = "this server has no licence";

/// What a route asks of the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// No session. (`/ws`: its `hello` needs a proven one. `/auth/desktop/start` and `exchange`: adding a
    /// passkey needs one, signing in does not.)
    Public,
    /// Any session at all, a suspended account's too: to log out.
    Any,
    /// Like [`Access::Unproven`], and also of an account its owner is deleting: to prove itself, and then keep it.
    Returning,
    /// Any session, also one with only an email code behind it: what it needs to prove itself, to create the
    /// account. What the route does with a session that is not proven is in its handler.
    Unproven,
    /// A session that proved itself.
    Proven,
    /// Not a session of ours: an access token of the website (`oauth/`), which opens nothing else.
    Website,
}

/// Every route and what it needs. One that is missing here is refused.
pub const ROUTES: &[(&str, &str, Access)] = {
    use Access::*;
    &[
        ("GET", "/status", Public),
        ("GET", "/ws", Public),
        // Another server, with a secret of its own.
        ("POST", "/license/v1/ask", Public),
        ("POST", "/license/v1/poll", Public),
        ("POST", "/license/v1/check", Public),
        ("POST", "/license/v1/release", Public),
        ("GET", "/web/v1/activations/{code}", Website),
        ("POST", "/web/v1/activations/{code}/approve", Website),
        ("POST", "/web/v1/licenses/{id}/move", Website),
        ("POST", "/auth/email/start", Public),
        ("POST", "/auth/email/verify", Public),
        ("POST", "/auth/logout", Any),
        ("POST", "/auth/brief", Proven),
        ("POST", "/opaque/register/start", Unproven),
        ("POST", "/opaque/register/finish", Unproven),
        ("POST", "/opaque/login/start", Returning),
        ("POST", "/opaque/login/finish", Returning),
        ("GET", "/ink", Proven),
        ("POST", "/ink/ask", Proven),
        ("PUT", "/account/setup", Unproven),
        ("POST", "/account/recover", Returning),
        ("GET", "/account/keys", Proven),
        ("PUT", "/account/slots", Proven),
        ("PUT", "/account/devices", Proven),
        ("POST", "/account/rotate", Proven),
        ("GET", "/account/passkeys", Proven),
        ("DELETE", "/account/passkeys/{cred}", Proven),
        ("GET", "/account/info", Proven),
        ("PUT", "/account/name", Proven),
        ("GET", "/account/settings", Proven),
        ("PUT", "/account/settings", Proven),
        ("GET", "/account/space", Proven),
        ("POST", "/account/email/start", Proven),
        ("POST", "/account/email/finish", Proven),
        ("GET", "/account/export", Proven),
        ("POST", "/account/delete", Proven),
        ("POST", "/account/keep", Returning),
        ("POST", "/auth/passkey/login/start", Public),
        ("POST", "/auth/passkey/login/finish", Public),
        ("POST", "/auth/passkey/register/start", Proven),
        ("POST", "/auth/passkey/register/finish", Proven),
        ("GET", "/auth/desktop", Public),
        ("GET", "/.well-known/assetlinks.json", Public),
        ("GET", "/i", Public),
        ("GET", "/i/invited.js", Public),
        ("GET", "/auth/desktop/done", Public),
        ("GET", "/auth/desktop/desktop.js", Public),
        ("GET", "/auth/desktop/desktop.css", Public),
        ("POST", "/auth/desktop/start", Public),
        ("POST", "/auth/desktop/options", Public),
        ("POST", "/auth/desktop/finish", Public),
        ("POST", "/auth/desktop/cancel", Public),
        ("POST", "/auth/desktop/exchange", Public),
        ("GET", "/auth/passkey.js", Public),
        ("GET", "/.well-known/openid-configuration", Public),
        ("GET", "/oauth/jwks", Public),
        ("GET", "/oauth/authorize", Public),
        ("GET", "/oauth/page.js", Public),
        ("GET", "/oauth/page.css", Public),
        ("POST", "/oauth/page/email", Public),
        ("POST", "/oauth/page/code", Public),
        ("POST", "/oauth/page/create", Public),
        ("POST", "/oauth/page/passkey/options", Public),
        ("POST", "/oauth/page/passkey/finish", Public),
        ("POST", "/oauth/page/cancel", Public),
        ("POST", "/oauth/token", Public),
        ("POST", "/oauth/revoke", Public),
        ("GET", "/oauth/userinfo", Website),
        ("POST", "/oauth/userinfo", Website),
        ("GET", "/web/v1/account", Website),
        // What is for sale is for anybody to see.
        ("GET", "/web/v1/catalog", Public),
        ("POST", "/web/v1/quote", Website),
        ("POST", "/web/v1/checkout", Website),
        ("POST", "/web/v1/portal", Website),
        ("GET", "/web/v1/licenses", Website),
        ("POST", "/web/v1/student/start", Website),
        ("POST", "/web/v1/student/verify", Website),
        // Signed by Stripe.
        ("POST", "/billing/webhook/stripe", Public),
        ("POST", "/link", Unproven),
        ("GET", "/link", Proven),
        ("GET", "/link/{id}", Unproven),
        ("POST", "/link/{id}/offer", Proven),
        ("POST", "/link/{id}/claim", Unproven),
        ("POST", "/link/{id}/answer", Unproven),
        ("POST", "/link/{id}/grant", Proven),
        ("POST", "/link/{id}/done", Unproven),
        ("POST", "/link/{id}/cancel", Unproven),
        ("GET", "/devices", Proven),
        ("DELETE", "/devices/{id}", Proven),
        ("GET", "/accounts/lookup", Proven),
        ("POST", "/notebooks", Proven),
        ("GET", "/notebooks", Proven),
        ("DELETE", "/notebooks/{id}", Proven),
        ("PUT", "/notebooks/{id}/name", Proven),
        ("GET", "/notebooks/{id}/size", Proven),
        ("POST", "/notebooks/{id}/clean", Proven),
        ("GET", "/notebooks/{id}/history", Proven),
        ("POST", "/notebooks/{id}/history/drop", Proven),
        ("PUT", "/notebooks/{id}/history/{version}", Proven),
        ("GET", "/notebooks/{id}/history/{version}", Proven),
        ("GET", "/backups", Proven),
        ("POST", "/backups", Proven),
        ("DELETE", "/backups/{id}", Proven),
        ("POST", "/backups/{id}/done", Proven),
        ("PUT", "/backups/{id}/piece/{n}", Proven),
        ("GET", "/backups/{id}/piece/{n}", Proven),
        ("GET", "/pages", Proven),
        ("POST", "/pages", Proven),
        ("PUT", "/notebooks/{id}/pages", Proven),
        ("DELETE", "/pages/{id}", Proven),
        ("PUT", "/pages/{id}/about", Proven),
        ("PUT", "/pages/{id}/file/{n}", Proven),
        ("POST", "/pages/{id}/done", Proven),
        ("GET", "/p/", Public),
        ("GET", "/p/_/{file}", Public),
        ("GET", "/p/{slug}", Public),
        ("GET", "/p/{slug}/{n}", Public),
        ("GET", "/p/{slug}/f/{n}", Public),
        ("GET", "/p/{slug}/copy", Public),
        ("GET", "/p/{slug}/report", Public),
        ("POST", "/p/{slug}/report", Public),
        ("POST", "/notebooks/{id}/prove", Proven),
        ("POST", "/notebooks/{id}/prove/finish", Proven),
        ("GET", "/notebooks/{id}/roster", Proven),
        ("PUT", "/notebooks/{id}/roster", Proven),
        ("POST", "/notebooks/{id}/rekey", Proven),
        ("POST", "/notebooks/{id}/purge", Proven),
        ("GET", "/notebooks/{id}/keys", Proven),
        ("PUT", "/notebooks/{id}/slots", Proven),
        ("GET", "/notebooks/{id}/people", Proven),
        ("POST", "/notebooks/{id}/invites", Proven),
        ("DELETE", "/notebooks/{id}/invites/{invite}", Proven),
        ("PUT", "/notebooks/{id}/invites/{invite}/secret", Proven),
        ("POST", "/notebooks/{id}/leave", Proven),
        ("GET", "/invites", Proven),
        ("GET", "/invites/{id}", Proven),
        ("POST", "/invites/{id}/accept", Proven),
        ("POST", "/invites/{id}/decline", Proven),
        ("GET", "/teams", Proven),
        ("POST", "/teams", Proven),
        ("PUT", "/teams/{id}", Proven),
        ("DELETE", "/teams/{id}", Proven),
        ("POST", "/teams/{id}/leave", Proven),
        ("GET", "/teams/{id}/log", Proven),
        ("POST", "/teams/{id}/invites", Proven),
        ("DELETE", "/teams/{id}/invites/{invite}", Proven),
        ("PUT", "/teams/{id}/invites/{invite}/secret", Proven),
        ("GET", "/team-invites", Proven),
        ("GET", "/team-invites/{id}", Proven),
        ("POST", "/team-invites/{id}/accept", Proven),
        ("POST", "/team-invites/{id}/decline", Proven),
        ("GET", "/notebooks/{id}/team", Proven),
        ("PUT", "/notebooks/{id}/team/names", Proven),
        ("POST", "/notebooks/{id}/team/ask", Proven),
        ("GET", "/notebooks/{id}/batches", Proven),
        ("PUT", "/notebooks/{id}/snapshots/{doc_key}", Proven),
        ("GET", "/notebooks/{id}/snapshots/{doc_key}", Proven),
        ("PUT", "/notebooks/{id}/used", Proven),
        ("PUT", "/blobs/{notebook}/{blob}", Proven),
        ("GET", "/blobs/{notebook}/{blob}", Proven),
        ("GET", "/dev/last-code", Public),
        ("GET", "/dev/mails", Public),
        ("POST", "/dev/stripe", Public),
        ("GET", "/dev/stripe/{id}", Public),
        ("POST", "/dev/stripe/{id}", Public),
    ]
};

fn access(method: &str, path: &str) -> Option<Access> {
    let method = if method == "HEAD" { "GET" } else { method };
    ROUTES.iter().find(|(m, p, _)| *m == method && *p == path).map(|r| r.2)
}

/// Applies [`ROUTES`] before the route runs (or reads the body).
async fn guard(State(app): State<Arc<App>>, req: Request, next: Next) -> Response {
    // Without a matched path there is no such route: the 404 says it.
    let route = req.extensions().get::<MatchedPath>().map(|p| format!("{} {}", req.method(), p.as_str()));
    let mut caller = None;
    // Without its licence a company's server gives and takes nothing. What it has stays, and its panel says why.
    if app.stopped.load(std::sync::atomic::Ordering::SeqCst)
        && let Some(path) = req.extensions().get::<MatchedPath>()
        && (access(req.method().as_str(), path.as_str()) != Some(Access::Public) || path.as_str() == "/ws" || path.as_str().starts_with("/auth/"))
    {
        return plain(StatusCode::SERVICE_UNAVAILABLE, STOPPED).into_response();
    }
    if let Some(path) = req.extensions().get::<MatchedPath>() {
        let checked = match access(req.method().as_str(), path.as_str()) {
            // (Website: the token is not a session; the handler asks for its scope.)
            Some(Access::Public | Access::Website) => Ok(()),
            Some(Access::Any) => auth_any(&app, req.headers()).await.map(drop),
            Some(Access::Returning) => auth_returning(&app, req.headers()).await.map(|w| caller = Some(w)),
            Some(Access::Unproven) => auth_unproven(&app, req.headers()).await.map(|w| caller = Some(w)),
            Some(Access::Proven) => auth(&app, req.headers()).await.map(|w| caller = Some(w)),
            None => Err(plain(StatusCode::METHOD_NOT_ALLOWED, "no such route")),
        };
        if let Err(e) = checked {
            return e.into_response();
        }
    }
    let account = caller.as_ref().map(|w| w.account);
    if let (Some(w), Some(lang)) = (caller, Lang::of(req.headers())) {
        if w.lang != Some(lang) {
            if let Err(e) = app.db(move |db| db.set_lang(w.account, lang)).await {
                folio_log::error("cloud: an account's language could not be kept", &[("error", folio_log::err(&e))]);
            }
        }
    }
    let r = next.run(req).await;
    if let Some(route) = route {
        match r.status() {
            StatusCode::INTERNAL_SERVER_ERROR => app.note_error("internal", account, route),
            StatusCode::PAYLOAD_TOO_LARGE => app.note_error("too_large", account, route),
            _ => {}
        }
    }
    r
}

/// The caller, with a session that proved itself.
pub(crate) async fn auth(app: &Arc<App>, headers: &HeaderMap) -> Result<Authed, HttpErr> {
    let who = auth_unproven(app, headers).await?;
    if !who.proven {
        return Err(Reject::Unproven.into());
    }
    Ok(who)
}

/// The caller, even if only an email code is behind its session: for the routes marked
/// [`Access::Unproven`], which must decide what such a session may do.
pub(crate) async fn auth_unproven(app: &Arc<App>, headers: &HeaderMap) -> Result<Authed, HttpErr> {
    let who = auth_returning(app, headers).await?;
    if let Some(at_ms) = who.leaving {
        return Err(Reject::Deleting { at_ms }.into());
    }
    Ok(who)
}

/// Like [`auth_unproven`], also of an account its owner is deleting ([`Access::Returning`]).
pub(crate) async fn auth_returning(app: &Arc<App>, headers: &HeaderMap) -> Result<Authed, HttpErr> {
    let who = auth_any(app, headers).await?;
    if who.suspended {
        return Err(Reject::Suspended.into());
    }
    Ok(who)
}

/// The caller, even of a suspended account ([`Access::Any`]).
pub(crate) async fn auth_any(app: &Arc<App>, headers: &HeaderMap) -> Result<Authed, HttpErr> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or_else(|| plain(StatusCode::UNAUTHORIZED, "missing session"))?
        .to_string();
    app.db(move |db| db.session(&token)).await?.ok_or_else(|| plain(StatusCode::UNAUTHORIZED, "unknown or expired session"))
}

async fn status(State(app): State<Arc<App>>) -> Response {
    axum::Json(Status {
        service: "folio-cloud".into(),
        version: crate::version().into(),
        proto_major: wire::PROTO_MAJOR,
        proto_minor: wire::PROTO_MINOR,
        dev: app.cfg.dev,
        passkeys: app.passkeys.is_some(),
        android: if app.passkeys.is_some() { app.cfg.android_certs.iter().map(|c| folio_cloud_proto::crypto::b64url(c)).collect() } else { Vec::new() },
        passkeys_at: app.passkeys.as_ref().map(|p| p.rp_id.clone()),
        name: app.home.as_ref().filter(|_| app.is_own()).map(|h| h.settings().name),
        connections: app.connections(),
        rss_bytes: memory_stats::memory_stats().map(|m| m.physical_mem as u64),
    })
    .into_response()
}

async fn ws(State(app): State<Arc<App>>, up: WebSocketUpgrade) -> Response {
    let max = app.cfg.max_batch_bytes as usize + 64 * 1024;
    up.max_message_size(max).max_frame_size(max).on_upgrade(move |socket| crate::ws::run(app, socket))
}

#[derive(Deserialize)]
struct After {
    after: Option<u64>,
    limit: Option<usize>,
}

async fn batches(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, Query(q): Query<After>) -> Res {
    let who = acct::ready(&app, &headers).await?;
    let after = q.after.unwrap_or(0);
    let limit = q.limit.unwrap_or(500).clamp(1, 2000);
    let page = app
        .db(move |db| {
            if let Err(r) = crate::check_member(db, id, who.account) {
                return Ok(Err(r));
            }
            let nb = db.notebook(id)?.unwrap_or_default();
            Ok(Ok(BatchPage { batches: db.batches_after(id, after, limit)?, head: nb.head, compacted_upto: nb.compacted_upto }))
        })
        .await??;
    Ok(cbor(wire::encode(&page)))
}

fn valid_doc_key(k: &str) -> bool {
    !k.is_empty() && k.len() <= 128 && k.bytes().all(|b| b.is_ascii_alphanumeric() || b"*:_-".contains(&b))
}

/// A short hex key for a document key in the blob store.
fn doc_key_hex(k: &str) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(k.as_bytes())[..8].iter().map(|b| format!("{b:02x}")).collect()
}

async fn put_snapshot(State(app): State<Arc<App>>, headers: HeaderMap, Path((id, doc_key)): Path<(Uuid, String)>, body: Bytes) -> Res {
    let who = acct::ready(&app, &headers).await?;
    if !valid_doc_key(&doc_key) {
        return Err(plain(StatusCode::BAD_REQUEST, "invalid document key"));
    }
    let app2 = app.clone();
    let len = body.len() as u64;
    let res = app
        .db(move |db| {
            let (h, nb) = match crate::check_sealed(db, &who, id, Kind::Snapshot, Some(doc_key.as_bytes()), &body, app2.cfg.max_snapshot_bytes) {
                Ok(v) => v,
                Err(r) => return Ok(Err(r)),
            };
            if h.counter > nb.head {
                return Ok(Err(Reject::BadHeader { detail: format!("snapshot covers up to {} but the notebook is at {}", h.counter, nb.head) }));
            }
            let mut replaced = 0;
            if let Some((stored, _, bytes)) = db.snapshot(id, &doc_key)? {
                if h.counter < stored {
                    return Ok(Err(Reject::StaleSnapshot { stored_upto: stored }));
                }
                replaced = bytes;
            }
            // Without room for it as things are, it may still take the place of the batches it covers.
            let more = len.saturating_sub(replaced);
            let mut in_place = false;
            if let Err(r) = crate::check_space(db, &app2.cfg, id, more, false) {
                in_place = doc_key == wire::WHOLE_NOTEBOOK && crate::fits_in_place(db, &app2.cfg, id, more, h.counter)?;
                if !in_place {
                    return Ok(Err(r));
                }
            }
            let key = format!("snap/{id}/{}-{}", doc_key_hex(&doc_key), Uuid::new_v4().simple());
            app2.blobs.put(&key, &body)?;
            let old = db.put_snapshot(id, &doc_key, h.counter, &key, len)?;
            if let Some(old) = old {
                app2.blobs.delete(&old)?;
            }
            if in_place {
                // Now, not after the retention: that is what made room.
                db.compact(id, h.counter, i64::MAX)?;
            }
            Ok(Ok(h.counter))
        })
        .await??;
    folio_log::info("cloud: snapshot stored", &[("notebook", folio_log::text(id.to_string())), ("upto", (res as i64).into()), ("bytes", len.into())]);
    Ok(StatusCode::OK.into_response())
}

async fn get_snapshot(State(app): State<Arc<App>>, headers: HeaderMap, Path((id, doc_key)): Path<(Uuid, String)>) -> Res {
    let who = acct::ready(&app, &headers).await?;
    let app2 = app.clone();
    let got = app
        .db(move |db| {
            if let Err(r) = crate::check_member(db, id, who.account) {
                return Ok(Err(r));
            }
            let Some((_, key, _)) = db.snapshot(id, &doc_key)? else { return Ok(Ok(None)) };
            Ok(Ok(app2.blobs.get(&key)?))
        })
        .await??;
    match got {
        Some(b) => Ok(octets(b)),
        None => Err(plain(StatusCode::NOT_FOUND, "no snapshot")),
    }
}

async fn put_blob(State(app): State<Arc<App>>, headers: HeaderMap, Path((id, blob)): Path<(Uuid, String)>, body: Bytes) -> Res {
    let who = acct::ready(&app, &headers).await?;
    if !(folio_cloud_proto::keys::is_blob_id(&blob) || folio_cloud_proto::keys::is_blob_part(&blob)) {
        return Err(plain(StatusCode::BAD_REQUEST, "invalid blob id"));
    }
    let app2 = app.clone();
    let len = body.len() as u64;
    let created = app
        .db(move |db| {
            let kind = if folio_cloud_proto::seal::parse(&body).is_ok_and(|p| p.header.kind == Kind::Index) { Kind::Index } else { Kind::Attachment };
            if let Err(r) = crate::check_sealed(db, &who, id, kind, Some(blob.as_bytes()), &body, app2.cfg.max_blob_bytes) {
                return Ok(Err(r));
            }
            if db.has_blob(id, &blob)? {
                db.blob_in_use(id, &blob)?;
                return Ok(Ok(false));
            }
            if let Some(max) = db.policy.file_max.filter(|_| kind == Kind::Attachment) {
                let whole = folio_cloud_proto::keys::blob_whole(&blob).to_string();
                if db.file_bytes(id, &whole)? + len > max {
                    // Nor the parts that came before: half a file is no use.
                    for b in db.delete_blobs(id, &[whole])? {
                        app2.blobs.delete(&format!("blob/{id}/{b}"))?;
                    }
                    return Ok(Err(Reject::TooLarge { max }));
                }
            }
            if let Err(r) = crate::check_space(db, &app2.cfg, id, len, false) {
                return Ok(Err(r));
            }
            app2.blobs.put(&format!("blob/{id}/{blob}"), &body)?;
            db.put_blob(id, &blob, len)?;
            Ok(Ok(true))
        })
        .await??;
    if created {
        folio_log::info("cloud: attachment stored", &[("notebook", folio_log::text(id.to_string())), ("bytes", len.into())]);
    }
    Ok(StatusCode::OK.into_response())
}

async fn get_blob(State(app): State<Arc<App>>, headers: HeaderMap, Path((id, blob)): Path<(Uuid, String)>) -> Res {
    let who = acct::ready(&app, &headers).await?;
    if !(folio_cloud_proto::keys::is_blob_id(&blob) || folio_cloud_proto::keys::is_blob_part(&blob)) {
        return Err(plain(StatusCode::BAD_REQUEST, "invalid blob id"));
    }
    let app2 = app.clone();
    let got = app
        .db(move |db| {
            if let Err(r) = crate::check_member(db, id, who.account) {
                return Ok(Err(r));
            }
            if !db.has_blob(id, &blob)? {
                return Ok(Ok(None));
            }
            Ok(Ok(app2.blobs.get(&format!("blob/{id}/{blob}"))?))
        })
        .await??;
    match got {
        Some(b) => Ok(octets(b)),
        None => Err(plain(StatusCode::NOT_FOUND, "no such attachment")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A route added to the router and forgotten in the table is refused at run time; here it is also said.
    #[test]
    fn every_route_of_the_router_is_in_the_table() {
        let src = include_str!("http.rs");
        let body = src.split("pub fn router(").nth(1).unwrap().split("\n}\n").next().unwrap();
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
        assert_eq!(access("GET", "/forgotten"), None);
        assert_eq!(access("DELETE", "/status"), None);
    }
}
